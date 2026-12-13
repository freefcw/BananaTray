//! 托管 OAuth 账号统一刷新辅助。
//!
//! 供 Codex / Claude / Gemini / Grok 四个支持 `AuthMethod::OAuth` 的 provider 共用，
//! 保证错误语义（文件缺失 / 网络超时 / 会话过期无 CLI 建议）与 401/403 单次强制刷新重试口径一致。

use crate::models::ProviderKind;
use crate::oauth::{load_valid_record, CpaOAuthRecord, OAuthRefreshError};
use crate::providers::{ProviderError, ProviderResult};
use std::path::Path;

/// 校验托管 OAuth 文件是否存在；缺失时返回 `ConfigMissing`，绝不回落本机默认目录。
pub(crate) fn check_managed_oauth_file(oauth_path: &Path) -> ProviderResult<()> {
    if oauth_path.exists() {
        Ok(())
    } else {
        Err(ProviderError::config_missing(
            &oauth_path.display().to_string(),
        ))
    }
}

/// 托管 OAuth 账号统一拉取流：
/// 1. 加载凭证（接近过期时自动预刷新）；
/// 2. 调用 `fetch` 拉取配额；
/// 3. 命中认证错误（401/403）时强制刷新一次并重试；
/// 4. 重试仍为认证错误时统一返回无外部 CLI 建议的 `SessionExpired`；
///    网络超时 / 断网 / 5xx / 文件缺失保留真实 `ProviderError` 分类。
pub(crate) fn run_managed_oauth<T>(
    kind: ProviderKind,
    oauth_path: &Path,
    fetch: impl FnMut(&CpaOAuthRecord) -> ProviderResult<T>,
) -> ProviderResult<(CpaOAuthRecord, T)> {
    run_managed_oauth_with(kind, oauth_path, load_valid_record, fetch)
}

fn run_managed_oauth_with<T>(
    kind: ProviderKind,
    oauth_path: &Path,
    mut loader: impl FnMut(ProviderKind, &Path, bool) -> Result<CpaOAuthRecord, OAuthRefreshError>,
    mut fetch: impl FnMut(&CpaOAuthRecord) -> ProviderResult<T>,
) -> ProviderResult<(CpaOAuthRecord, T)> {
    let mut record =
        loader(kind, oauth_path, false).map_err(OAuthRefreshError::into_provider_error)?;
    match fetch(&record) {
        Ok(value) => Ok((record, value)),
        Err(ProviderError::AuthRequired { .. } | ProviderError::SessionExpired { .. }) => {
            record =
                loader(kind, oauth_path, true).map_err(OAuthRefreshError::into_provider_error)?;
            let value = fetch(&record).map_err(|err| match err {
                ProviderError::AuthRequired { .. } | ProviderError::SessionExpired { .. } => {
                    ProviderError::session_expired(None)
                }
                other => other,
            })?;
            Ok((record, value))
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::common::http_client::HttpError;

    fn sample_record(token: &str) -> CpaOAuthRecord {
        CpaOAuthRecord {
            provider_type: "codex".into(),
            access_token: token.into(),
            refresh_token: Some("rt".into()),
            ..Default::default()
        }
    }

    #[test]
    fn retries_once_after_auth_error_and_returns_refreshed_record() {
        let mut calls = 0;
        let (record, body) = run_managed_oauth_with(
            ProviderKind::Codex,
            Path::new("/tmp/codex.json"),
            |_, _, force| Ok(sample_record(if force { "new-at" } else { "old-at" })),
            |r| {
                calls += 1;
                if r.access_token == "old-at" {
                    Err(ProviderError::auth_required(None))
                } else {
                    Ok("ok-body")
                }
            },
        )
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(record.access_token, "new-at");
        assert_eq!(body, "ok-body");
    }

    #[test]
    fn maps_repeated_auth_error_to_session_expired_without_cli_advice() {
        let err = run_managed_oauth_with(
            ProviderKind::Grok,
            Path::new("/tmp/grok.json"),
            |_, _, _| Ok(sample_record("still-bad")),
            |_| -> ProviderResult<()> { Err(ProviderError::auth_required(None)) },
        )
        .unwrap_err();
        assert_eq!(err, ProviderError::SessionExpired { advice: None });
    }

    #[test]
    fn preserves_timeout_during_forced_refresh_instead_of_faking_session_expired() {
        let err = run_managed_oauth_with(
            ProviderKind::Claude,
            Path::new("/tmp/claude.json"),
            |_, _, force| {
                if force {
                    Err(OAuthRefreshError::Http(HttpError::Timeout.into()))
                } else {
                    Ok(sample_record("old-at"))
                }
            },
            |_| -> ProviderResult<()> { Err(ProviderError::auth_required(None)) },
        )
        .unwrap_err();
        assert_eq!(err, ProviderError::Timeout);
    }

    #[test]
    fn does_not_refresh_on_non_auth_fetch_error() {
        let mut force_called = false;
        let err = run_managed_oauth_with(
            ProviderKind::Gemini,
            Path::new("/tmp/gemini.json"),
            |_, _, force| {
                if force {
                    force_called = true;
                }
                Ok(sample_record("at"))
            },
            |_| -> ProviderResult<()> { Err(ProviderError::Timeout) },
        )
        .unwrap_err();
        assert!(!force_called);
        assert_eq!(err, ProviderError::Timeout);
    }
}
