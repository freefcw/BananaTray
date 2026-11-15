mod auth;
mod client;
mod parser;

use super::{
    AiProvider, ProviderCapabilities, ProviderError, ProviderExecutionContext, ProviderResult,
};
use crate::models::{ProviderDescriptor, ProviderKind, ProviderMetadata, RefreshData};
use async_trait::async_trait;
use std::borrow::Cow;

use auth::{get_token, kimi_cli_exists};
use client::fetch_usage;
use parser::parse_usage_response;

super::define_unit_provider!(KimiProvider);

#[async_trait]
impl AiProvider for KimiProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Cow::Borrowed("kimi:api"),
            metadata: ProviderMetadata {
                kind: ProviderKind::Kimi,
                display_name: "Kimi".into(),
                brand_name: "Moonshot".into(),
                icon_asset: "src/icons/provider-kimi.svg".into(),
                dashboard_url: "https://www.kimi.com/code/console".into(),
                account_hint: "Moonshot account".into(),
                source_label: "kimi api".into(),
            },
        }
    }

    async fn check_availability(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        ctx.require_token("KIMI_AUTH_TOKEN")?;
        if ctx.managed_token_or(get_token).is_some() {
            Ok(())
        } else if kimi_cli_exists() {
            Err(ProviderError::config_missing("KIMI_AUTH_TOKEN"))
        } else {
            Err(ProviderError::cli_not_found("kimi"))
        }
    }

    async fn refresh(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        ctx.require_token("KIMI_AUTH_TOKEN")?;
        let token = ctx
            .managed_token_or(get_token)
            .ok_or_else(|| ProviderError::config_missing("KIMI_AUTH_TOKEN"))?;
        let body = fetch_usage(&token)?;
        Ok(RefreshData::quotas_only(parse_usage_response(&body)?))
    }
}

impl ProviderCapabilities for KimiProvider {
    fn extra_auth_methods(&self) -> &'static [crate::models::AuthMethod] {
        &[crate::models::AuthMethod::Key]
    }
}
