#[cfg(any(target_os = "linux", test))]
mod dbus_dto;
mod debug;
mod format;
mod history;
pub use history::{
    history_hover_hit, history_hover_lines, hover_chip_origin, HistoryHoverHit, HistoryHoverMark,
};
mod issue_report;
mod settings;
mod tray;

// ============================================================================
// ViewModel 类型定义（所有 selector 的共享产出物）
// ============================================================================

use super::state::{FormIdentity, HeaderStatusKind};
use crate::history::HistoryUnit;
use crate::models::{
    NewApiEditData, ProviderCapability, ProviderId, QuotaCardStyle, QuotaDisplayMode, QuotaInfo,
    QuotaThresholdUnit, QuotaThresholds, ScriptProviderEditData, ScriptProviderTestResult,
    SettingsCapability, StatusLevel,
};

// ── Tray 弹出窗口 ──

#[derive(Debug, Clone)]
pub struct HeaderViewState {
    pub status_text: String,
    pub status_kind: HeaderStatusKind,
    /// 当前 Provider 最近一次刷新失败但保留缓存配额时的失败原因提示
    pub failure_hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GlobalActionsViewState {
    pub show_refresh: bool,
    pub refresh: RefreshButtonViewState,
}

/// 刷新按钮的目标：单个 Provider 或全部
#[derive(Debug, Clone)]
pub enum RefreshTarget {
    /// 刷新指定 Provider（Provider 详情页）
    One(ProviderId),
    /// 刷新所有已启用 Provider（Overview 页）
    All,
}

#[derive(Debug, Clone)]
pub struct RefreshButtonViewState {
    /// 刷新目标（None = 无可刷新目标，如 Settings 页）
    pub target: Option<RefreshTarget>,
    pub is_refreshing: bool,
    pub label: String,
}

#[derive(Debug, Clone)]
pub enum ProviderDetailViewState {
    Disabled(DisabledProviderViewState),
    Missing { message: String },
    Panel(ProviderPanelViewState),
}

#[derive(Debug, Clone)]
pub struct DisabledProviderViewState {
    pub id: ProviderId,
    pub icon: String,
    pub title: String,
    pub hint: String,
}

#[derive(Debug, Clone)]
pub struct ProviderPanelViewState {
    pub id: ProviderId,
    pub show_dashboard: bool,
    pub account: Option<Box<AccountInfoViewState>>,
    /// 无账户卡片时，若最近一次刷新失败且仍展示缓存配额，用于在面板中提示陈旧数据状态与原因
    pub stale_failure: Option<Box<StaleFailureViewState>>,
    pub body: ProviderBodyViewState,
    pub quota_display_mode: QuotaDisplayMode,
    /// 配额卡画法。圆圈样式平时把折线放在圆环右侧；点开放大后折线变成一张卡的高度。
    pub quota_card_style: QuotaCardStyle,
    /// 配额卡内嵌用量折线（近 24 小时或本周期，跟「卡片折线」设置走）；
    /// 无成功样本或尚未加载时为空，UI 不渲染。
    pub history_charts: Vec<HistoryChartView>,
    /// 这个 provider 里被点开放大的折线对应的 quota_key。
    pub expanded_history_keys: Vec<String>,
    /// Codex 可兑换限流重置。不是配额卡。
    ///
    /// 装箱是为了不把 `ProviderDetailViewState::Panel` 撑过 clippy 的枚举体积阈值。
    pub resets: Option<Box<RateLimitResetSectionView>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleFailureViewState {
    pub updated_text: String,
    pub failure_hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetExpiryUrgency {
    Unknown,
    Critical,
    Warning,
    Safe,
}

/// 账户信息卡片 ViewModel
#[derive(Debug, Clone)]
pub struct AccountInfoViewState {
    /// 账户邮箱
    pub email: String,
    /// 套餐名称（如 "Pro", "Max"）
    pub tier: Option<String>,
    /// 数据来源的用户向展示文案（正常同步时展示，避免与窗口顶栏重复显示相对时间）
    pub source_text: String,
    /// 上次更新时间描述（刷新失败时明示失败与数据年龄，不冒充正常）
    pub updated_text: String,
    /// 刷新失败原因（tooltip 展示；None 表示最近刷新成功或无失败记录）
    pub failure_hint: Option<String>,
    /// 可打开的 Dashboard 链接（None 表示不可点击）
    pub dashboard_url: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ProviderBodyViewState {
    Refreshing {
        provider_name: String,
    },
    Quotas {
        quotas: Vec<QuotaDisplayViewState>,
        generation: u64,
    },
    Empty(ProviderEmptyViewState),
}

#[derive(Debug, Clone)]
pub struct ProviderEmptyViewState {
    pub id: ProviderId,
    pub title: String,
    pub message: String,
    pub is_error: bool,
    pub action: Option<ProviderEmptyAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderEmptyAction {
    OpenSettings,
    RetryRefresh,
}

// ── Overview 总览面板 ──

/// Overview 总览面板 ViewModel
#[derive(Debug, Clone)]
pub struct OverviewViewState {
    pub items: Vec<OverviewItemViewState>,
}

/// 单个 Provider 在 Overview 中的紧凑展示
#[derive(Debug, Clone)]
pub struct OverviewItemViewState {
    pub id: ProviderId,
    pub icon: String,
    pub display_name: String,
    pub status: OverviewItemStatus,
    /// 上次刷新失败（当前展示的是陈旧旧值）→ 名称旁挂「更新失败」徽标
    pub refresh_failed: bool,
    /// 失败原因提示（徽标 tooltip，selector 预计算好文案）
    pub failure_hint: Option<String>,
}

/// Overview 单项的状态展示
#[derive(Debug, Clone)]
pub enum OverviewItemStatus {
    /// 有有效配额数据（所有展示值已由 selector 预计算）
    Quota {
        /// 总体最差状态等级（用于状态点颜色）
        status_level: StatusLevel,
        /// 所有可见配额（主额度在前，其余按 status_level 降序，最差的在前）
        quotas: Vec<OverviewQuotaItem>,
        /// 是否展开显示全部配额（进程内记忆；单配额时无意义）
        expanded: bool,
    },
    /// 正在刷新
    Refreshing,
    /// 错误或无数据
    Error { message: String },
    /// 未连接
    Disconnected,
}

/// Overview 中单个配额的预计算展示数据
#[derive(Debug, Clone)]
pub struct OverviewQuotaItem {
    /// 语言无关的稳定标识符（`QuotaInfo::stable_key`），用于匹配主额度设置
    pub quota_key: String,
    /// 配额名称（如 "Session"、"Weekly"）
    pub label: String,
    /// 预计算的显示文本（如 "70%"、"$15.00"）
    pub display_text: String,
    /// 进度条比例 [0.0, 1.0]
    pub bar_ratio: f32,
    /// 是否为无总额上限的纯余额/按量计费项（Overview 不画百分比填充条）
    pub is_balance_only: bool,
    /// 此配额的状态等级
    pub status_level: StatusLevel,
}

/// 单个配额的展示 ViewModel。
///
/// `quota` 保留数值语义与状态计算能力，`label/detail` 则由 selector 基于当前 locale
/// 生成，避免把最终展示字符串缓存在 `ProviderStatus` 中。
#[derive(Debug, Clone)]
pub struct QuotaDisplayViewState {
    pub quota: QuotaInfo,
    pub label: String,
    pub detail: String,
    pub status_level: StatusLevel,
    /// 托盘卡片是否显示“隐藏”按钮：只给余额 ≤ 0 的超额用量卡。余额为正时隐藏
    /// 会在下次刷新自动撤销，按钮没有意义。
    pub hideable: bool,
}

/// 一条限流重置的展示文案。时间未知时用本地化占位，不画成额度或次数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitResetRowView {
    pub reset_type: String,
    pub granted_at: String,
    /// 到期时刻加剩余天数，给悬浮提示和 D-Bus。
    pub expires_at: String,
    /// 到期时刻，不含剩余天数。
    pub expires_on: String,
    /// 剩余天数，如「7 天」。没有时刻时为空，避免和未知时间挤在同一列。
    pub expires_in: Option<String>,
    pub expiry_urgency: ResetExpiryUrgency,
}

/// 重置区：有明细时逐条展示类型和时间；缺明细时只留一句数量说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitResetSectionView {
    pub rows: Vec<RateLimitResetRowView>,
    pub summary: Option<String>,
}

// ── Settings 窗口 ──

#[derive(Debug, Clone)]
pub struct SettingsProvidersTabViewState {
    pub account_providers: Vec<AvailableProviderItem>,
    pub hidden_accounts: Vec<AvailableProviderItem>,
    pub account_write_pending: bool,
    pub items: Vec<SettingsProviderListItemViewState>,
    pub detail: SettingsProviderDetailViewState,
    pub right_pane: SettingsProviderRightPaneViewState,
    /// 可添加的 Provider 列表（供选择面板使用）
    pub available_providers: Vec<AvailableProviderItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SettingsProviderRightPaneViewState {
    AccountForm(AccountFormViewState),
    Detail,
    ProviderPicker,
    NewApiForm {
        identity: FormIdentity,
        edit_data: Option<NewApiEditData>,
    },
    ScriptProviderForm {
        identity: FormIdentity,
        edit_data: Option<ScriptProviderEditData>,
        testing: bool,
        test_result: Option<ScriptProviderTestResult>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccountFormViewState {
    pub kind: crate::models::ProviderKind,
    pub id: Option<ProviderId>,
    pub provider_name: String,
    pub label: String,
    pub source: Option<crate::models::AuthSource>,
    pub methods: Vec<crate::models::AuthMethod>,
    pub has_token: bool,
    pub saving: bool,
    pub oauth_login_waiting: bool,
    pub oauth_login_url: Option<String>,
    pub error: Option<super::AccountError>,
}

#[derive(Debug, Clone)]
pub struct SettingsProviderAccountItem {
    pub id: ProviderId,
    pub label: String,
    pub method: Option<crate::models::AuthMethod>,
    pub enabled: bool,
    pub in_sidebar: bool,
}

/// 可添加到 sidebar 的 Provider 项
#[derive(Debug, Clone)]
pub struct AvailableProviderItem {
    pub id: ProviderId,
    pub icon: String,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct SettingsProviderListItemViewState {
    pub id: ProviderId,
    pub icon: String,
    pub display_name: String,
    pub is_selected: bool,
    pub is_enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuotaThresholdUnitViewState {
    pub unit: QuotaThresholdUnit,
    pub override_thresholds: Option<QuotaThresholds>,
    pub effective: QuotaThresholds,
}

#[derive(Debug, Clone)]
pub struct SettingsProviderDetailViewState {
    pub account_methods: Vec<crate::models::AuthMethod>,
    pub accounts: Vec<SettingsProviderAccountItem>,
    pub account_write_pending: bool,
    pub confirming_delete_account: bool,
    pub deleting_account: bool,
    pub account_delete_error: Option<super::AccountError>,
    pub id: ProviderId,
    pub icon: String,
    pub display_name: String,
    pub subtitle: String,
    pub is_enabled: bool,
    pub can_refresh: bool,
    pub detail_tab: super::state::ProviderDetailTab,
    pub show_quota_visibility: bool,
    pub confirming_remove: bool,
    pub confirming_delete_newapi: bool,
    pub confirming_delete_script_provider: bool,
    pub provider_capability: ProviderCapability,
    pub info: SettingsProviderInfoViewState,
    pub usage: SettingsProviderUsageViewState,
    pub settings_capability: SettingsCapability,
    pub token_input: TokenInputDisplayState,
    pub quota_display_mode: QuotaDisplayMode,
    /// 该 Provider 生效的配额卡样式（覆盖优先，否则跟随全局）。
    pub quota_card_style: QuotaCardStyle,
    /// 该 Provider 显式设置的样式覆盖；`None` 表示跟随全局。
    pub quota_card_style_override: Option<QuotaCardStyle>,
    /// 全局配额卡样式（「显示」设置页），「跟随全局」标签展示用。
    pub global_quota_card_style: QuotaCardStyle,
    /// 「额度样式」覆盖下拉的开合状态。
    pub quota_card_style_dropdown_open: bool,
    pub quota_usage_step_pct: Option<u8>,
    pub global_quota_usage_step_pct: u8,
    pub show_quota_thresholds: bool,
    pub quota_thresholds: Vec<QuotaThresholdUnitViewState>,
    /// 配额可见性列表（用于设置 UI 中的勾选框）
    pub quota_visibility: Vec<QuotaVisibilityItem>,
    pub history: SettingsProviderHistoryViewState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenInputDisplayState {
    Loading,
    Ready(crate::models::TokenInputState),
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct SettingsProviderHistoryViewState {
    pub range: crate::history::HistoryRange,
    pub retention_override: Option<u16>,
    pub effective_days: u16,
    pub dropdown_open: bool,
    pub confirming_clear: bool,
    pub phase: SettingsProviderHistoryPhase,
}

#[derive(Debug, Clone)]
pub enum SettingsProviderHistoryPhase {
    Message(String),
    Charts(Vec<HistoryChartView>),
}

/// 折线图视图数据：设置页与托盘弹窗共用，坐标已归一到 0..1。
///
/// `quota_key` 与 `QuotaInfo::stable_key` 相同，托盘用它把折线放进对应配额卡。
/// 一张图可以有多条 `lines`：设置页在合并打开时，把单位和含义相同的配额画在一起。
/// `axis` 的横轴是样本起止时间，纵轴是留白后的共用刻度。
#[derive(Debug, Clone)]
pub struct HistoryChartView {
    pub quota_key: String,
    pub title: String,
    pub lines: Vec<HistoryLineView>,
    pub axis: HistoryChartAxisView,
    /// 「本周期」视图的辅助线数据；普通范围图为 `None`。
    pub period: Option<HistoryPeriodView>,
}

/// 本周期视图的辅助线，坐标同样归一到 0..1。横轴两端是周期起点和重置时间。
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryPeriodView {
    /// 理想配速虚线：周期起点满额、重置时用完。剩余从 1 走到 0，已用从 0 走到 1。
    pub pace_start_y_ratio: f64,
    pub pace_end_y_ratio: f64,
    /// 「现在」竖线的位置。
    pub now_x_ratio: f64,
    /// 纵轴中线文字，如 `50%`。
    pub y_mid: String,
}

/// 图上的一条配额折线。`color_index` 只决定颜色顺序，具体颜色由界面取。
#[derive(Debug, Clone)]
pub struct HistoryLineView {
    pub quota_key: String,
    pub title: String,
    pub color_index: usize,
    pub segments: Vec<HistorySegmentView>,
}

/// 折线坐标文字。纵轴数字只在整条序列共用一把刻度时有值；持平时 `y_min` 为空。
/// `x_start` / `x_end` 是第一个和最后一个样本的本地时间。
/// `x_start_ms` / `x_end_ms` 含两端留白，悬停用它把指针换回时间。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryChartAxisView {
    pub y_label: String,
    pub y_max: String,
    pub y_min: String,
    pub x_start: String,
    pub x_end: String,
    pub x_start_ms: i64,
    pub x_end_ms: i64,
}

#[derive(Debug, Clone)]
pub struct HistorySegmentView {
    pub unit: HistoryUnit,
    pub points: Vec<HistoryPointView>,
}

/// 一个已经投影到当前额度显示的样本。`y` 是图上的数值，不是格式化后的刻度文字。
#[derive(Debug, Clone)]
pub struct HistoryPointView {
    pub at_ms: i64,
    pub y: f64,
    pub x_ratio: f64,
    pub y_ratio: f64,
    pub gap_before: bool,
}

/// 单个配额在托盘弹窗中的可见性状态
#[derive(Debug, Clone)]
pub struct QuotaVisibilityItem {
    /// 配额标签（i18n，仅用于 UI 显示）
    pub label: String,
    /// 语言无关的稳定标识符（来自 QuotaType::stable_key()，用于持久化和 action 传递）
    pub quota_key: String,
    /// 是否在托盘弹窗中显示
    pub visible: bool,
    /// 是否为总览主额度（折叠态优先展示）
    pub is_primary: bool,
}

#[derive(Debug, Clone)]
pub struct SettingsProviderInfoViewState {
    pub summary_text: String,
    pub state_text: String,
    pub source_text: String,
    pub updated_text: String,
    pub status_text: String,
    pub status_kind: SettingsProviderStatusKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsProviderStatusKind {
    Neutral,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub enum SettingsProviderUsageViewState {
    Disabled {
        message: String,
    },
    Quotas {
        quotas: Vec<QuotaDisplayViewState>,
        resets: Option<RateLimitResetSectionView>,
    },
    Error {
        title: String,
        message: String,
    },
    Empty {
        message: String,
    },
    Missing {
        message: String,
    },
}

// ============================================================================
// Re-exports：保持 `use crate::application::selectors::xxx` 路径不变
// ============================================================================

#[cfg(any(target_os = "linux", test))]
pub use dbus_dto::{
    DBusHeaderInfo, DBusProviderEntry, DBusQuotaEntry, DBusQuotaSnapshot, DBusRateLimitReset,
};
pub use debug::{
    build_debug_info_text, debug_tab_view_state, format_debug_console_logs, DebugContext,
    DebugTabViewState, EnvironmentRowKind, LogLevelColor,
};
#[cfg(test)]
pub(crate) use format::display_source_label;
#[allow(unused_imports)] // app feature 下 ui/widgets 使用
pub(crate) use format::{
    format_quota_card_detail_text, format_quota_card_display_text, format_quota_card_has_unit,
    format_quota_card_mode_label, format_quota_status_label, quota_ring_fill_ratio,
};
#[allow(unused_imports)]
pub(crate) use format::{format_quota_label, format_quota_remaining_text};
#[allow(unused_imports)]
pub use issue_report::{build_issue_report, build_issue_url, IssueReportContext};
pub use settings::settings_providers_tab_view_state;
#[cfg(any(target_os = "linux", test))]
pub(crate) use tray::compact_quota_bar_ratio;
#[cfg(any(target_os = "linux", test))]
pub(crate) use tray::compact_quota_display_text;
pub use tray::{
    header_view_state, overview_view_state, provider_detail_view_state, provider_nav_alert_level,
    tray_global_actions_view_state,
};
