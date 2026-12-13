//! 设置文件 Debounce 写入器
//!
//! 所有设置持久化（debounce 和同步）统一通过此 writer 串行化执行，
//! 避免并发/乱序写入风险。
//!
//! - `schedule()` — 异步 debounce 写入，合并短时间内的多次请求
//! - `flush()` — 同步写入，立即落盘并返回结果（会打断未落盘的 debounce 窗口）

use crate::settings_store;
use crate::utils::BoundedThreadOwner;
use crate::{application::AccountWrite, models::AppSettings};
use log::{debug, warn};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// 默认 debounce 窗口
const DEFAULT_DEBOUNCE: Duration = crate::timing::SETTINGS_WRITE_DEBOUNCE;

/// 发送给后台线程的命令
enum WriteCmd {
    /// 异步 debounce 写入：合并窗口内的多次调用，只写最后一份
    Schedule(AppSettings),
    AccountApplied(AppSettings),
    Account {
        settings: AppSettings,
        change: Box<AccountWrite>,
        reply: mpsc::Sender<bool>,
    },
    /// 同步写入：立即落盘，通过 reply channel 返回成功/失败
    Flush(AppSettings, mpsc::Sender<bool>),
    /// 完成当前 pending snapshot 的最终写入后退出。
    Shutdown,
}

/// 设置文件写入器句柄
///
/// 所有设置持久化都通过此句柄提交，后台线程串行化执行，
/// 保证不会出现旧快照覆盖新快照的乱序问题。
pub(crate) struct SettingsWriter {
    tx: Option<mpsc::Sender<WriteCmd>>,
    snapshots: Arc<Mutex<SnapshotState>>,
    worker: Option<BoundedThreadOwner>,
}

#[derive(Debug, Clone)]
pub(crate) struct DeferredSettingsFlush {
    revision: u64,
    settings: AppSettings,
}

#[derive(Default)]
struct SnapshotState {
    next_revision: u64,
    latest_committed: Option<DeferredSettingsFlush>,
}

#[derive(Clone)]
pub(crate) struct SettingsWriterHandle {
    tx: mpsc::Sender<WriteCmd>,
    snapshots: Arc<Mutex<SnapshotState>>,
}

impl SettingsWriterHandle {
    pub(crate) fn write_account(&self, fallback: AppSettings, change: &AccountWrite) -> bool {
        let (reply, rx) = mpsc::channel();
        {
            let snapshots = self
                .snapshots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let settings = snapshots
                .latest_committed
                .as_ref()
                .map(|snapshot| snapshot.settings.clone())
                .unwrap_or(fallback);
            // 写盘线程不需要 token / oauth 载荷：落盘的设置变更只携带账号元数据。
            let settings_change = match change {
                AccountWrite::Save {
                    account, creating, ..
                } => AccountWrite::Save {
                    account: account.clone(),
                    creating: *creating,
                    token: None,
                    oauth: None,
                },
                AccountWrite::Delete(id) => AccountWrite::Delete(id.clone()),
            };
            if self
                .tx
                .send(WriteCmd::Account {
                    settings,
                    change: Box::new(settings_change),
                    reply,
                })
                .is_err()
            {
                return false;
            }
        }
        await_flush(Some(rx))
    }

    pub(crate) fn flush_deferred(&self, deferred: DeferredSettingsFlush) -> bool {
        let reply_rx = {
            let mut snapshots = self
                .snapshots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let settings = match &snapshots.latest_committed {
                Some(latest) if latest.revision > deferred.revision => latest.settings.clone(),
                _ => {
                    snapshots.latest_committed = Some(deferred.clone());
                    deferred.settings
                }
            };
            send_flush(&self.tx, settings)
        };
        await_flush(reply_rx)
    }
}

impl SettingsWriter {
    /// 启动后台写入线程，返回写入器句柄
    pub fn spawn() -> Self {
        Self::spawn_internal(DEFAULT_DEBOUNCE, Box::new(settings_store::persist))
    }

    #[cfg(test)]
    pub(crate) fn spawn_for_test(
        persist_fn: impl Fn(&AppSettings) -> bool + Send + 'static,
    ) -> Self {
        Self::spawn_internal(Duration::from_secs(60), Box::new(persist_fn))
    }

    fn spawn_internal(
        debounce: Duration,
        persist_fn: Box<dyn Fn(&AppSettings) -> bool + Send>,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<WriteCmd>();

        let worker = BoundedThreadOwner::spawn("settings-writer", move || {
            run_loop(rx, debounce, &*persist_fn)
        })
        .expect("failed to spawn settings-writer thread");

        Self {
            tx: Some(tx),
            snapshots: Arc::new(Mutex::new(SnapshotState::default())),
            worker: Some(worker),
        }
    }

    /// 提交一份 settings 快照，后台线程会在 debounce 窗口结束后写盘。
    /// 多次快速调用只会写入最后一份。
    pub fn schedule(&self, settings: AppSettings) {
        let Some(tx) = &self.tx else {
            warn!(target: "settings", "settings-writer already shut down, schedule ignored");
            return;
        };
        let mut snapshots = self
            .snapshots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let snapshot = snapshots.commit(settings);
        if let Err(e) = tx.send(WriteCmd::Schedule(snapshot.settings)) {
            warn!(target: "settings", "settings-writer channel closed: {e}");
        }
    }

    pub(crate) fn account_applied(&self, settings: AppSettings) {
        if let Some(tx) = &self.tx {
            let mut snapshots = self
                .snapshots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let snapshot = snapshots.commit(settings);
            let _ = tx.send(WriteCmd::AccountApplied(snapshot.settings));
        }
    }

    /// 创建一份尚未承诺持久化的快照，供后台文件任务成功后提交。
    ///
    /// 后台任务完成前若已有更新设置被 `schedule` / `flush` 提交，迟到的
    /// deferred flush 会改为写入较新的已提交快照，避免旧状态覆盖新状态。
    pub(crate) fn defer_flush(&self, settings: AppSettings) -> DeferredSettingsFlush {
        self.snapshots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reserve(settings)
    }

    /// 同步写入：立即落盘并返回结果。
    /// 后台线程会先丢弃未落盘的 debounce 快照，确保此次写入是最终状态。
    ///
    /// 无上限等待，只适合测试或确定不会阻塞前台的调用点；前台路径用
    /// `flush_before` 带上限。
    #[cfg(test)]
    pub fn flush(&self, settings: AppSettings) -> bool {
        self.flush_before(settings, None)
    }

    /// 同 `flush`，但等待落盘有上限。
    ///
    /// 用于不能无限阻塞前台的调用点（如全局热键，注册必须在 GPUI 线程上做，
    /// 但落盘包含 `sync_all`，无上限等待会把托盘和设置窗口一起停住）。
    /// 超时按落盘失败处理，调用方据此回滚。
    ///
    /// 注意「超时 ≠ 未落盘」：快照在提交时已通过 `WriteCmd::Flush` 抵达后台
    /// worker，超时只是前台不再等待 reply；worker 之后仍可能把它写盘。调用方
    /// 回滚 UI 状态后，若 app 在 worker 完成落盘前退出，磁盘上的设置可能与
    /// 用户看到的回滚后状态短暂分叉，下次正常 `schedule`/`flush` 会收敛。
    /// 该窗口只出现在「落盘耗时超过 deadline」且「随后立即退出」的组合下，
    /// 可接受；若未来需要严格回滚，可让 `commit` 返回 revision 并支持撤销。
    pub fn flush_before(&self, settings: AppSettings, deadline: Option<Duration>) -> bool {
        let Some(tx) = &self.tx else {
            warn!(target: "settings", "settings-writer already shut down, flush failed");
            return false;
        };
        let reply_rx = {
            let mut snapshots = self
                .snapshots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let snapshot = snapshots.commit(settings);
            send_flush(tx, snapshot.settings)
        };
        match deadline {
            Some(deadline) => await_flush_before(reply_rx, deadline),
            None => await_flush(reply_rx),
        }
    }

    pub(crate) fn handle(&self) -> Option<SettingsWriterHandle> {
        self.tx.as_ref().cloned().map(|tx| SettingsWriterHandle {
            tx,
            snapshots: self.snapshots.clone(),
        })
    }

    /// 关闭发送端并等待后台线程完成最终写入。
    pub fn shutdown_and_join(&mut self) {
        self.request_shutdown();
        let Some(worker) = self.worker.as_mut() else {
            return;
        };
        let _ = worker.join();
        self.worker = None;
    }

    pub(crate) fn request_shutdown(&mut self) {
        let Some(tx) = self.tx.take() else {
            return;
        };
        if tx.send(WriteCmd::Shutdown).is_err() {
            warn!(target: "settings", "settings-writer channel closed before shutdown request");
        }
    }

    pub(crate) fn join_before(&mut self, deadline: std::time::Instant) -> bool {
        let Some(worker) = self.worker.as_mut() else {
            return true;
        };
        let stopped = worker.shutdown_before(deadline);
        if stopped {
            self.worker = None;
        }
        stopped
    }

    pub(crate) fn shutdown_before(&mut self, deadline: std::time::Instant) -> bool {
        self.request_shutdown();
        self.join_before(deadline)
    }

    #[cfg(test)]
    pub(crate) fn is_shutdown(&self) -> bool {
        self.tx.is_none() && self.worker.is_none()
    }
}

impl SnapshotState {
    fn reserve(&mut self, settings: AppSettings) -> DeferredSettingsFlush {
        self.next_revision = self
            .next_revision
            .checked_add(1)
            .expect("settings snapshot revision exhausted");
        DeferredSettingsFlush {
            revision: self.next_revision,
            settings,
        }
    }

    fn commit(&mut self, settings: AppSettings) -> DeferredSettingsFlush {
        let snapshot = self.reserve(settings);
        self.latest_committed = Some(snapshot.clone());
        snapshot
    }
}

fn send_flush(tx: &mpsc::Sender<WriteCmd>, settings: AppSettings) -> Option<mpsc::Receiver<bool>> {
    let (reply_tx, reply_rx) = mpsc::channel();
    if tx.send(WriteCmd::Flush(settings, reply_tx)).is_err() {
        warn!(target: "settings", "settings-writer channel closed, flush failed");
        return None;
    }
    Some(reply_rx)
}

fn await_flush(reply_rx: Option<mpsc::Receiver<bool>>) -> bool {
    reply_rx.and_then(|rx| rx.recv().ok()).unwrap_or(false)
}

/// 等待落盘结果，但不超过 `deadline`。超时返回 false（按失败处理）。
fn await_flush_before(reply_rx: Option<mpsc::Receiver<bool>>, deadline: Duration) -> bool {
    let Some(rx) = reply_rx else {
        return false;
    };
    match rx.recv_timeout(deadline) {
        Ok(ok) => ok,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            warn!(
                target: "settings",
                "settings flush did not finish within {:?}; treating as failure",
                deadline
            );
            false
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => false,
    }
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        self.shutdown_before(
            std::time::Instant::now() + crate::timing::SETTINGS_WRITER_SHUTDOWN_GRACE_PERIOD,
        );
    }
}

/// 后台线程主循环
fn run_loop(
    rx: mpsc::Receiver<WriteCmd>,
    debounce: Duration,
    persist_fn: &dyn Fn(&AppSettings) -> bool,
) {
    let mut pending: Option<AppSettings> = None;
    // 写盘成功到前台收到回执之间，普通保存可能仍带着旧账号列表。
    let mut account_change: Option<Box<AccountWrite>> = None;
    let persist = |mut settings: AppSettings, change: Option<&AccountWrite>| {
        if let Some(change) = change {
            change.apply_settings(&mut settings);
        }
        persist_fn(&settings)
    };
    loop {
        let cmd = if pending.is_some() {
            rx.recv_timeout(debounce)
        } else {
            rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        };
        match cmd {
            Ok(WriteCmd::Schedule(settings)) => pending = Some(settings),
            Ok(WriteCmd::AccountApplied(settings)) => {
                account_change = None;
                // 仅当存在尚未落盘的 debounce 快照时才替换为合入后的设置，
                // 避免 WriteCmd::Account / Flush 已写盘后多触发一次冗余 fsync。
                if pending.is_some() {
                    pending = Some(settings);
                }
            }
            Ok(WriteCmd::Flush(settings, reply)) => {
                pending = None;
                let _ = reply.send(persist(settings, account_change.as_deref()));
            }
            Ok(WriteCmd::Account {
                settings,
                change,
                reply,
            }) => {
                let ok = persist(settings, Some(&change));
                if ok {
                    pending = None;
                    account_change = Some(change);
                }
                let _ = reply.send(ok);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(settings) = pending.take() {
                    debug!(target: "settings", "settings-writer: debounce elapsed, persisting");
                    persist(settings, account_change.as_deref());
                }
            }
            Ok(WriteCmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(settings) = pending.take() {
                    persist(settings, account_change.as_deref());
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicBool, atomic::Ordering, Arc, Mutex};
    use std::thread;
    use std::time::Instant;

    fn make_settings(interval: u64) -> AppSettings {
        AppSettings {
            system: crate::models::SystemSettings {
                refresh_interval_mins: interval,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// 创建一个测试用 writer 和与之配对的记录器
    fn test_writer(debounce_ms: u64) -> (SettingsWriter, Arc<Mutex<Vec<u64>>>) {
        let records: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let records_clone = records.clone();

        let writer = SettingsWriter::spawn_internal(
            Duration::from_millis(debounce_ms),
            Box::new(move |settings| {
                records_clone
                    .lock()
                    .unwrap()
                    .push(settings.system.refresh_interval_mins);
                true
            }),
        );

        (writer, records)
    }

    /// 等到至少 n 次 persist 完成。不能用固定 sleep：CI 上 worker 晚启动时，
    /// 第二次 schedule 会掉进第一次的 debounce 窗口，被合并成一次写入。
    fn wait_writes(records: &Arc<Mutex<Vec<u64>>>, n: usize) {
        let start = Instant::now();
        loop {
            if records.lock().unwrap().len() >= n {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(1),
                "timed out waiting for {n} writes"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn burst_coalesced_to_single_write() {
        let (writer, records) = test_writer(50);

        // 快速连续提交 3 次
        writer.schedule(make_settings(1));
        writer.schedule(make_settings(2));
        writer.schedule(make_settings(3));

        // 等待 debounce 窗口结束 + 余量
        thread::sleep(Duration::from_millis(200));

        let r = records.lock().unwrap();
        assert_eq!(r.len(), 1, "burst should coalesce to 1 write");
        assert_eq!(r[0], 3, "should persist the last snapshot");
    }

    #[test]
    fn separate_bursts_produce_multiple_writes() {
        let (writer, records) = test_writer(30);

        writer.schedule(make_settings(10));
        wait_writes(&records, 1);

        writer.schedule(make_settings(20));
        wait_writes(&records, 2);

        let r = records.lock().unwrap();
        assert_eq!(*r, vec![10, 20]);
    }

    #[test]
    fn flush_returns_result_synchronously() {
        let (writer, records) = test_writer(50);

        let result = writer.flush(make_settings(42));
        assert!(result);

        let r = records.lock().unwrap();
        assert_eq!(*r, vec![42]);
    }

    /// 落盘超过上限时按失败返回，不无限阻塞前台（全局热键路径）。
    #[test]
    fn flush_before_returns_false_when_persist_is_slow() {
        let records: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        // 闸门式慢盘：persist 阻塞到测试放行，而不是 sleep 固定时长。
        // 用 sleep 时，若测试线程在提交后被抢占超过 (sleep - deadline)，
        // reply 早已就绪，flush_before 会误判成功。
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let records_clone = records.clone();
        let writer = SettingsWriter::spawn_internal(
            Duration::from_millis(10),
            Box::new(move |settings| {
                let _ = gate_rx.recv();
                records_clone
                    .lock()
                    .unwrap()
                    .push(settings.system.refresh_interval_mins);
                true
            }),
        );

        assert!(
            !writer.flush_before(make_settings(7), Some(Duration::from_millis(50))),
            "a persist that outlives the deadline must report failure"
        );
        // 比 elapsed 断言更硬：此时闸门仍然关着，落盘不可能完成，
        // 记录为空就直接证明没有等整个落盘（也不受测试线程被抢占影响）。
        assert!(
            records.lock().unwrap().is_empty(),
            "flush_before must not wait for the whole persist"
        );

        gate_tx.send(()).expect("persist gate closed");
        wait_writes(&records, 1);
    }

    /// 超时后的补偿快照必须排在迟到的原始 flush 之后，最终成为磁盘状态。
    #[test]
    fn scheduled_compensation_wins_after_timed_out_flush() {
        let records: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let first_persist = Arc::new(AtomicBool::new(true));
        // 第一次 persist 卡在闸门上直到测试放行，20ms 上限因此必定超时——
        // 不依赖「slow persist 是否慢过 deadline」，也不受测试线程被抢占影响。
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let records_clone = records.clone();
        let first_persist_clone = first_persist.clone();
        let writer = SettingsWriter::spawn_internal(
            Duration::from_millis(10),
            Box::new(move |settings| {
                if first_persist_clone.swap(false, Ordering::SeqCst) {
                    let _ = gate_rx.recv();
                }
                records_clone
                    .lock()
                    .unwrap()
                    .push(settings.system.refresh_interval_mins);
                true
            }),
        );

        assert!(!writer.flush_before(make_settings(1), Some(Duration::from_millis(20))));

        // 放行迟到的原始落盘，再提交补偿快照：磁盘顺序必须是 1 然后 2。
        gate_tx.send(()).expect("first persist gate closed");
        writer.schedule(make_settings(2));
        wait_writes(&records, 2);

        assert_eq!(*records.lock().unwrap(), vec![1, 2]);
    }

    /// 落盘在期限内完成时，flush_before 正常返回成功。
    #[test]
    fn flush_before_returns_true_when_persist_is_fast() {
        let (writer, records) = test_writer(10);

        assert!(writer.flush_before(make_settings(11), Some(Duration::from_millis(500))));
        assert_eq!(*records.lock().unwrap(), vec![11]);
    }

    #[test]
    fn flush_interrupts_debounce_window() {
        let (writer, records) = test_writer(2000); // 长 debounce 窗口

        // schedule 一个值（开始 2s debounce）
        writer.schedule(make_settings(1));
        thread::sleep(Duration::from_millis(10)); // 确保 schedule 先到达

        // 立即 flush — 不应等 2s
        let start = Instant::now();
        let result = writer.flush(make_settings(99));
        let elapsed = start.elapsed();

        assert!(result);
        assert!(
            elapsed < Duration::from_millis(500),
            "flush should not wait for debounce, took {:?}",
            elapsed
        );

        // flush 应该丢弃 schedule 的快照，只写 flush 的
        let r = records.lock().unwrap();
        assert_eq!(*r, vec![99], "flush should supersede pending schedule");
    }

    #[test]
    fn deferred_flush_does_not_overwrite_newer_scheduled_settings() {
        let (writer, records) = test_writer(2000);
        let deferred = writer.defer_flush(make_settings(1));
        let handle = writer.handle().expect("writer handle");

        writer.schedule(make_settings(2));
        assert!(handle.flush_deferred(deferred));

        assert_eq!(
            *records.lock().unwrap(),
            vec![2],
            "a late background completion must persist the newest committed settings"
        );
    }

    #[test]
    fn drop_waits_for_final_flush() {
        let (writer, records) = test_writer(5000); // 很长的 debounce

        // schedule 一个值然后立即 drop writer（关闭 channel）
        writer.schedule(make_settings(77));
        drop(writer);

        let r = records.lock().unwrap();
        assert_eq!(*r, vec![77], "should flush on channel close");
    }

    #[test]
    fn shutdown_waits_for_final_flush() {
        let (mut writer, records) = test_writer(5000); // 很长的 debounce

        writer.schedule(make_settings(88));
        writer.shutdown_and_join();

        let r = records.lock().unwrap();
        assert_eq!(*r, vec![88], "shutdown should wait for final flush");
    }

    #[test]
    fn shutdown_signal_stops_writer_while_flush_handle_is_still_alive() {
        let (mut writer, records) = test_writer(5000);
        let _flush_handle = writer.handle().expect("writer handle");
        writer.schedule(make_settings(91));

        let stopped = writer.shutdown_before(Instant::now() + Duration::from_millis(200));

        assert!(
            stopped,
            "an external flush handle must not keep shutdown open"
        );
        assert_eq!(*records.lock().unwrap(), vec![91]);
    }

    #[test]
    fn shutdown_is_idempotent() {
        let (mut writer, records) = test_writer(5000);

        writer.schedule(make_settings(99));
        writer.shutdown_and_join();
        writer.shutdown_and_join();

        let r = records.lock().unwrap();
        assert_eq!(*r, vec![99]);
    }

    #[test]
    fn account_write_merges_previous_and_later_settings_until_acknowledged() {
        use crate::models::{AuthSource, ProviderAccount};
        let (record, written) = mpsc::channel();
        let mut writer = SettingsWriter::spawn_for_test(move |settings| {
            record
                .send((
                    settings.system.refresh_interval_mins,
                    settings.provider.accounts.len(),
                ))
                .unwrap();
            true
        });
        writer.schedule(make_settings(11));
        let change = AccountWrite::Save {
            account: ProviderAccount {
                id: "work".into(),
                provider: "kimi".into(),
                label: None,
                source: AuthSource::Key,
            },
            creating: true,
            token: None,
            oauth: None,
        };
        assert!(writer
            .handle()
            .unwrap()
            .write_account(make_settings(5), &change));
        assert_eq!(
            written.recv_timeout(Duration::from_secs(3)).unwrap(),
            (11, 1)
        );
        // 模拟回执还在队列中，前台先写了新的刷新间隔。
        assert!(writer.flush(make_settings(17)));
        assert_eq!(
            written.recv_timeout(Duration::from_secs(3)).unwrap(),
            (17, 1)
        );
        let mut acknowledged = make_settings(17);
        change.apply_settings(&mut acknowledged);
        writer.account_applied(acknowledged);
        // flush 已将 (17, 1) 落盘且无未写 debounce 快照，account_applied 不应再触发冗余写入。
        writer.shutdown_and_join();
        assert!(written.try_recv().is_err());
    }

    #[test]
    fn account_applied_updates_pending_schedule_without_dropping_account() {
        use crate::models::{AuthSource, ProviderAccount};
        let (record, written) = mpsc::channel();
        let mut writer = SettingsWriter::spawn_for_test(move |settings| {
            record
                .send((
                    settings.system.refresh_interval_mins,
                    settings.provider.accounts.len(),
                ))
                .unwrap();
            true
        });
        let change = AccountWrite::Save {
            account: ProviderAccount {
                id: "work".into(),
                provider: "kimi".into(),
                label: None,
                source: AuthSource::Key,
            },
            creating: true,
            token: None,
            oauth: None,
        };
        assert!(writer
            .handle()
            .unwrap()
            .write_account(make_settings(5), &change));
        assert_eq!(
            written.recv_timeout(Duration::from_secs(3)).unwrap(),
            (5, 1)
        );
        // 回执到达前用户又提交了一次未落盘的 debounce 修改。
        writer.schedule(make_settings(19));
        let mut acknowledged = make_settings(19);
        change.apply_settings(&mut acknowledged);
        writer.account_applied(acknowledged);
        writer.shutdown_and_join();
        assert_eq!(
            written.recv_timeout(Duration::from_secs(3)).unwrap(),
            (19, 1)
        );
        assert!(written.try_recv().is_err());
    }
}
