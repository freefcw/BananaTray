use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{atomic::AtomicBool, Arc};

use log::info;

use crate::application::{
    AccountError, AccountOAuthPayload, AccountWrite, AppAction, SettingsEffect,
};
use crate::credentials_store::CredentialsStore;
use crate::models::{AppSettings, ProviderKind};
use crate::oauth::{CpaImportError, OAuthFlowError};
use crate::runtime::settings_writer::SettingsWriterHandle;

use super::super::AppState;

pub(super) fn run(state: &Rc<RefCell<AppState>>, effect: SettingsEffect) -> Vec<AppAction> {
    match effect {
        SettingsEffect::WriteAccount(write) => {
            let state = state.borrow();
            #[cfg(test)]
            let oauth_dir = state
                .test_oauth_dir
                .clone()
                .unwrap_or_else(crate::oauth::oauth_dir);
            #[cfg(not(test))]
            let oauth_dir = crate::oauth::oauth_dir();
            let job = crate::runtime::CustomProviderJob::Account(Box::new(AccountJob {
                write,
                settings: state.session.settings.clone(),
                credentials: state.session.account_credentials.clone(),
                oauth_dir,
            }));
            if let Err(err) = state.custom_provider_tx.try_send(job) {
                return vec![err
                    .into_inner()
                    .queue_failure("account I/O unavailable".into())];
            }
        }
        SettingsEffect::StartOAuthLogin { request_id, kind } => {
            return start_oauth_login(state, request_id, kind);
        }
        SettingsEffect::CancelOAuthLogin => {
            state.borrow_mut().cancel_oauth_login();
        }
        SettingsEffect::AccountSettingsApplied => {
            let state = state.borrow();
            state
                .settings_writer
                .account_applied(state.session.settings.clone());
        }
        SettingsEffect::PersistSettings => {
            let s = state.borrow();
            s.settings_writer.schedule(s.session.settings.clone());
        }
        SettingsEffect::SyncAutoLaunch(enabled) => {
            crate::platform::auto_launch::schedule_sync(enabled);
        }
        SettingsEffect::ApplyLocale(language) => {
            crate::i18n::apply_locale(&language);
        }
        SettingsEffect::UpdateLogLevel(level) => {
            update_log_level(&level);
        }
        SettingsEffect::ResolveTokenInputState {
            provider_id,
            request_id,
        } => {
            return super::token_input::run(state, provider_id, request_id);
        }
    }
    Vec::new()
}

fn start_oauth_login(
    state: &Rc<RefCell<AppState>>,
    request_id: u64,
    kind: ProviderKind,
) -> Vec<AppAction> {
    let (cancel, results, wake_tx) = {
        let mut s = state.borrow_mut();
        s.cancel_oauth_login();
        if s.token_input_wake_tx.is_closed() {
            return vec![AppAction::OAuthLoginFinished {
                request_id,
                result: Err(OAuthFlowError::Cancelled),
            }];
        }
        let cancel = Arc::new(AtomicBool::new(false));
        s.oauth_login_cancel = Some(cancel.clone());
        (
            cancel,
            s.token_input_results.clone(),
            s.token_input_wake_tx.clone(),
        )
    };

    let spawn = std::thread::Builder::new()
        .name("oauth-login".into())
        .spawn(move || {
            let url_results = results.clone();
            let url_wake = wake_tx.clone();
            let result = crate::oauth::run_browser_login_with_hook(kind, &cancel, |url| {
                if !url_wake.is_closed() {
                    url_results.push(AppAction::OAuthLoginUrlReady {
                        request_id,
                        auth_url: url.to_string(),
                    });
                    let _ = url_wake.try_send(());
                }
            })
            .map(Box::new);
            if !wake_tx.is_closed() {
                results.push(AppAction::OAuthLoginFinished { request_id, result });
                let _ = wake_tx.try_send(());
            }
        });
    if let Err(err) = spawn {
        log::warn!(target: "settings", "failed to spawn oauth-login thread: {err}");
        state.borrow_mut().cancel_oauth_login();
        return vec![AppAction::OAuthLoginFinished {
            request_id,
            result: Err(OAuthFlowError::ExchangeFailed),
        }];
    }
    Vec::new()
}

pub(crate) struct AccountJob {
    pub(crate) write: Box<AccountWrite>,
    settings: AppSettings,
    credentials: CredentialsStore,
    oauth_dir: PathBuf,
}

impl AccountJob {
    pub(crate) fn execute(mut self, writer: &SettingsWriterHandle) -> AppAction {
        let result = persist_account(
            writer,
            self.settings,
            &self.credentials,
            &mut self.write,
            &crate::credentials_store::credentials_path(),
            &self.oauth_dir,
        );
        // 清理 OAuth 敏感载荷：成功时保留脱敏标记供前台识别凭证变更，失败时直接清空。
        if let AccountWrite::Save {
            oauth: slot @ Some(_),
            ..
        } = self.write.as_mut()
        {
            *slot = if result.is_ok() {
                Some(AccountOAuthPayload::Persisted)
            } else {
                None
            };
        }
        AppAction::AccountWriteFinished {
            write: self.write,
            result,
        }
    }
}

/// 记录本次账号变更前磁盘上对应的 OAuth 凭证文件内容，供下游持久化失败时回滚。
struct OAuthRollback {
    path: PathBuf,
    previous_bytes: Option<Vec<u8>>,
}

impl OAuthRollback {
    fn restore(self) {
        match self.previous_bytes {
            Some(bytes) => {
                if let Err(err) =
                    crate::platform::atomic_file::write_private_file_atomically(&self.path, &bytes)
                {
                    log::warn!(target: "settings", "OAuth 凭证文件回滚恢复失败: {err}");
                }
            }
            None => {
                if let Err(err) = crate::oauth::remove_record(&self.path) {
                    log::warn!(target: "settings", "OAuth 凭证文件回滚删除失败: {err}");
                }
            }
        }
    }
}

fn apply_oauth_file_change(
    write: &mut AccountWrite,
    oauth_dir: &Path,
) -> Result<Option<OAuthRollback>, AccountError> {
    match write {
        AccountWrite::Save {
            account,
            oauth: Some(payload),
            ..
        } => {
            let kind = ProviderKind::from_id_key(&account.provider).ok_or(AccountError::Invalid)?;
            let record = match payload {
                AccountOAuthPayload::Record(record) => (**record).clone(),
                AccountOAuthPayload::CpaImport(raw) => crate::oauth::load_cpa_import(kind, raw)
                    .map_err(|err| match err {
                        CpaImportError::ProviderMismatch => AccountError::OAuthProviderMismatch,
                        CpaImportError::Unreadable | CpaImportError::InvalidFormat => {
                            AccountError::OAuthImport
                        }
                    })?,
                AccountOAuthPayload::Persisted => return Err(AccountError::Invalid),
            };
            if account
                .label
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                if let Some(email) = record.email.as_deref().filter(|e| !e.trim().is_empty()) {
                    account.label = Some(email.to_string());
                }
            }
            let path = crate::oauth::path_for_account_in(oauth_dir, account)
                .ok_or(AccountError::Invalid)?;
            let previous_bytes = std::fs::read(&path).ok();
            if let Err(err) = crate::oauth::save_record(&path, &record) {
                log::warn!(target: "settings", "OAuth 凭证文件保存失败: {err}");
                return Err(AccountError::Save);
            }
            Ok(Some(OAuthRollback {
                path,
                previous_bytes,
            }))
        }
        AccountWrite::Delete(id) => {
            let Some(path) = crate::oauth::path_for_id_in(oauth_dir, id) else {
                return Ok(None);
            };
            let previous_bytes = std::fs::read(&path).ok();
            if previous_bytes.is_none() {
                return Ok(None);
            }
            if let Err(err) = crate::oauth::remove_record(&path) {
                log::warn!(target: "settings", "OAuth 凭证文件删除失败: {err}");
                return Err(AccountError::Save);
            }
            Ok(Some(OAuthRollback {
                path,
                previous_bytes,
            }))
        }
        AccountWrite::Save { oauth: None, .. } => Ok(None),
    }
}

fn persist_account(
    writer: &SettingsWriterHandle,
    settings: AppSettings,
    credentials: &CredentialsStore,
    write: &mut AccountWrite,
    credentials_path: &Path,
    oauth_dir: &Path,
) -> Result<(), AccountError> {
    let oauth_rollback = apply_oauth_file_change(write, oauth_dir)?;
    let mut next_credentials = credentials.clone();
    write.apply_credentials(&mut next_credentials);
    let credentials_changed = &next_credentials != credentials;
    if credentials_changed {
        if let Err(err) = crate::credentials_store::save(credentials_path, &next_credentials) {
            log::warn!(target: "settings", "credentials.json 保存失败: {}", err);
            if let Some(rollback) = oauth_rollback {
                rollback.restore();
            }
            return Err(AccountError::Save);
        }
    }
    if !writer.write_account(settings, write) {
        if credentials_changed {
            if let Err(err) = crate::credentials_store::save(credentials_path, credentials) {
                log::warn!(target: "settings", "账号密钥写入回滚失败: {}", err);
            }
        }
        if let Some(rollback) = oauth_rollback {
            rollback.restore();
        }
        return Err(AccountError::Save);
    }
    Ok(())
}

fn update_log_level(level: &str) {
    if let Some(filter) = parse_log_level(level) {
        log::set_max_level(filter);
        info!(target: "settings", "log level changed to: {}", level);
    }
}

fn parse_log_level(value: &str) -> Option<log::LevelFilter> {
    match value.to_lowercase().as_str() {
        "error" => Some(log::LevelFilter::Error),
        "warn" => Some(log::LevelFilter::Warn),
        "info" => Some(log::LevelFilter::Info),
        "debug" => Some(log::LevelFilter::Debug),
        "trace" => Some(log::LevelFilter::Trace),
        _ => None,
    }
}

#[cfg(test)]
mod account_tests {
    use super::*;
    use crate::models::{AuthSource, ProviderAccount, ProviderId};

    #[test]
    fn cpa_import_saves_oauth_file_and_backfills_label_from_email() {
        let temp = tempfile::tempdir().unwrap();
        let cred_path = temp.path().join("credentials.json");
        let oauth_dir = temp.path().join("auth");
        let writer = crate::runtime::SettingsWriter::spawn_for_test(|_| true);
        let mut write = AccountWrite::Save {
            account: ProviderAccount {
                id: "work".into(),
                provider: "codex".into(),
                label: None,
                source: AuthSource::OAuth,
            },
            creating: true,
            token: None,
            oauth: Some(AccountOAuthPayload::CpaImport(
                r#"{"type":"codex","email":"alice@example.com","access_token":"at","refresh_token":"rt"}"#
                    .into(),
            )),
        };

        assert_eq!(
            persist_account(
                &writer.handle().unwrap(),
                AppSettings::default(),
                &CredentialsStore::default(),
                &mut write,
                &cred_path,
                &oauth_dir,
            ),
            Ok(())
        );
        let AccountWrite::Save { account, .. } = &write else {
            panic!("expected Save");
        };
        assert_eq!(account.label.as_deref(), Some("alice@example.com"));
        let saved_path = crate::oauth::path_for_id_in(
            &oauth_dir,
            &ProviderId::Account(ProviderKind::Codex, "work".into()),
        )
        .unwrap();
        let loaded = crate::oauth::load_record(&saved_path).unwrap();
        assert_eq!(loaded.access_token, "at");
        assert_eq!(loaded.refresh_token.as_deref(), Some("rt"));
    }

    #[test]
    fn cpa_import_rejects_provider_mismatch_and_invalid_json() {
        let temp = tempfile::tempdir().unwrap();
        let cred_path = temp.path().join("credentials.json");
        let oauth_dir = temp.path().join("auth");
        let writer = crate::runtime::SettingsWriter::spawn_for_test(|_| true);

        let mut mismatch = AccountWrite::Save {
            account: ProviderAccount {
                id: "work".into(),
                provider: "claude".into(),
                label: Some("工作".into()),
                source: AuthSource::OAuth,
            },
            creating: true,
            token: None,
            oauth: Some(AccountOAuthPayload::CpaImport(
                r#"{"type":"codex","access_token":"at"}"#.into(),
            )),
        };
        assert_eq!(
            persist_account(
                &writer.handle().unwrap(),
                AppSettings::default(),
                &CredentialsStore::default(),
                &mut mismatch,
                &cred_path,
                &oauth_dir,
            ),
            Err(AccountError::OAuthProviderMismatch)
        );

        let mut invalid = AccountWrite::Save {
            account: ProviderAccount {
                id: "work".into(),
                provider: "claude".into(),
                label: Some("工作".into()),
                source: AuthSource::OAuth,
            },
            creating: true,
            token: None,
            oauth: Some(AccountOAuthPayload::CpaImport("not-valid-json".into())),
        };
        assert_eq!(
            persist_account(
                &writer.handle().unwrap(),
                AppSettings::default(),
                &CredentialsStore::default(),
                &mut invalid,
                &cred_path,
                &oauth_dir,
            ),
            Err(AccountError::OAuthImport)
        );
    }

    #[test]
    fn oauth_settings_failure_rolls_back_created_and_deleted_files() {
        let temp = tempfile::tempdir().unwrap();
        let cred_path = temp.path().join("credentials.json");
        let oauth_dir = temp.path().join("auth");
        let writer = crate::runtime::SettingsWriter::spawn_for_test(|_| false);

        // 新建失败：刚写入的 OAuth 文件必须被删除。
        let mut create_write = AccountWrite::Save {
            account: ProviderAccount {
                id: "work".into(),
                provider: "gemini".into(),
                label: Some("工作".into()),
                source: AuthSource::OAuth,
            },
            creating: true,
            token: None,
            oauth: Some(AccountOAuthPayload::CpaImport(
                r#"{"type":"gemini","access_token":"at","refresh_token":"rt"}"#.into(),
            )),
        };
        assert_eq!(
            persist_account(
                &writer.handle().unwrap(),
                AppSettings::default(),
                &CredentialsStore::default(),
                &mut create_write,
                &cred_path,
                &oauth_dir,
            ),
            Err(AccountError::Save)
        );
        let oauth_path = crate::oauth::path_for_id_in(
            &oauth_dir,
            &ProviderId::Account(ProviderKind::Gemini, "work".into()),
        )
        .unwrap();
        assert!(!oauth_path.exists());

        // 删除失败：已移除的 OAuth 文件必须被恢复。
        let record = crate::oauth::parse_cpa_json(
            ProviderKind::Gemini,
            r#"{"type":"gemini","access_token":"keep-me","refresh_token":"rt"}"#,
        )
        .unwrap();
        crate::oauth::save_record(&oauth_path, &record).unwrap();
        let mut delete_write =
            AccountWrite::Delete(ProviderId::Account(ProviderKind::Gemini, "work".into()));
        assert_eq!(
            persist_account(
                &writer.handle().unwrap(),
                AppSettings::default(),
                &CredentialsStore::default(),
                &mut delete_write,
                &cred_path,
                &oauth_dir,
            ),
            Err(AccountError::Save)
        );
        let restored = crate::oauth::load_record(&oauth_path).unwrap();
        assert_eq!(restored.access_token, "keep-me");
    }

    #[test]
    fn settings_failure_restores_credentials_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("credentials.json");
        let oauth_dir = temp.path().join("auth");
        let mut credentials = CredentialsStore::default();
        credentials.set_token("kimi@other", "other-fixture".into());
        crate::credentials_store::save(&path, &credentials).unwrap();
        let writer = crate::runtime::SettingsWriter::spawn_for_test(|_| false);
        let mut write = AccountWrite::Save {
            account: ProviderAccount {
                id: "work".into(),
                provider: "kimi".into(),
                label: None,
                source: AuthSource::Key,
            },
            creating: true,
            token: Some("work-fixture".into()),
            oauth: None,
        };
        assert_eq!(
            persist_account(
                &writer.handle().unwrap(),
                AppSettings::default(),
                &credentials,
                &mut write,
                &path,
                &oauth_dir,
            ),
            Err(AccountError::Save)
        );
        let restored = crate::credentials_store::load(&path);
        assert_eq!(restored.token_for("kimi@other"), Some("other-fixture"));
        assert!(restored.token_for("kimi@work").is_none());
    }

    #[test]
    fn delete_settings_failure_restores_deleted_credentials() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("credentials.json");
        let oauth_dir = temp.path().join("auth");
        let mut credentials = CredentialsStore::default();
        credentials.set_token("kimi@work", "work-fixture".into());
        crate::credentials_store::save(&path, &credentials).unwrap();
        let writer = crate::runtime::SettingsWriter::spawn_for_test(|_| false);
        let mut write =
            AccountWrite::Delete(ProviderId::Account(ProviderKind::Kimi, "work".into()));
        assert_eq!(
            persist_account(
                &writer.handle().unwrap(),
                AppSettings::default(),
                &credentials,
                &mut write,
                &path,
                &oauth_dir,
            ),
            Err(AccountError::Save)
        );
        let restored = crate::credentials_store::load(&path);
        assert_eq!(restored.token_for("kimi@work"), Some("work-fixture"));
    }
}
