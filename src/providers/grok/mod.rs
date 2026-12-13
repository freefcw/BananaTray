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
        if let Some(oauth_path) = ctx.oauth_file() {
            return crate::providers::common::managed_oauth::check_managed_oauth_file(oauth_path);
        }
        let path = auth_path(None);
        if path.exists() {
            Ok(())
        } else {
            Err(ProviderError::config_missing(&path.display().to_string()))
        }
    }

    async fn refresh(&self, ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        if let Some(oauth_path) = ctx.oauth_file() {
            return refresh_managed_oauth(oauth_path);
        }
        let mut credentials = load_credentials(None)?;
        ensure_access_token(&mut credentials);
        let body = fetch_billing_authed(&mut credentials)?;
        Ok(RefreshData::with_account(
            parse_usage_response(&body)?,
            credentials.email,
            None,
        ))
    }
}

/// 托管 OAuth 账号刷新：直接读写 CPA 兼容单账号 JSON，不触碰本机 `~/.grok/auth.json`。
fn refresh_managed_oauth(oauth_path: &std::path::Path) -> ProviderResult<RefreshData> {
    let (record, body) = crate::providers::common::managed_oauth::run_managed_oauth(
        ProviderKind::Grok,
        oauth_path,
        |record| fetch_billing(&record.access_token).map_err(|err| ProviderError::classify(&err)),
    )?;
    Ok(RefreshData::with_account(
        parse_usage_response(&body)?,
        record.email,
        None,
    ))
}

impl ProviderCapabilities for GrokProvider {
    fn extra_auth_methods(&self) -> &'static [crate::models::AuthMethod] {
        &[crate::models::AuthMethod::OAuth]
    }
}

/// 先用当前 token 拉 billing；401/403 时刷新一次再重试。
fn fetch_billing_authed(credentials: &mut GrokCredentials) -> ProviderResult<String> {
    match fetch_billing(&credentials.access_token) {
        Ok(body) => Ok(body),
        Err(err) if is_auth_error(&err) => {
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
