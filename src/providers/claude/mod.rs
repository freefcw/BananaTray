//! Claude Provider
//!
//! 支持 CLI 和 OAuth API 两种获取方式，自动选择最优方式。

mod api_probe;
mod cli_probe;
mod credentials;
mod probe;

pub use probe::UsageProbe;

use api_probe::ClaudeApiProbe;
use async_trait::async_trait;
use cli_probe::ClaudeCliProbe;
use log::debug;

use std::borrow::Cow;

use super::{
    AiProvider, ProviderCapabilities, ProviderError, ProviderExecutionContext, ProviderResult,
};
use crate::models::{
    FailureAdvice, ProviderDescriptor, ProviderKind, ProviderMetadata, RefreshData,
};

/// Claude Provider
///
/// 刷新策略固定为 Auto：优先 API，失败回退 CLI（见 `refresh_auto`）。
pub struct ClaudeProvider {
    cli_probe: Box<dyn UsageProbe>,
    api_probe: Box<dyn UsageProbe>,
}

impl Default for ClaudeProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ClaudeProvider {
    pub fn new() -> Self {
        Self::with_probes(Box::new(ClaudeCliProbe), Box::new(ClaudeApiProbe))
    }

    fn with_probes(cli_probe: Box<dyn UsageProbe>, api_probe: Box<dyn UsageProbe>) -> Self {
        Self {
            cli_probe,
            api_probe,
        }
    }

    fn both_unavailable_error() -> ProviderError {
        ProviderError::unavailable_with_advice(FailureAdvice::BothUnavailable {
            name: "Claude".to_string(),
        })
    }

    fn refresh_from_probe(
        probe: &dyn UsageProbe,
        config_dir: Option<&std::path::Path>,
    ) -> ProviderResult<RefreshData> {
        let quotas = probe.probe(config_dir)?;
        Ok(RefreshData::quotas_only(quotas))
    }

    fn refresh_auto(&self, config_dir: Option<&std::path::Path>) -> ProviderResult<RefreshData> {
        if self.api_probe.is_available(config_dir) {
            debug!("Claude: Auto mode, trying API source first");
            match Self::refresh_from_probe(self.api_probe.as_ref(), config_dir) {
                Ok(data) => return Ok(data),
                Err(api_err) => {
                    debug!(
                        "Claude: API source failed: {}, trying CLI fallback",
                        api_err
                    );
                    if self.cli_probe.is_available(config_dir) {
                        return Self::refresh_from_probe(self.cli_probe.as_ref(), config_dir);
                    }
                    return Err(api_err);
                }
            }
        }

        if self.cli_probe.is_available(config_dir) {
            debug!("Claude: Auto mode, API unavailable, using CLI source");
            return Self::refresh_from_probe(self.cli_probe.as_ref(), config_dir);
        }

        Err(Self::both_unavailable_error())
    }
}

#[async_trait]
impl AiProvider for ClaudeProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Cow::Borrowed("claude"),
            metadata: ProviderMetadata {
                kind: ProviderKind::Claude,
                display_name: "Claude".into(),
                brand_name: "Anthropic".into(),
                icon_asset: "src/icons/provider-claude.svg".into(),
                dashboard_url: "https://console.anthropic.com/settings/billing".into(),
                account_hint: "Anthropic workspace".into(),
                source_label: "claude".into(),
            },
        }
    }

    async fn check_availability(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        let dir = ctx.config_dir();
        if self.cli_probe.is_available(dir) || self.api_probe.is_available(dir) {
            Ok(())
        } else {
            Err(Self::both_unavailable_error())
        }
    }

    async fn refresh(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        self.refresh_auto(ctx.config_dir())
    }
}

impl ProviderCapabilities for ClaudeProvider {
    fn extra_auth_methods(&self) -> &'static [crate::models::AuthMethod] {
        &[crate::models::AuthMethod::ConfigDir]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::QuotaInfo;

    struct StubProbe {
        available: bool,
        outcome: StubOutcome,
    }

    enum StubOutcome {
        Success { label: &'static str },
        Error(ProviderError),
    }

    impl UsageProbe for StubProbe {
        fn probe(&self, _config_dir: Option<&std::path::Path>) -> ProviderResult<Vec<QuotaInfo>> {
            match &self.outcome {
                StubOutcome::Success { label } => Ok(vec![QuotaInfo::new(*label, 10.0, 100.0)]),
                StubOutcome::Error(err) => Err(err.clone()),
            }
        }

        fn is_available(&self, _config_dir: Option<&std::path::Path>) -> bool {
            self.available
        }
    }

    fn provider(cli_probe: StubProbe, api_probe: StubProbe) -> ClaudeProvider {
        ClaudeProvider::with_probes(Box::new(cli_probe), Box::new(api_probe))
    }

    fn test_context<'a>(
        credentials: &'a crate::models::ProviderSettings,
    ) -> ProviderExecutionContext<'a> {
        ProviderExecutionContext {
            provider_credentials: credentials,
            auth: crate::models::ResolvedAuth::LocalDefault,
        }
    }

    #[test]
    fn test_auto_prefers_api_source() {
        let provider = provider(
            StubProbe {
                available: true,
                outcome: StubOutcome::Success { label: "cli" },
            },
            StubProbe {
                available: true,
                outcome: StubOutcome::Success { label: "api" },
            },
        );

        let data = provider.refresh_auto(None).unwrap();
        assert_eq!(data.quotas.len(), 1);
        assert_eq!(
            data.quotas[0].label_spec,
            crate::models::QuotaLabelSpec::Raw("api".to_string())
        );
    }

    #[test]
    fn test_auto_falls_back_to_cli_when_api_fails() {
        let provider = provider(
            StubProbe {
                available: true,
                outcome: StubOutcome::Success { label: "cli" },
            },
            StubProbe {
                available: true,
                outcome: StubOutcome::Error(ProviderError::fetch_failed("api down")),
            },
        );

        let data = provider.refresh_auto(None).unwrap();
        assert_eq!(
            data.quotas[0].label_spec,
            crate::models::QuotaLabelSpec::Raw("cli".to_string())
        );
    }

    #[test]
    fn test_auto_returns_api_error_when_cli_unavailable() {
        let provider = provider(
            StubProbe {
                available: false,
                outcome: StubOutcome::Success { label: "cli" },
            },
            StubProbe {
                available: true,
                outcome: StubOutcome::Error(ProviderError::session_expired(Some(
                    FailureAdvice::LoginCli {
                        cli: "expired".to_string(),
                    },
                ))),
            },
        );

        let err = provider.refresh_auto(None).unwrap_err();
        assert!(matches!(err, ProviderError::SessionExpired { .. }));
    }

    #[test]
    fn test_check_availability_accepts_any_source() {
        let provider = provider(
            StubProbe {
                available: true,
                outcome: StubOutcome::Success { label: "cli" },
            },
            StubProbe {
                available: false,
                outcome: StubOutcome::Success { label: "api" },
            },
        );

        let credentials = crate::models::ProviderSettings::default();
        let ctx = test_context(&credentials);
        assert!(smol::block_on(provider.check_availability(&ctx)).is_ok());
    }

    #[test]
    fn test_check_availability_rejects_when_no_source_available() {
        let provider = provider(
            StubProbe {
                available: false,
                outcome: StubOutcome::Success { label: "cli" },
            },
            StubProbe {
                available: false,
                outcome: StubOutcome::Success { label: "api" },
            },
        );

        let credentials = crate::models::ProviderSettings::default();
        let ctx = test_context(&credentials);
        let err = smol::block_on(provider.check_availability(&ctx)).unwrap_err();
        assert!(matches!(err, ProviderError::Unavailable { .. }));
    }
}
