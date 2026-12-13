use serde::{Deserialize, Serialize};
use std::time::Instant;

use crate::models::provider::{
    ProviderCapability, ProviderId, ProviderKind, ProviderMetadata, SettingsCapability,
};

use super::{ProviderFailure, QuotaInfo, RateLimitResetSnapshot, RefreshData};

/// 元数据代理方法生成宏：保持 `provider.display_name()` 等 API 不变，
/// 消除手写代理的样板代码。新增 ProviderMetadata 字段时只需加一行。
macro_rules! delegate_metadata {
    ($($method:ident -> $field:ident),* $(,)?) => {
        $(pub fn $method(&self) -> &str { &self.metadata.$field })*
    };
}

/// 错误类型分类（用于 UI 决定操作）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ErrorKind {
    #[default]
    Unknown,
    /// 配置缺失 → 显示"打开配置"
    ConfigMissing,
    /// 认证问题 → 显示"打开配置"
    AuthRequired,
    /// 网络问题 → 显示"重试"
    NetworkError,
}

/// 连接状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionStatus {
    Connected,
    Disconnected,
    Refreshing,
    Error,
}

/// 上次刷新的结果状态（结构化，不含展示文案）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateStatus {
    /// 最近一次刷新失败
    Failed,
}

/// 单个 Provider 的完整运行时状态
///
/// ## 状态转换规则
///
/// ```text
/// ┌──────────────┐
/// │ Disconnected │──mark_refreshing()──→ Refreshing
/// └──────────────┘                          │
///       ↑                              ┌────┴──────────┐
///  mark_unavailable()            succeeded()   failed()   mark_skipped()
///  (非 Connected 时)                 │      ┌───┴───┐          │
///                              Connected  有旧数据？无旧数据？  有旧数据？无旧数据？
///                                         Connected Error     Connected Disconnected
/// ```
///
/// - `mark_refresh_failed`: 有旧配额数据 → 保持 Connected（展示陈旧数据，
///   同时置 `update_status=Failed`，selector 层据此在时间行 / overview 徽标 /
///   设置页状态行明示「更新失败」，不让旧值冒充正常数据）；
///   无旧数据 → Error（触发 UI 空状态/错误提示）
/// - `mark_unavailable`: 仅在非 Connected 时回退到 Disconnected
/// - `mark_skipped`: 刷新被协调器跳过（未实际执行）时，从 Refreshing 收敛回
///   可展示状态（有旧数据 → Connected 展示陈旧数据；无旧数据 → Disconnected）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderStatus {
    /// 统一标识符（内置 = BuiltIn(kind)，自定义 = Custom(id)）
    #[serde(default = "default_provider_id")]
    pub provider_id: ProviderId,
    /// 静态元数据（名称、图标、链接等）
    pub metadata: ProviderMetadata,
    pub connection: ConnectionStatus,
    pub quotas: Vec<QuotaInfo>,
    /// 可兑换的限流重置。与配额分开保存，避免被画成额度、积分或次数。
    #[serde(default)]
    pub rate_limit_resets: RateLimitResetSnapshot,
    /// 账号实例的展示名后缀（仅 `ProviderId::Account`，如 "Codex · 工作" 的 "工作"）。
    /// 由 `ProviderAccount.label` 或 slug 填充；默认账号为 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    /// 账号邮箱（可选，用于 UI 展示）
    pub account_email: Option<String>,
    /// 账号层级（如 "Pro", "Max", "Free", "Business"）
    pub account_tier: Option<String>,
    /// 最近一次成功刷新实际使用的数据源；若为空，则回退到静态 metadata.source_label
    #[serde(default)]
    pub runtime_source_label: Option<String>,
    /// 上次刷新的结果状态（结构化，selector 层负责 i18n 格式化）
    #[serde(default)]
    pub update_status: Option<UpdateStatus>,
    /// 最近一次失败的稳定语义载荷
    #[serde(default)]
    pub last_failure: Option<ProviderFailure>,
    /// 错误类型分类（用于 UI 决定操作）
    #[serde(default)]
    pub error_kind: ErrorKind,
    /// 上次成功刷新的时刻（不序列化，用于计算相对时间）
    #[serde(skip)]
    pub last_refreshed_instant: Option<Instant>,
    /// 设置 UI 能力声明（运行时由 ProviderManager 填充，不序列化）
    #[serde(skip)]
    pub settings_capability: SettingsCapability,
    #[serde(skip)]
    pub extra_auth_methods: Vec<crate::models::AuthMethod>,
    /// Provider 能力层级（运行时由 ProviderManager 填充，不序列化）
    #[serde(skip)]
    pub provider_capability: ProviderCapability,
    /// 身份守卫基线：首次成功刷新观测到的远端身份（当前取 account_email）。
    /// 只在未绑定时记录；之后观测到不同身份视为"本机登录已切换"。
    #[serde(skip)]
    pub bound_identity: Option<String>,
    /// 当前观测身份与基线不一致（用户在本机/托管目录换了登录）。
    /// 期间新样本不进历史、不触发配额告警；身份恢复后自动解除。
    #[serde(skip)]
    pub identity_switched: bool,
}

/// serde 默认值：反序列化旧数据时，provider_id 用 Claude 作占位
fn default_provider_id() -> ProviderId {
    ProviderId::BuiltIn(ProviderKind::Claude)
}

impl ProviderStatus {
    /// 获取 ProviderKind 分类（从 provider_id 派生）
    pub fn kind(&self) -> ProviderKind {
        self.provider_id.kind()
    }

    /// 创建运行时 Provider 状态。
    ///
    /// 调用方必须保证 `provider_id.kind()` 与 `metadata.kind` 一致。
    /// 这里使用 `debug_assert_eq!` 在开发/测试阶段尽早暴露错误组合，
    /// release 构建则保持零额外开销。
    pub fn new(provider_id: ProviderId, metadata: ProviderMetadata) -> Self {
        debug_assert_eq!(
            provider_id.kind(),
            metadata.kind,
            "provider_id 与 metadata.kind 不一致: {:?} vs {:?}",
            provider_id,
            metadata.kind
        );
        Self {
            provider_id,
            metadata,
            connection: ConnectionStatus::Disconnected,
            quotas: vec![],
            rate_limit_resets: RateLimitResetSnapshot::default(),
            account_label: None,
            account_email: None,
            account_tier: None,
            runtime_source_label: None,
            update_status: None,
            last_failure: None,
            error_kind: ErrorKind::default(),
            last_refreshed_instant: None,
            settings_capability: SettingsCapability::default(),
            extra_auth_methods: Vec::new(),
            provider_capability: ProviderCapability::default(),
            bound_identity: None,
            identity_switched: false,
        }
    }

    pub fn mark_refreshing(&mut self) {
        self.connection = ConnectionStatus::Refreshing;
    }

    pub fn mark_refresh_succeeded(&mut self, data: RefreshData, refreshed_at: Instant) {
        self.quotas = data.quotas;
        self.rate_limit_resets = data.rate_limit_resets;
        self.account_email = data.account_email;
        self.account_tier = data.account_tier;
        self.runtime_source_label = data.source_label;
        self.connection = ConnectionStatus::Connected;
        self.last_refreshed_instant = Some(refreshed_at);
        self.update_status = None;
        self.last_failure = None;
        self.error_kind = ErrorKind::default();
        self.update_identity_guard();
    }

    /// 身份守卫：有远端身份信号时与基线比对。
    /// 无身份信号的来源（纯密钥型）跳过守卫，不误伤。
    fn update_identity_guard(&mut self) {
        let Some(observed) = self.account_email.as_deref() else {
            return;
        };
        match &self.bound_identity {
            None => self.bound_identity = Some(observed.to_string()),
            Some(bound) => self.identity_switched = bound != observed,
        }
    }

    /// 判定一份新拉取的数据是否属于别的账号（未落基线前不算切换）。
    pub fn identity_would_switch(&self, data: &RefreshData) -> bool {
        match (&self.bound_identity, &data.account_email) {
            (Some(bound), Some(observed)) => bound != observed,
            _ => false,
        }
    }

    pub fn mark_unavailable(&mut self, failure: ProviderFailure) {
        if self.connection != ConnectionStatus::Connected {
            self.connection = ConnectionStatus::Disconnected;
        }
        self.last_failure = Some(failure);
    }

    /// 同步 provider 定义层数据（metadata + settings capability），保留运行时状态。
    ///
    /// 返回 true 表示 definition 发生变化。
    pub fn sync_definition_from(&mut self, other: &ProviderStatus) -> bool {
        let mut changed = false;
        if self.metadata != other.metadata {
            self.metadata = other.metadata.clone();
            changed = true;
        }
        if self.settings_capability != other.settings_capability {
            self.settings_capability = other.settings_capability.clone();
            changed = true;
        }
        if self.provider_capability != other.provider_capability {
            self.provider_capability = other.provider_capability;
            changed = true;
        }
        if self.account_label != other.account_label {
            self.account_label = other.account_label.clone();
            changed = true;
        }
        changed
    }

    /// 标记刷新失败，同时设置错误类型
    pub fn mark_refresh_failed(&mut self, failure: ProviderFailure, error_kind: ErrorKind) {
        if self.quotas.is_empty() {
            self.connection = ConnectionStatus::Error;
        } else {
            self.connection = ConnectionStatus::Connected;
        }
        self.update_status = Some(UpdateStatus::Failed);
        self.last_failure = Some(failure);
        self.error_kind = error_kind;
    }

    /// 刷新被协调器跳过（未实际执行）时的状态收敛。
    ///
    /// 前台为立即反馈会乐观标记 Refreshing，但与协调器的最终判定（cooldown /
    /// in-flight / disabled）可能不一致。此方法把"跳过"收敛回可展示状态，
    /// 避免 UI 永久停留在 Refreshing。保留 quotas / update_status / last_failure
    /// 等历史信息，仅收敛连接状态。返回 true 表示发生了状态变化。
    pub fn mark_skipped(&mut self) -> bool {
        if self.connection != ConnectionStatus::Refreshing {
            return false;
        }
        self.connection = if self.quotas.is_empty() {
            ConnectionStatus::Disconnected
        } else {
            ConnectionStatus::Connected
        };
        true
    }

    // 元数据代理方法（由宏生成，保持 30+ 处调用点兼容）
    delegate_metadata!(
        display_name -> display_name,
        icon_asset -> icon_asset,
        dashboard_url -> dashboard_url,
        brand_name -> brand_name,
        account_hint -> account_hint,
    );

    pub fn source_label(&self) -> &str {
        self.runtime_source_label
            .as_deref()
            .unwrap_or(&self.metadata.source_label)
    }

    /// 用户可见展示名：默认账号为 `display_name`，账号实例为 `display_name · label`。
    /// label 缺省时用实例 slug 兜底。
    pub fn display_label(&self) -> std::borrow::Cow<'_, str> {
        match &self.account_label {
            Some(label) => {
                std::borrow::Cow::Owned(format!("{} · {}", self.metadata.display_name, label))
            }
            None => std::borrow::Cow::Borrowed(self.metadata.display_name.as_str()),
        }
    }

    pub fn supports_refresh(&self) -> bool {
        self.provider_capability.supports_refresh()
    }
}

// ============================================================================
// Tests
// ============================================================================
