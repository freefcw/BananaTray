mod client;
mod parser;
mod token;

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

use client::{fetch_github_user, fetch_user_info};
use parser::{parse_github_user, parse_user_info_response};
#[allow(unused_imports)]
pub use token::{resolve_token, CopilotTokenSource, CopilotTokenStatus};

pub struct CopilotProvider;

impl Default for CopilotProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CopilotProvider {
    /// 命名 ApiKey 账号只用托管 token，禁止回落到本机默认账号的隐式来源。
    fn token_status(&self, ctx: &ProviderExecutionContext<'_>) -> CopilotTokenStatus {
        match ctx.managed_token() {
            Some(t) => CopilotTokenStatus {
                token: Some(t.to_string()),
                source: CopilotTokenSource::ConfigFile,
            },
            None if ctx.is_missing_token() => CopilotTokenStatus {
                token: None,
                source: CopilotTokenSource::None,
            },
            None => resolve_token(ctx.provider_credentials.get_credential("github_token")),
        }
    }

    pub fn new() -> Self {
        Self
    }
}

pub(crate) fn copilot_settings_capability() -> SettingsCapability {
    SettingsCapability::TokenInput(TokenInputCapability {
        credential_key: "github_token",
        placeholder_i18n_key: "copilot.token_placeholder",
        help_tip_i18n_key: "copilot.token_sources_tip",
        title_i18n_key: "copilot.github_login",
        description_i18n_key: "copilot.requires_auth",
        create_url: "https://github.com/settings/personal-access-tokens",
    })
}

pub(crate) fn copilot_token_input_state(
    settings: &AppSettings,
    credential_key: &'static str,
) -> TokenInputState {
    let mem_token = settings.provider.credentials.get_credential(credential_key);
    let status = resolve_token(mem_token);

    let source_i18n_key = if status.token.is_some() {
        match status.source {
            CopilotTokenSource::ConfigFile => Some("copilot.source.config_file"),
            CopilotTokenSource::CopilotOAuth => Some("copilot.source.copilot_oauth"),
            CopilotTokenSource::CopilotCli => Some("copilot.source.copilot_cli"),
            CopilotTokenSource::EnvVar => Some("copilot.source.env_var"),
            CopilotTokenSource::None => None,
        }
    } else {
        None
    };

    TokenInputState {
        has_token: status.token.is_some(),
        masked: status.masked(),
        source_i18n_key,
        edit_mode: match status.source {
            CopilotTokenSource::ConfigFile if status.token.is_some() => TokenEditMode::EditStored,
            CopilotTokenSource::CopilotOAuth
            | CopilotTokenSource::CopilotCli
            | CopilotTokenSource::EnvVar
                if status.token.is_some() =>
            {
                TokenEditMode::SetNew
            }
            _ => TokenEditMode::SetNew,
        },
    }
}

#[async_trait]
impl AiProvider for CopilotProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Cow::Borrowed("copilot:api"),
            metadata: ProviderMetadata {
                kind: ProviderKind::Copilot,
                display_name: "Copilot".into(),
                brand_name: "GitHub".into(),
                icon_asset: "src/icons/provider-copilot.svg".into(),
                dashboard_url: "https://github.com/settings/copilot/features".into(),
                account_hint: "GitHub account".into(),
                source_label: "github api".into(),
            },
        }
    }

    async fn check_availability(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        let token_status = self.token_status(ctx);
        let available = token_status.token.is_some();
        debug!(
            target: "providers",
            "Copilot availability: {} (token source: {})",
            available,
            token_status.source.log_label()
        );
        if available {
            Ok(())
        } else {
            Err(ProviderError::config_missing("github_token / GITHUB_TOKEN"))
        }
    }

    async fn refresh(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        let start = std::time::Instant::now();
        let token_status = self.token_status(ctx);

        let token = token_status
            .token
            .ok_or_else(|| ProviderError::config_missing("github_token / GITHUB_TOKEN"))?;

        debug!(target: "providers", "copilot: fetching quota from api.github.com/copilot_internal/user");
        let body = match fetch_user_info(&token) {
            Ok(body) => body,
            Err(e) => {
                // 将 HTTP 状态码映射为用户可操作的提示
                if let Some(http_err) = e.downcast_ref::<HttpError>() {
                    match http_err {
                        HttpError::HttpStatus { code: 401 } => {
                            return Err(ProviderError::session_expired(Some(
                                crate::models::FailureAdvice::LoginApp {
                                    app: "GitHub".to_string(),
                                },
                            )));
                        }
                        HttpError::HttpStatus { code: 403 } => {
                            return Err(ProviderError::auth_required(Some(
                                crate::models::FailureAdvice::CopilotTokenNoPermission,
                            )));
                        }
                        HttpError::HttpStatus { code: 404 } => {
                            return Err(ProviderError::fetch_failed_with_advice(
                                crate::models::FailureAdvice::CopilotNotEnabled,
                            ));
                        }
                        _ => {}
                    }
                }
                return Err(e.into());
            }
        };
        debug!(target: "providers", "copilot: api response received in {:.2}s", start.elapsed().as_secs_f64());

        // /user API 获取账户标识（best-effort，失败不影响配额数据）
        let account_name = fetch_github_user(&token)
            .ok()
            .and_then(|user_body| parse_github_user(&user_body));

        parse_user_info_response(&body, account_name)
    }
}

impl ProviderCapabilities for CopilotProvider {
    fn extra_auth_methods(&self) -> &'static [crate::models::AuthMethod] {
        &[crate::models::AuthMethod::Key]
    }

    fn settings_capability(&self) -> SettingsCapability {
        copilot_settings_capability()
    }

    fn resolve_token_input_state(&self, settings: &AppSettings) -> Option<TokenInputState> {
        let SettingsCapability::TokenInput(config) = self.settings_capability() else {
            return None;
        };
        Some(copilot_token_input_state(settings, config.credential_key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::test_support::env_lock;

    #[test]
    fn copilot_token_input_state_from_config_file_is_editable() {
        let _guard = env_lock().lock().unwrap();
        unsafe { std::env::remove_var("GITHUB_TOKEN") };
        crate::providers::copilot::token::set_test_cache(None, None);

        let mut settings = AppSettings::default();
        settings
            .provider
            .credentials
            .set_credential("github_token", "ghp_local_123456".to_string());

        let state = copilot_token_input_state(&settings, "github_token");

        assert!(state.has_token);
        assert_eq!(state.edit_mode, TokenEditMode::EditStored);
        assert_eq!(state.source_i18n_key, Some("copilot.source.config_file"));
        assert!(state.masked.is_some());
    }

    #[test]
    fn copilot_token_input_state_from_config_file_handles_multibyte_token() {
        let _guard = env_lock().lock().unwrap();
        unsafe { std::env::remove_var("GITHUB_TOKEN") };
        crate::providers::copilot::token::set_test_cache(None, None);

        let mut settings = AppSettings::default();
        settings
            .provider
            .credentials
            .set_credential("github_token", "测试令牌abcdWXYZ".to_string());

        let state = copilot_token_input_state(&settings, "github_token");

        assert!(state.has_token);
        assert_eq!(state.edit_mode, TokenEditMode::EditStored);
        assert_eq!(state.source_i18n_key, Some("copilot.source.config_file"));
        assert_eq!(state.masked.as_deref(), Some("测试令牌••••WXYZ"));
    }

    #[test]
    fn copilot_token_input_state_from_env_is_set_new() {
        let _guard = env_lock().lock().unwrap();
        unsafe { std::env::set_var("GITHUB_TOKEN", "ghp_env_123456") };
        crate::providers::copilot::token::set_test_cache(None, None);

        let state = copilot_token_input_state(&AppSettings::default(), "github_token");

        assert!(state.has_token);
        assert_eq!(state.edit_mode, TokenEditMode::SetNew);
        assert_eq!(state.source_i18n_key, Some("copilot.source.env_var"));

        unsafe { std::env::remove_var("GITHUB_TOKEN") };
    }

    #[test]
    fn copilot_token_input_state_without_any_source_is_empty() {
        let _guard = env_lock().lock().unwrap();
        unsafe { std::env::remove_var("GITHUB_TOKEN") };
        crate::providers::copilot::token::set_test_cache(None, None);

        let state = copilot_token_input_state(&AppSettings::default(), "github_token");

        assert!(!state.has_token);
        assert_eq!(state.edit_mode, TokenEditMode::SetNew);
        assert_eq!(state.source_i18n_key, None);
        assert_eq!(state.masked, None);
    }

    #[test]
    fn check_availability_uses_context_credentials() {
        let _guard = env_lock().lock().unwrap();
        unsafe { std::env::remove_var("GITHUB_TOKEN") };
        crate::providers::copilot::token::set_test_cache(None, None);

        let provider = CopilotProvider::new();
        let mut credentials = crate::models::ProviderSettings::default();
        credentials.set_credential("github_token", "ghp_runtime_123456".to_string());
        let ctx = ProviderExecutionContext {
            provider_credentials: &credentials,
            auth: crate::models::ResolvedAuth::LocalDefault,
        };
        assert!(smol::block_on(provider.check_availability(&ctx)).is_ok());
    }

    #[test]
    fn refresh_without_token_classifies_as_config_missing() {
        let _guard = env_lock().lock().unwrap();
        unsafe { std::env::remove_var("GITHUB_TOKEN") };
        crate::providers::copilot::token::set_test_cache(None, None);

        let provider = CopilotProvider::new();
        let credentials = crate::models::ProviderSettings::default();
        let ctx = ProviderExecutionContext {
            provider_credentials: &credentials,
            auth: crate::models::ResolvedAuth::LocalDefault,
        };
        let err = smol::block_on(provider.refresh(&ctx)).unwrap_err();
        // 缺 token 必须走到“配置缺失”，而不是降级成 FetchFailed / 其他未知错误。
        assert!(
            matches!(err, ProviderError::ConfigMissing { .. }),
            "期望 ConfigMissing，实际: {err:?}"
        );
    }
}
