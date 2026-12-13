mod accounts;
mod action;
pub use accounts::{AccountError, AccountOAuthPayload, AccountWrite};
pub(crate) mod effect;
pub(crate) mod newapi_ops;
mod quota_alert;
mod reducer;
pub(crate) mod script_provider_ops;
mod selectors;
pub(crate) mod state;

pub use action::{AccountSubmission, AppAction, DebugNotificationKind, SettingChange};
pub use effect::{
    AppEffect, CommonEffect, ContextEffect, DebugEffect, NewApiEffect, NotificationEffect,
    RefreshEffect, ScriptProviderEffect, SettingsEffect, TrayIconRequest,
};
pub use quota_alert::{AlertEngine, QuotaNotificationEvent, QuotaObservation};
#[cfg(test)]
pub(crate) use reducer::reduce;
pub use reducer::{build_config_sync_request, reduce_at, ReductionTime};
#[cfg(test)]
pub(crate) use selectors::display_source_label;
pub use selectors::{
    build_debug_info_text, build_issue_report, build_issue_url, debug_tab_view_state,
    format_debug_console_logs, header_view_state, history_hover_hit, history_hover_lines,
    hover_chip_origin, overview_view_state, provider_detail_view_state, provider_nav_alert_level,
    settings_providers_tab_view_state, tray_global_actions_view_state, AccountFormViewState,
    AccountInfoViewState, AvailableProviderItem, DebugContext, DebugTabViewState,
    DisabledProviderViewState, EnvironmentRowKind, HistoryChartAxisView, HistoryChartView,
    HistoryHoverHit, HistoryHoverMark, HistoryLineView, HistoryPeriodView, HistoryPointView,
    HistorySegmentView, IssueReportContext, LogLevelColor, OverviewItemStatus,
    OverviewItemViewState, OverviewQuotaItem, ProviderBodyViewState, ProviderDetailViewState,
    ProviderEmptyAction, ProviderEmptyViewState, ProviderPanelViewState, QuotaDisplayViewState,
    QuotaThresholdUnitViewState, QuotaVisibilityItem, RateLimitResetRowView,
    RateLimitResetSectionView, RefreshTarget, ResetExpiryUrgency, SettingsProviderAccountItem,
    SettingsProviderDetailViewState, SettingsProviderHistoryPhase,
    SettingsProviderHistoryViewState, SettingsProviderInfoViewState,
    SettingsProviderListItemViewState, SettingsProviderRightPaneViewState,
    SettingsProviderStatusKind, SettingsProviderUsageViewState, SettingsProvidersTabViewState,
    TokenInputDisplayState,
};
#[allow(unused_imports)] // app feature 下 ui/widgets / platform 通知使用
pub(crate) use selectors::{
    format_quota_card_detail_text, format_quota_card_display_text, format_quota_card_has_unit,
    format_quota_card_mode_label, format_quota_label, format_quota_remaining_text,
    format_quota_status_label, quota_ring_fill_ratio,
};
#[cfg(any(target_os = "linux", test))]
#[allow(unused_imports)]
pub use selectors::{
    DBusHeaderInfo, DBusProviderEntry, DBusQuotaEntry, DBusQuotaSnapshot, DBusRateLimitReset,
};
#[allow(unused_imports)] // app/UI 和 reducer 测试通过 application facade 使用这些状态类型
pub use state::{
    AppSession, FormIdentity, GlobalHotkeyError, HeaderStatusKind, ProviderDetailTab,
    SettingsModalState, SettingsTab,
};
