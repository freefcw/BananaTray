mod auth;
mod client;
mod parser;

use auth::{resolve_token, GatewayPin, TokenSource, ZCodeCredential};
use client::{
    fetch_customer_info, fetch_quota, CHINA_CUSTOMER_INFO_URL, CHINA_QUOTA_URL,
    GLOBAL_CUSTOMER_INFO_URL, GLOBAL_QUOTA_URL,
};
use parser::{parse_customer_info_account, parse_quota_response, QuotaSnapshot};

use super::{
    AiProvider, ProviderCapabilities, ProviderError, ProviderExecutionContext, ProviderResult,
};
use crate::models::{
    AppSettings, ProviderDescriptor, ProviderKind, ProviderMetadata, RefreshData,
    SettingsCapability, TokenEditMode, TokenInputCapability, TokenInputState,
};
use crate::providers::common::http_client::HttpError;
use async_trait::async_trait;
use log::debug;
use std::borrow::Cow;

super::define_unit_provider!(ZCodeProvider);

impl ZCodeProvider {
    /// 命名 ApiKey 账号只用托管 key（走 ConfigFile 优先级，跳过本地隐式来源）。
    fn credential(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<ZCodeCredential> {
        ctx.require_token("zcode_api_key")?;
        let configured = ctx
            .managed_token()
            .or_else(|| ctx.provider_credentials.get_credential("zcode_api_key"));
        resolve_token(configured)
    }
}

fn zcode_settings_capability() -> SettingsCapability {
    SettingsCapability::TokenInput(TokenInputCapability {
        credential_key: "zcode_api_key",
        placeholder_i18n_key: "zcode.token_placeholder",
        help_tip_i18n_key: "zcode.token_sources_tip",
        title_i18n_key: "zcode.api_key",
        description_i18n_key: "zcode.requires_auth",
        create_url: "https://z.ai/manage-apikey/apikey-list",
    })
}

#[async_trait]
impl AiProvider for ZCodeProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Cow::Borrowed("zcode:api"),
            metadata: ProviderMetadata {
                kind: ProviderKind::ZCode,
                display_name: "ZCode".into(),
                brand_name: "Z.ai".into(),
                icon_asset: "src/icons/provider-zcode.svg".into(),
                dashboard_url: "https://z.ai/subscription".into(),
                account_hint: "GLM Coding Plan".into(),
                source_label: "zcode api".into(),
            },
        }
    }

    async fn check_availability(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        let credential = self.credential(ctx)?;
        debug!(
            target: "providers",
            "ZCode availability: ok (token source: {}, gateway: {})",
            credential.source.log_label(),
            gateway_log_label(credential.gateway)
        );
        Ok(())
    }

    async fn refresh(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        let credential = self.credential(ctx)?;
        debug!(
            target: "providers",
            "zcode: fetching coding-plan quota (token source: {}, gateway: {})",
            credential.source.log_label(),
            gateway_log_label(credential.gateway)
        );
        let (resolved_gateway, snapshot) = load_snapshot(credential.gateway, |url| {
            fetch_quota(url, &credential.token)
        })?;
        let account_email = resolve_account_identity(resolved_gateway, |url| {
            fetch_customer_info(url, &credential.token)
        });
        Ok(RefreshData::with_account(
            snapshot.quotas,
            account_email,
            snapshot.tier,
        ))
    }
}

impl ProviderCapabilities for ZCodeProvider {
    fn extra_auth_methods(&self) -> &'static [crate::models::AuthMethod] {
        &[crate::models::AuthMethod::Key]
    }

    fn settings_capability(&self) -> SettingsCapability {
        zcode_settings_capability()
    }

    fn resolve_token_input_state(&self, settings: &AppSettings) -> Option<TokenInputState> {
        let SettingsCapability::TokenInput(config) = self.settings_capability() else {
            return None;
        };
        let status = resolve_token(
            settings
                .provider
                .credentials
                .get_credential(config.credential_key),
        )
        .ok();
        let source_i18n_key = status.as_ref().map(|status| match status.source {
            TokenSource::ConfigFile => "zcode.source.config_file",
            TokenSource::EnvVar => "zcode.source.env_var",
            TokenSource::LocalApiKey => "zcode.source.local_api_key",
        });
        let has_token = status.is_some();
        Some(TokenInputState {
            has_token,
            masked: status.as_ref().map(ZCodeCredential::masked),
            source_i18n_key,
            edit_mode: if matches!(
                status.as_ref().map(|status| status.source),
                Some(TokenSource::ConfigFile)
            ) && has_token
            {
                TokenEditMode::EditStored
            } else {
                TokenEditMode::SetNew
            },
        })
    }
}

fn gateway_log_label(gateway: GatewayPin) -> &'static str {
    match gateway {
        GatewayPin::Global => "global",
        GatewayPin::China => "china",
        GatewayPin::Auto => "auto",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedGateway {
    Global,
    China,
}

impl ResolvedGateway {
    const fn quota_url(self) -> &'static str {
        match self {
            Self::Global => GLOBAL_QUOTA_URL,
            Self::China => CHINA_QUOTA_URL,
        }
    }

    const fn customer_info_url(self) -> &'static str {
        match self {
            Self::Global => GLOBAL_CUSTOMER_INFO_URL,
            Self::China => CHINA_CUSTOMER_INFO_URL,
        }
    }
}

fn gateway_candidates(gateway: GatewayPin) -> &'static [ResolvedGateway] {
    match gateway {
        GatewayPin::Global => &[ResolvedGateway::Global],
        GatewayPin::China => &[ResolvedGateway::China],
        GatewayPin::Auto => &[ResolvedGateway::Global, ResolvedGateway::China],
    }
}

/// 未指定网关时先问国际站。认证失败或网络失败再试国内站。
/// 第二次仍连不上时保留第一次的错误，避免把「国际站超时」说成国内站的失败。
fn load_snapshot<F>(
    gateway: GatewayPin,
    mut fetch: F,
) -> ProviderResult<(ResolvedGateway, QuotaSnapshot)>
where
    F: FnMut(&str) -> anyhow::Result<String>,
{
    let candidates = gateway_candidates(gateway);
    let mut first_transport = None;
    for (index, candidate) in candidates.iter().copied().enumerate() {
        let url = candidate.quota_url();
        let last = index + 1 == candidates.len();
        match fetch(url) {
            Ok(body) => match parse_quota_response(&body) {
                Ok(snapshot) => return Ok((candidate, snapshot)),
                Err(err) if is_auth_error(&err) && !last => {
                    debug!(
                        target: "providers",
                        "zcode: quota rejected on {url}, trying the other gateway"
                    );
                }
                Err(err) => return Err(err),
            },
            Err(err) if is_auth_http(&err) && !last => {
                debug!(
                    target: "providers",
                    "zcode: quota unauthorized on {url}, trying the other gateway"
                );
            }
            Err(err) if is_transport(&err) && !last => {
                debug!(
                    target: "providers",
                    "zcode: quota request failed on {url}, trying the other gateway"
                );
                first_transport.get_or_insert(ProviderError::classify(&err));
            }
            Err(err) if is_transport(&err) => {
                return Err(first_transport.unwrap_or_else(|| ProviderError::classify(&err)));
            }
            Err(err) => return Err(ProviderError::classify(&err)),
        }
    }
    Err(first_transport.unwrap_or_else(|| {
        ProviderError::auth_required(Some(crate::models::FailureAdvice::ApiHttpError {
            status: "401".to_string(),
        }))
    }))
}

/// 使用配额请求命中的同一网关做 best-effort 账号信息查询，失败不影响配额展示。
fn resolve_account_identity<F>(gateway: ResolvedGateway, fetch_info: F) -> Option<String>
where
    F: FnOnce(&str) -> anyhow::Result<String>,
{
    match fetch_info(gateway.customer_info_url()) {
        Ok(body) => {
            let account = parse_customer_info_account(&body);
            if account.is_none() {
                debug!(
                    target: "providers",
                    "zcode: customer info response carried no usable account identity"
                );
            }
            account
        }
        Err(_) => {
            debug!(
                target: "providers",
                "zcode: customer info request failed, continuing without account identity"
            );
            None
        }
    }
}

fn is_auth_error(err: &ProviderError) -> bool {
    matches!(err, ProviderError::AuthRequired { .. })
}

fn is_auth_http(err: &anyhow::Error) -> bool {
    err.downcast_ref::<HttpError>()
        .is_some_and(HttpError::is_auth_error)
}

fn is_transport(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref::<HttpError>(),
        Some(HttpError::Timeout | HttpError::Transport(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::QuotaLabelSpec;

    const CREDIT_BODY: &str = r#"{
        "code": 200,
        "data": {
            "level": "pro",
            "limits": [
                {"type": "CREDIT_LIMIT", "unit": 3, "number": 5, "percentage": 10, "nextResetTime": 1786073946574},
                {"type": "CREDIT_LIMIT", "unit": 6, "number": 1, "percentage": 20, "nextResetTime": 1786660486998}
            ]
        }
    }"#;

    #[test]
    fn auto_gateway_retries_china_after_global_auth_failure() {
        let mut calls = Vec::new();
        let (gateway, snapshot) = load_snapshot(GatewayPin::Auto, |url| {
            calls.push(url.to_string());
            if url == GLOBAL_QUOTA_URL {
                Err(HttpError::HttpStatus { code: 401 }.into())
            } else {
                Ok(CREDIT_BODY.to_string())
            }
        })
        .unwrap();
        assert_eq!(gateway, ResolvedGateway::China);
        assert_eq!(
            calls,
            vec![GLOBAL_QUOTA_URL.to_string(), CHINA_QUOTA_URL.to_string()]
        );
        assert_eq!(snapshot.tier.as_deref(), Some("Pro"));
        assert_eq!(snapshot.quotas[0].label_spec, QuotaLabelSpec::Session);
        assert_eq!(snapshot.quotas[1].label_spec, QuotaLabelSpec::Weekly);
    }

    #[test]
    fn auto_gateway_retries_when_the_body_says_unauthorized() {
        let mut calls = 0;
        let (gateway, snapshot) = load_snapshot(GatewayPin::Auto, |_| {
            calls += 1;
            if calls == 1 {
                Ok(r#"{"code":401,"success":false}"#.to_string())
            } else {
                Ok(CREDIT_BODY.to_string())
            }
        })
        .unwrap();
        assert_eq!(gateway, ResolvedGateway::China);
        assert_eq!(calls, 2);
        assert_eq!(snapshot.quotas.len(), 2);
    }

    #[test]
    fn auto_gateway_retries_china_after_global_timeout() {
        let (gateway, snapshot) = load_snapshot(GatewayPin::Auto, |url| {
            if url == GLOBAL_QUOTA_URL {
                Err(HttpError::Timeout.into())
            } else {
                Ok(CREDIT_BODY.to_string())
            }
        })
        .unwrap();
        assert_eq!(gateway, ResolvedGateway::China);
        assert_eq!(snapshot.quotas.len(), 2);
        assert_eq!(snapshot.quotas[0].label_spec, QuotaLabelSpec::Session);
    }

    #[test]
    fn resolve_account_identity_uses_matched_gateway_url() {
        let mut called = None;
        let account = resolve_account_identity(ResolvedGateway::China, |url| {
            called = Some(url.to_string());
            Ok(r#"{"code":200,"success":true,"data":{"customerName":"alice_cn"}}"#.to_string())
        });
        assert_eq!(called.as_deref(), Some(CHINA_CUSTOMER_INFO_URL));
        assert_eq!(account.as_deref(), Some("alice_cn"));

        let mut global_called = None;
        let global_account = resolve_account_identity(ResolvedGateway::Global, |url| {
            global_called = Some(url.to_string());
            Ok(r#"{"code":200,"success":true,"data":{"email":"alice@example.com"}}"#.to_string())
        });
        assert_eq!(global_called.as_deref(), Some(GLOBAL_CUSTOMER_INFO_URL));
        assert_eq!(global_account.as_deref(), Some("alice@example.com"));
    }

    #[test]
    fn resolve_account_identity_swallows_errors_as_none() {
        let account =
            resolve_account_identity(ResolvedGateway::Global, |_| Err(HttpError::Timeout.into()));
        assert_eq!(account, None);
    }

    #[test]
    fn pinned_gateway_does_not_retry() {
        let mut calls = 0;
        let err = load_snapshot(GatewayPin::Global, |url| {
            calls += 1;
            assert_eq!(url, GLOBAL_QUOTA_URL);
            Err(HttpError::HttpStatus { code: 401 }.into())
        })
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(matches!(err, ProviderError::AuthRequired { .. }));
    }

    #[test]
    fn http_failure_does_not_fall_through_to_the_other_gateway() {
        let mut calls = 0;
        let err = load_snapshot(GatewayPin::Auto, |_| {
            calls += 1;
            Err(HttpError::HttpStatus { code: 500 }.into())
        })
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(matches!(err, ProviderError::FetchFailed { .. }));
    }

    #[test]
    fn transport_failure_on_both_gateways_keeps_the_first_error() {
        let err = load_snapshot(GatewayPin::Auto, |url| {
            if url == GLOBAL_QUOTA_URL {
                Err(HttpError::Timeout.into())
            } else {
                Err(HttpError::Transport("china down".to_string()).into())
            }
        })
        .unwrap_err();
        assert!(matches!(err, ProviderError::Timeout));
    }
}
