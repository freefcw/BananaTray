mod auth;
mod client;
mod parser;

use super::{
    AiProvider, ProviderCapabilities, ProviderError, ProviderExecutionContext, ProviderResult,
};
use crate::models::{ProviderDescriptor, ProviderKind, ProviderMetadata, RefreshData};
use async_trait::async_trait;
use log::debug;
use std::borrow::Cow;

use auth::{db_path_candidates, db_path_display, extract_user_id_from_jwt, read_local_auth};
use client::{fetch_account_profile, fetch_usage_summary};
use parser::{parse_profile_email, parse_usage_response};

super::define_unit_provider!(CursorProvider);

#[async_trait]
impl AiProvider for CursorProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Cow::Borrowed("cursor:api"),
            metadata: ProviderMetadata {
                kind: ProviderKind::Cursor,
                display_name: "Cursor".into(),
                brand_name: "Cursor".into(),
                icon_asset: "src/icons/provider-cursor.svg".into(),
                dashboard_url: "https://cursor.com/dashboard/usage".into(),
                account_hint: "Cursor account".into(),
                source_label: "cursor api".into(),
            },
        }
    }

    async fn check_availability(&self, _ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        let candidates = db_path_candidates();
        if candidates.iter().any(|p| p.exists()) {
            Ok(())
        } else {
            Err(ProviderError::config_missing(db_path_display()))
        }
    }

    async fn refresh(&self, _ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        let auth = read_local_auth().map_err(ProviderError::from)?;
        let user_id = extract_user_id_from_jwt(&auth.access_token).map_err(ProviderError::from)?;

        let cookie = format!(
            "WorkosCursorSessionToken={}::{}",
            user_id, auth.access_token
        );
        let body = fetch_usage_summary(&cookie).map_err(|err| ProviderError::classify(&err))?;
        let snapshot = parse_usage_response(&body).map_err(ProviderError::from)?;

        let account_email = resolve_account_email(
            &user_id,
            auth.cached_email,
            auth.cached_auth_id.as_deref(),
            || fetch_account_profile(&auth.access_token),
        );

        Ok(RefreshData::with_account(
            snapshot.quotas,
            account_email,
            snapshot.tier,
        ))
    }
}

impl ProviderCapabilities for CursorProvider {}

/// 账号邮箱解析：
/// 1. 本地 `state.vscdb` 同时有 `cachedEmail` 且 `cached_auth_id == sub` 时直接采纳（0 额外网络请求，
///    避免每次刷新请求私有 RPC，也防止远端与本地之间切换触发身份守卫误报）；
/// 2. 否则（本地缺邮箱、缺少 `cached_auth_id`，或 `cached_auth_id` 与当前 `sub` 不一致）按需调用
///    `DashboardService/GetMe`（校验 `authId == sub`）；
/// 3. 若远端失败且本地无明确 `authId` 冲突，最后回退未校验的 `cachedEmail`。
fn resolve_account_email<F>(
    expected_sub: &str,
    cached_email: Option<String>,
    cached_auth_id: Option<&str>,
    fetch_profile: F,
) -> Option<String>
where
    F: FnOnce() -> anyhow::Result<String>,
{
    let cached_email = cached_email
        .map(|email| email.trim().to_string())
        .filter(|email| !email.is_empty());

    if let (Some(email), Some(auth_id)) = (&cached_email, cached_auth_id) {
        if auth_id == expected_sub {
            return Some(email.clone());
        }
        debug!(
            target: "providers",
            "cursor: cached profile authId differs from active token subject, querying GetMe"
        );
    }

    match fetch_profile() {
        Ok(body) => {
            if let Some(email) = parse_profile_email(&body, expected_sub) {
                return Some(email);
            }
            debug!(
                target: "providers",
                "cursor: GetMe response missing verified email"
            );
        }
        Err(_) => {
            debug!(target: "providers", "cursor: GetMe request failed");
        }
    }

    // 仅在本地未观测到明确 authId 冲突时才兜底未校验的 cachedEmail。
    if cached_auth_id.is_some() {
        return None;
    }
    cached_email
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_local_cache_skips_remote_get_me_call() {
        let mut called = false;
        let email = resolve_account_email(
            "grok|user_1",
            Some(" cached@example.com ".to_string()),
            Some("grok|user_1"),
            || {
                called = true;
                Ok(r#"{"authId":"grok|user_1","email":"remote@example.com"}"#.to_string())
            },
        );
        assert!(!called, "verified local cache must not trigger GetMe RPC");
        assert_eq!(email.as_deref(), Some("cached@example.com"));
    }

    #[test]
    fn mismatched_local_auth_id_queries_get_me_instead_of_using_stale_cache() {
        let email = resolve_account_email(
            "grok|user_2",
            Some("stale@example.com".to_string()),
            Some("grok|user_1"),
            || Ok(r#"{"authId":"grok|user_2","email":"fresh@example.com"}"#.to_string()),
        );
        assert_eq!(email.as_deref(), Some("fresh@example.com"));
    }

    #[test]
    fn missing_local_email_queries_get_me() {
        let email = resolve_account_email("grok|user_1", None, Some("grok|user_1"), || {
            Ok(r#"{"authId":"grok|user_1","email":"remote@example.com"}"#.to_string())
        });
        assert_eq!(email.as_deref(), Some("remote@example.com"));
    }

    #[test]
    fn unverified_local_cache_queries_get_me_and_falls_back_on_error() {
        let from_remote = resolve_account_email(
            "auth0|user_1",
            Some("cached@example.com".to_string()),
            None,
            || Ok(r#"{"authId":"auth0|user_1","email":"fresh@example.com"}"#.to_string()),
        );
        assert_eq!(from_remote.as_deref(), Some("fresh@example.com"));

        let from_fallback = resolve_account_email(
            "auth0|user_1",
            Some("cached@example.com".to_string()),
            None,
            || Err(anyhow::anyhow!("timeout")),
        );
        assert_eq!(from_fallback.as_deref(), Some("cached@example.com"));
    }

    #[test]
    fn drops_stale_local_cache_when_auth_id_mismatches_and_get_me_fails() {
        let email = resolve_account_email(
            "grok|user_2",
            Some("other@example.com".to_string()),
            Some("grok|user_1"),
            || Err(anyhow::anyhow!("timeout")),
        );
        assert_eq!(email, None);
    }

    #[test]
    fn ignores_mismatched_remote_auth_id_and_only_falls_back_when_local_not_conflicting() {
        let conflicting = resolve_account_email(
            "grok|user_2",
            Some("other@example.com".to_string()),
            Some("grok|user_1"),
            || Ok(r#"{"authId":"grok|other","email":"wrong@example.com"}"#.to_string()),
        );
        assert_eq!(conflicting, None);

        let unverified_local = resolve_account_email(
            "auth0|user_1",
            Some("cached@example.com".to_string()),
            None,
            || Ok(r#"{"authId":"auth0|other","email":"wrong@example.com"}"#.to_string()),
        );
        assert_eq!(unverified_local.as_deref(), Some("cached@example.com"));
    }
}
