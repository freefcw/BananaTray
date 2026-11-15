use crate::models::{
    ErrorKind, ProviderAccount, ProviderFailure, ProviderId, ProviderSettings, ProviderStatus,
    RefreshData,
};

/// 刷新触发原因
#[derive(Debug, Clone, Copy)]
pub enum RefreshReason {
    Startup,
    Periodic,
    Manual,
    ProviderToggled,
}

/// 发送给协调器的请求
#[derive(Debug)]
pub enum RefreshRequest {
    RefreshAll {
        ids: Vec<ProviderId>,
        reason: RefreshReason,
    },
    RefreshOne {
        id: ProviderId,
        reason: RefreshReason,
    },
    UpdateConfig {
        interval_mins: u64,
        enabled: Vec<ProviderId>,
        /// BananaTray 托管凭证快照；`Key` 账号的密钥已按 `{id_key}#token` 注入。
        provider_credentials: ProviderSettings,
        /// 已配置的账号实例；协调器按此解析每次刷新的授权来源。
        accounts: Vec<ProviderAccount>,
    },
    /// 热重载自定义 Provider（重建 ProviderManager 快照）
    ReloadProviders,
    /// 显式关闭协调器；`shutdown_before` 优先走此路径，channel 全部关闭时再兜底退出。
    Shutdown,
}

/// 协调器发出的事件
#[derive(Debug)]
pub enum RefreshEvent {
    Started {
        id: ProviderId,
    },
    Finished(RefreshOutcome),
    /// 自定义 Provider 热重载完成，携带最新的 Provider 状态列表
    ProvidersReloaded {
        statuses: Vec<ProviderStatus>,
    },
}

/// 单个 Provider 的刷新结果
#[derive(Debug)]
pub struct RefreshOutcome {
    pub id: ProviderId,
    pub result: RefreshResult,
    /// 这次拉取的触发原因。通道死亡合成的事件为 `None`。
    pub reason: Option<RefreshReason>,
}

/// 刷新结果类型
#[derive(Debug)]
pub enum RefreshResult {
    Success {
        data: RefreshData,
    },
    Unavailable {
        failure: ProviderFailure,
    },
    Failed {
        failure: ProviderFailure,
        error_kind: ErrorKind,
    },
    SkippedCooldown,
    SkippedInFlight,
    SkippedDisabled,
    /// 刷新启动后配置或 Provider registry 已变化，旧结果不再提交。
    SkippedStale,
}
