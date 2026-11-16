mod auth;
mod client;
mod parser;

use super::{
    AiProvider, ProviderCapabilities, ProviderError, ProviderExecutionContext, ProviderResult,
};
use crate::models::{ProviderDescriptor, ProviderKind, ProviderMetadata, RefreshData};
use crate::providers::common::http_client::HttpError;
use async_trait::async_trait;
use std::borrow::Cow;

use auth::{
    auth_path, ensure_access_token, load_credentials, refresh_and_reload, session_expired,
    GrokCredentials,
};
use client::fetch_billing;
use parser::parse_usage_response;

super::define_unit_provider!(GrokProvider);

#[async_trait]
impl AiProvider for GrokProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Cow::Borrowed("grok:api"),
            metadata: ProviderMetadata {
                kind: ProviderKind::Grok,
                display_name: "Grok".into(),
                brand_name: "xAI".into(),
                icon_asset: "src/icons/provider-grok.svg".into(),
                dashboard_url: "https://grok.com?_s=usage".into(),
                account_hint: "Grok account".into(),
                source_label: "grok api".into(),
            },
        }
    }

    async fn check_availability(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        let path = auth_path(ctx.config_dir());
        if path.exists() {
            Ok(())
        } else {
            Err(ProviderError::config_missing(&path.display().to_string()))
        }
    }

    async fn refresh(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        let home = ctx.config_dir();
        let mut credentials = load_credentials(home)?;
        // ConfigDir 账号目录只读：不主动刷新、不写回，续期由目录内 CLI 负责。
        if home.is_none() {
            ensure_access_token(&mut credentials);
        }
        let body = fetch_billing_authed(&mut credentials, home.is_none())?;
        Ok(RefreshData::with_account(
            parse_usage_response(&body)?,
            credentials.email,
            None,
        ))
    }
}

impl ProviderCapabilities for GrokProvider {
    fn extra_auth_methods(&self) -> &'static [crate::models::AuthMethod] {
        &[crate::models::AuthMethod::ConfigDir]
    }
}

/// 先用当前 token 拉 billing；默认登录态 401/403 时刷新一次再重试，
/// ConfigDir 账号直接报告会话过期（续期归该目录的 grok CLI）。
fn fetch_billing_authed(
    credentials: &mut GrokCredentials,
    allow_refresh: bool,
) -> ProviderResult<String> {
    match fetch_billing(&credentials.access_token) {
        Ok(body) => Ok(body),
        Err(err) if is_auth_error(&err) => {
            if !allow_refresh {
                return Err(session_expired());
            }
            refresh_and_reload(credentials).map_err(|_| session_expired())?;
            fetch_billing(&credentials.access_token).map_err(map_billing_error)
        }
        Err(err) => Err(err.into()),
    }
}

fn map_billing_error(err: anyhow::Error) -> ProviderError {
    if is_auth_error(&err) {
        session_expired()
    } else {
        err.into()
    }
}

fn is_auth_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<HttpError>()
        .is_some_and(HttpError::is_auth_error)
}
