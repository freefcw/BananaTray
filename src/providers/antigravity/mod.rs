mod cli_source;
mod hub_source;
mod quota_summary;

use super::ProviderError;
use super::{AiProvider, ProviderCapabilities, ProviderExecutionContext, ProviderResult};
use crate::models::{ProviderDescriptor, ProviderKind, ProviderMetadata, RefreshData};
use anyhow::Result;
use async_trait::async_trait;
use log::{debug, warn};
#[cfg(test)]
use quota_summary::CLOUD_API_SOURCE_LABEL;
use quota_summary::LOCAL_API_SOURCE_LABEL;
use std::borrow::Cow;

const UNAVAILABLE_MESSAGE: &str = "Antigravity hub daemon and agy CLI are both unavailable";

super::define_unit_provider!(AntigravityProvider);

#[async_trait]
impl AiProvider for AntigravityProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Cow::Borrowed("antigravity:api"),
            metadata: ProviderMetadata {
                kind: ProviderKind::Antigravity,
                display_name: "Antigravity".into(),
                brand_name: "Codeium".into(),
                icon_asset: "src/icons/provider-antigravity.svg".into(),
                dashboard_url: String::new(),
                account_hint: "Codeium account".into(),
                source_label: LOCAL_API_SOURCE_LABEL.into(),
            },
        }
    }

    async fn check_availability(&self, _ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        if hub_source::is_available() || cli_source::is_available() {
            Ok(())
        } else {
            Err(ProviderError::unavailable(UNAVAILABLE_MESSAGE))
        }
    }

    async fn refresh(&self, _ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        Ok(refresh_antigravity()?)
    }
}

fn refresh_antigravity() -> Result<RefreshData> {
    refresh_antigravity_with_sources(
        hub_source::fetch_refresh_data,
        cli_source::fetch_refresh_data,
    )
}

/// 唯一编排入口：`hub (本地运行中的 Antigravity Hub Daemon) → cli (agy usage --json)`。
/// 闭包注入便于单测 fallback 顺序与错误收敛策略。
fn refresh_antigravity_with_sources(
    fetch_hub: impl FnOnce() -> Result<RefreshData>,
    fetch_cli: impl FnOnce() -> Result<RefreshData>,
) -> Result<RefreshData> {
    let hub_err = match fetch_hub() {
        Ok(data) => return Ok(data),
        Err(err) => err,
    };
    log_source_failure("local hub", &hub_err, "trying agy CLI");

    let cli_err = match fetch_cli() {
        Ok(data) => return Ok(data),
        Err(err) => err,
    };
    log_source_failure("agy CLI", &cli_err, "all sources exhausted");

    // 1. 优先保留结构化认证错误：CLI（带 `agy login` 建议）> 本地 Hub。
    if let Some(auth_error) = extract_auth_error(&cli_err).or_else(|| extract_auth_error(&hub_err))
    {
        return Err(auth_error.into());
    }

    // 2. 至少一路超时，且另一路同样超时或预期缺失（未运行 / 未安装）时统一归类为 Timeout。
    if is_timeout_only(&hub_err, &cli_err) {
        return Err(ProviderError::Timeout.into());
    }

    // 3. 若其中一路只是预期缺失，另一路给出了明确的结构化错误，直接保留该错误。
    if is_expected_absence(&hub_err) {
        if let Some(provider_err) = cli_err.downcast_ref::<ProviderError>() {
            return Err(provider_err.clone().into());
        }
    }
    if is_expected_absence(&cli_err) {
        if let Some(provider_err) = hub_err.downcast_ref::<ProviderError>() {
            return Err(provider_err.clone().into());
        }
    }

    Err(ProviderError::fetch_failed(&format!(
        "all sources failed: local hub error: {hub_err}; agy CLI error: {cli_err}"
    ))
    .into())
}

/// “未运行 / 未安装”类预期缺失只记 `debug!`，真实运行异常记 `warn!`。
fn log_source_failure(source: &str, err: &anyhow::Error, next_step: &str) {
    if is_expected_absence(err) {
        debug!(
            target: "providers",
            "Antigravity {} unavailable ({}), {}",
            source,
            err,
            next_step
        );
    } else {
        warn!(
            target: "providers",
            "Antigravity {} failed: {}, {}",
            source,
            err,
            next_step
        );
    }
}

fn is_expected_absence(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref::<ProviderError>(),
        Some(ProviderError::Unavailable { .. } | ProviderError::CliNotFound { .. })
    )
}

fn is_timeout(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref::<ProviderError>(),
        Some(ProviderError::Timeout)
    )
}

fn is_timeout_only(hub_err: &anyhow::Error, cli_err: &anyhow::Error) -> bool {
    let any_timeout = is_timeout(hub_err) || is_timeout(cli_err);
    let only_timeout_or_absent = (is_timeout(hub_err) || is_expected_absence(hub_err))
        && (is_timeout(cli_err) || is_expected_absence(cli_err));
    any_timeout && only_timeout_or_absent
}

fn extract_auth_error(err: &anyhow::Error) -> Option<ProviderError> {
    match err.downcast_ref::<ProviderError>() {
        Some(error @ ProviderError::AuthRequired { .. })
        | Some(error @ ProviderError::SessionExpired { .. }) => Some(error.clone()),
        _ => None,
    }
}

impl ProviderCapabilities for AntigravityProvider {}

#[cfg(test)]
fn assert_source_labels_are_translated() {
    use crate::application::display_source_label;
    use crate::models::test_helpers::setup_test_locale;

    let _locale_guard = setup_test_locale();
    let custom_fallback = display_source_label("no-such-source-label");
    let cli_fallback = display_source_label("no-such cli");
    for raw in [CLOUD_API_SOURCE_LABEL, LOCAL_API_SOURCE_LABEL] {
        let label = display_source_label(raw);
        assert!(
            label != custom_fallback && label != cli_fallback,
            "Antigravity source_label {raw:?} 未收录，会回落到通用文案 {label:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{FailureAdvice, QuotaInfo, QuotaType};

    #[test]
    fn dynamic_source_labels_have_their_own_translation() {
        super::assert_source_labels_are_translated();
    }

    fn hub_quota() -> RefreshData {
        RefreshData::with_account(
            vec![QuotaInfo::with_key_from_remaining_fraction(
                "Gemini:gemini-weekly",
                "Weekly",
                0.85,
                QuotaType::Weekly,
                None,
            )],
            None,
            None,
        )
        .with_source_label(LOCAL_API_SOURCE_LABEL)
    }

    fn cli_quota() -> RefreshData {
        RefreshData::with_account(
            vec![QuotaInfo::with_key_from_remaining_fraction(
                "Gemini:cli-weekly",
                "Weekly",
                0.8,
                QuotaType::Weekly,
                None,
            )],
            None,
            None,
        )
        .with_source_label(CLOUD_API_SOURCE_LABEL)
    }

    #[test]
    fn test_refresh_prefers_hub_over_cli() {
        let data = refresh_antigravity_with_sources(
            || Ok(hub_quota()),
            || -> Result<RefreshData> { panic!("cli should not run after hub success") },
        )
        .unwrap();

        assert_eq!(data.source_label.as_deref(), Some(LOCAL_API_SOURCE_LABEL));
        assert_eq!(data.quotas[0].stable_key, "Gemini:gemini-weekly");
    }

    #[test]
    fn test_refresh_falls_back_to_cli_when_hub_unavailable() {
        let data = refresh_antigravity_with_sources(
            || Err(ProviderError::unavailable("hub not running").into()),
            || Ok(cli_quota()),
        )
        .unwrap();

        assert_eq!(data.source_label.as_deref(), Some(CLOUD_API_SOURCE_LABEL));
        assert_eq!(data.quotas[0].stable_key, "Gemini:cli-weekly");
    }

    #[test]
    fn test_refresh_falls_back_to_cli_when_hub_returns_auth_required() {
        let data = refresh_antigravity_with_sources(
            || Err(ProviderError::auth_required(None).into()),
            || Ok(cli_quota()),
        )
        .unwrap();

        assert_eq!(data.source_label.as_deref(), Some(CLOUD_API_SOURCE_LABEL));
    }

    #[test]
    fn test_all_sources_failed_returns_merged_error_when_both_fail_actively() {
        let err = refresh_antigravity_with_sources(
            || Err(anyhow::anyhow!("hub down")),
            || Err(anyhow::anyhow!("cli down")),
        )
        .unwrap_err();

        let message = err.to_string();
        assert!(message.contains("hub down"));
        assert!(message.contains("cli down"));
    }

    #[test]
    fn test_all_sources_failed_preserves_cli_session_expired() {
        let err = refresh_antigravity_with_sources(
            || Err(ProviderError::unavailable("hub not running").into()),
            || {
                Err(anyhow::Error::new(ProviderError::session_expired(Some(
                    FailureAdvice::LoginCli {
                        cli: "agy".to_string(),
                    },
                ))))
            },
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::SessionExpired {
                advice: Some(FailureAdvice::LoginCli { cli })
            }) if cli == "agy"
        ));
    }

    #[test]
    fn test_all_sources_failed_preserves_hub_auth_required_without_agy_cli() {
        let err = refresh_antigravity_with_sources(
            || Err(ProviderError::auth_required(None).into()),
            || Err(ProviderError::cli_not_found("agy").into()),
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::AuthRequired { .. })
        ));
    }

    #[test]
    fn test_all_sources_failed_prefers_cli_session_expired_over_hub_auth_required() {
        let err = refresh_antigravity_with_sources(
            || Err(ProviderError::auth_required(None).into()),
            || {
                Err(
                    ProviderError::session_expired(Some(FailureAdvice::LoginCli {
                        cli: "agy".to_string(),
                    }))
                    .into(),
                )
            },
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::SessionExpired {
                advice: Some(FailureAdvice::LoginCli { cli })
            }) if cli == "agy"
        ));
    }

    #[test]
    fn test_all_sources_failed_preserves_timeout_when_cli_times_out_and_hub_absent() {
        let err = refresh_antigravity_with_sources(
            || Err(ProviderError::unavailable("hub not running").into()),
            || Err(ProviderError::Timeout.into()),
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::Timeout)
        ));
    }

    #[test]
    fn test_all_sources_failed_preserves_timeout_when_hub_times_out_and_cli_missing() {
        // 真实断网场景：只装了 Antigravity.app（未装 agy CLI）时断网超时。
        let err = refresh_antigravity_with_sources(
            || Err(ProviderError::Timeout.into()),
            || Err(ProviderError::cli_not_found("agy").into()),
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::Timeout)
        ));
    }

    #[test]
    fn test_all_sources_failed_preserves_timeout_when_both_hub_and_cli_time_out() {
        // 真实断网场景：Antigravity.app 和 agy CLI 同时存在，网络断开两者均超时。
        let err = refresh_antigravity_with_sources(
            || Err(ProviderError::Timeout.into()),
            || Err(ProviderError::Timeout.into()),
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::Timeout)
        ));
    }

    #[test]
    fn test_all_sources_failed_preserves_single_active_provider_error() {
        let err = refresh_antigravity_with_sources(
            || Err(ProviderError::unavailable("hub not running").into()),
            || {
                Err(
                    ProviderError::fetch_failed_with_advice(FailureAdvice::CliExitFailed {
                        code: 2,
                    })
                    .into(),
                )
            },
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::FetchFailed {
                advice: Some(FailureAdvice::CliExitFailed { code: 2 }),
                ..
            })
        ));
    }
}
