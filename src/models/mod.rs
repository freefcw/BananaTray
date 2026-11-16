mod auth;
mod custom_provider_lifecycle;
mod layout;
pub mod newapi;
mod provider;
mod quota;
mod script_provider;
mod settings;
#[cfg(test)]
pub(crate) mod test_helpers;

// 统一 re-export，保持外部 `use crate::models::Xxx` 路径不变
pub use auth::{
    key_account_id_keys, normalize_accounts, valid_account_slug, AccountParams, AuthMethod,
    AuthSource, ProviderAccount, ResolvedAuth,
};
pub use custom_provider_lifecycle::{
    CustomProviderLifecycleFailure, CustomProviderSaveSuccess, NewApiSaveSuccess,
    ScriptProviderDeleteSuccess, ScriptProviderSaveSuccess,
};
pub use layout::{
    compute_popup_height_detailed, compute_popup_height_for_overview,
    compute_popup_height_for_quotas, reset_card_height, reset_popup_extra, PopupLayout,
};
pub use newapi::{
    build_newapi_config_from_fields, format_divisor_value, format_optional_divisor_value,
    newapi_provider_id, parse_divisor_input, NewApiConfig, NewApiDivisorError, NewApiEditData,
    NewApiFormError,
};
pub use provider::{
    NavTab, ProviderCapability, ProviderDescriptor, ProviderId, ProviderKind, ProviderMetadata,
    SettingsCapability, TokenEditMode, TokenInputCapability, TokenInputState,
};
pub use quota::{
    ConnectionStatus, ErrorKind, FailureAdvice, FailureReason, ProviderFailure, ProviderStatus,
    QuotaDetailSpec, QuotaInfo, QuotaLabelSpec, QuotaMeasurement, QuotaRuleOverrides, QuotaRules,
    QuotaThresholdTarget, QuotaThresholdUnit, QuotaThresholds, QuotaThresholdsError, QuotaType,
    RateLimitReset, RateLimitResetPresentation, RateLimitResetSnapshot, RefreshData, StatusLevel,
    UpdateStatus,
};
pub use script_provider::{
    parse_script_stdout, parse_script_timeout_secs, script_provider_id,
    script_provider_id_from_slug, script_provider_slug, unique_script_provider_id,
    ScriptProviderConfig, ScriptProviderEditData, ScriptProviderQuotaPreview,
    ScriptProviderTestResult, DEFAULT_SCRIPT_INTERPRETER, DEFAULT_SCRIPT_TIMEOUT_MS,
};
pub use settings::{
    valid_retention_days, AppSettings, AppTheme, DisplaySettings, HistorySettings, LoggingSettings,
    NavTabStyle, NotificationSettings, ProviderConfig, ProviderLayoutItem, ProviderSettings,
    QuotaCardHistoryRange, QuotaCardStyle, QuotaDisplayMode, SavedWindowPosition, SystemSettings,
    TrayIconStyle, TrayPopupSettings, DEFAULT_RETENTION_DAYS, RETENTION_PRESETS,
};
