use crate::providers::common::http_client;
use anyhow::Result;
use std::time::Duration;

const USAGE_SUMMARY_URL: &str = "https://cursor.com/api/usage-summary";
const PROFILE_GET_ME_URL: &str = "https://api2.cursor.sh/aiserver.v1.DashboardService/GetMe";
const PROFILE_TIMEOUT: Duration = Duration::from_secs(3);

fn usage_summary_headers(cookie: &str) -> [String; 2] {
    [
        format!("Cookie: {}", cookie),
        "Content-Type: application/json".to_string(),
    ]
}

fn profile_headers(access_token: &str) -> [String; 3] {
    [
        format!("Authorization: Bearer {}", access_token),
        "Accept: application/json".to_string(),
        "Connect-Protocol-Version: 1".to_string(),
    ]
}

pub(super) fn fetch_usage_summary(cookie: &str) -> Result<String> {
    let headers = usage_summary_headers(cookie);
    let header_refs: Vec<_> = headers.iter().map(String::as_str).collect();
    http_client::get(USAGE_SUMMARY_URL, &header_refs)
}

/// 通过 Cursor Connect JSON RPC 拉取当前账号档案（best-effort，独立短超时）。
///
/// 相比 `cursor.com/api/auth/me` 仅支持 WorkOS user id（GitHub / Google / X 等登录常返回 404），
/// `DashboardService/GetMe` 是 IDE / CLI 共用身份接口，使用同一 Bearer token 并返回 `authId` 供校验。
pub(super) fn fetch_account_profile(access_token: &str) -> Result<String> {
    let headers = profile_headers(access_token);
    let header_refs: Vec<_> = headers.iter().map(String::as_str).collect();
    http_client::post_json_with_timeout(
        PROFILE_GET_ME_URL,
        &header_refs,
        "{}",
        Some(PROFILE_TIMEOUT),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_summary_request_uses_expected_url_and_headers() {
        let headers = usage_summary_headers("cookie=value");

        assert_eq!(USAGE_SUMMARY_URL, "https://cursor.com/api/usage-summary");
        assert_eq!(headers[0], "Cookie: cookie=value");
        assert_eq!(headers[1], "Content-Type: application/json");
    }

    #[test]
    fn profile_request_uses_connect_json_rpc_headers() {
        let headers = profile_headers("jwt-token");

        assert_eq!(
            PROFILE_GET_ME_URL,
            "https://api2.cursor.sh/aiserver.v1.DashboardService/GetMe"
        );
        assert_eq!(headers[0], "Authorization: Bearer jwt-token");
        assert_eq!(headers[1], "Accept: application/json");
        assert_eq!(headers[2], "Connect-Protocol-Version: 1");
    }
}
