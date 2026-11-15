//! Claude OAuth 凭证管理
//!
//! 从 ~/.claude/.credentials.json 加载凭证，支持 Token 刷新检查。

use crate::platform::atomic_file::write_private_file_atomically;
use crate::providers::{ProviderError, ProviderResult};
use log::debug;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// OAuth 凭证
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaudeOAuthCredentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// 过期时间（毫秒时间戳）
    pub expires_at: Option<f64>,
    pub subscription_type: Option<String>,
}

impl ClaudeOAuthCredentials {
    /// 从 `config_dir/.credentials.json` 加载凭证；`config_dir=None` 走默认 `~/.claude`。
    pub fn load(config_dir: Option<&std::path::Path>) -> ProviderResult<Self> {
        let path = Self::credentials_path_for(config_dir);

        let content = std::fs::read_to_string(&path)
            .map_err(|_| ProviderError::config_missing("~/.claude/.credentials.json"))?;

        let json: serde_json::Value = serde_json::from_str(&content)
            .map_err(|_| ProviderError::parse_failed("Claude credentials JSON"))?;

        let oauth = json
            .get("claudeAiOauth")
            .ok_or_else(|| ProviderError::config_missing("claudeAiOauth"))?;

        let raw_access_token = oauth
            .get("accessToken")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::config_missing("accessToken"))?;

        let access_token = raw_access_token.trim().to_string();
        if access_token.is_empty() {
            return Err(ProviderError::config_missing("accessToken"));
        }

        Ok(ClaudeOAuthCredentials {
            access_token,
            refresh_token: oauth
                .get("refreshToken")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            expires_at: oauth.get("expiresAt").and_then(|v| v.as_f64()),
            subscription_type: oauth
                .get("subscriptionType")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        })
    }

    /// 尝试加载凭证，失败返回 None
    pub fn try_load(config_dir: Option<&std::path::Path>) -> Option<Self> {
        Self::load(config_dir).ok()
    }

    /// Token 是否需要刷新（过期或 5 分钟内过期）
    pub fn needs_refresh(&self) -> bool {
        if let Some(expires_at) = self.expires_at {
            let now_ms = Self::current_time_ms();
            let buffer_ms = 5.0 * 60.0 * 1000.0;
            now_ms + buffer_ms >= expires_at
        } else {
            true
        }
    }

    /// 应用刷新响应到凭证
    pub fn apply_refresh(&mut self, response: &TokenRefreshResponse) {
        self.access_token = response.access_token.clone();
        if let Some(ref new_refresh) = response.refresh_token {
            self.refresh_token = Some(new_refresh.clone());
        }
        if let Some(expires_in) = response.expires_in {
            let now_ms = Self::current_time_ms();
            self.expires_at = Some(now_ms + expires_in as f64 * 1000.0);
        }
    }

    /// 凭证文件路径；`config_dir` 为账号实例的 `CLAUDE_CONFIG_DIR`。
    pub fn credentials_path_for(config_dir: Option<&std::path::Path>) -> PathBuf {
        match config_dir {
            Some(dir) => dir.join(".credentials.json"),
            None => dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".claude")
                .join(".credentials.json"),
        }
    }

    /// 当前时间（毫秒时间戳）
    pub fn current_time_ms() -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as f64
    }
}

/// Token 刷新响应
#[derive(Debug, Deserialize)]
pub struct TokenRefreshResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i64>,
}

/// 刷新 Token
pub fn refresh_oauth_token(refresh_token: &str) -> ProviderResult<TokenRefreshResponse> {
    const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
    const SCOPES: &str = "user:profile user:inference user:sessions:claude_code";
    const REFRESH_URL: &str = "https://platform.claude.com/v1/oauth/token";

    let body = serde_json::json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
        "client_id": CLIENT_ID,
        "scope": SCOPES
    });

    let response = crate::providers::common::http_client::post_json(
        REFRESH_URL,
        &["Content-Type: application/json"],
        &body.to_string(),
    )
    .map_err(|err| ProviderError::classify(&err))?;

    let refresh_response: TokenRefreshResponse = serde_json::from_str(&response)
        .map_err(|_| ProviderError::parse_failed("Claude token refresh response"))?;

    Ok(refresh_response)
}

/// 原子保存凭证到文件（先写临时文件再 rename，不会破坏原文件）
/// 只允许对默认登录态调用；ConfigDir 账号目录只读，token 续期由目录内 CLI 负责。
pub fn save_credentials_atomic(creds: &ClaudeOAuthCredentials) -> ProviderResult<()> {
    let path = ClaudeOAuthCredentials::credentials_path_for(None);

    // 读取现有文件，解析失败则报错（不覆盖损坏文件）
    let existing = std::fs::read_to_string(&path)
        .map_err(|_| ProviderError::config_missing("~/.claude/.credentials.json"))?;
    let mut json: serde_json::Value = serde_json::from_str(&existing)
        .map_err(|_| ProviderError::parse_failed("Claude credentials JSON"))?;

    let oauth = json
        .get_mut("claudeAiOauth")
        .and_then(|value| value.as_object_mut())
        .ok_or_else(|| ProviderError::parse_failed("claudeAiOauth is not an object"))?;
    oauth.insert(
        "accessToken".to_string(),
        serde_json::json!(creds.access_token),
    );
    oauth.insert(
        "refreshToken".to_string(),
        serde_json::json!(creds.refresh_token),
    );
    oauth.insert("expiresAt".to_string(), serde_json::json!(creds.expires_at));
    oauth.insert(
        "subscriptionType".to_string(),
        serde_json::json!(creds.subscription_type),
    );

    let serialized = serde_json::to_string_pretty(&json)
        .map_err(|_| ProviderError::parse_failed("Claude credentials JSON"))?;

    write_private_file_atomically(&path, serialized.as_bytes()).map_err(|err| {
        ProviderError::fetch_failed(&format!("replace credentials file atomically: {err}"))
    })?;

    debug!("Claude: credentials file updated");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::test_support::env_lock;

    #[test]
    fn test_needs_refresh_when_expired() {
        let creds = ClaudeOAuthCredentials {
            access_token: "test".to_string(),
            refresh_token: None,
            expires_at: Some(ClaudeOAuthCredentials::current_time_ms() - 60_000.0),
            subscription_type: None,
        };
        assert!(creds.needs_refresh());
    }

    #[test]
    fn test_needs_refresh_when_within_buffer() {
        let creds = ClaudeOAuthCredentials {
            access_token: "test".to_string(),
            refresh_token: None,
            expires_at: Some(ClaudeOAuthCredentials::current_time_ms() + 3.0 * 60_000.0),
            subscription_type: None,
        };
        assert!(creds.needs_refresh());
    }

    #[test]
    fn test_needs_refresh_when_not_needed() {
        let creds = ClaudeOAuthCredentials {
            access_token: "test".to_string(),
            refresh_token: None,
            expires_at: Some(ClaudeOAuthCredentials::current_time_ms() + 10.0 * 60_000.0),
            subscription_type: None,
        };
        assert!(!creds.needs_refresh());
    }

    #[test]
    fn test_needs_refresh_when_no_expiry() {
        let creds = ClaudeOAuthCredentials {
            access_token: "test".to_string(),
            refresh_token: None,
            expires_at: None,
            subscription_type: None,
        };
        assert!(creds.needs_refresh());
    }

    #[test]
    fn test_apply_refresh() {
        let mut creds = ClaudeOAuthCredentials {
            access_token: "old".to_string(),
            refresh_token: Some("old_rt".to_string()),
            expires_at: None,
            subscription_type: None,
        };

        let response = TokenRefreshResponse {
            access_token: "new_token".to_string(),
            refresh_token: Some("new_rt".to_string()),
            expires_in: Some(3600),
        };

        creds.apply_refresh(&response);

        assert_eq!(creds.access_token, "new_token");
        assert_eq!(creds.refresh_token, Some("new_rt".to_string()));
        assert!(creds.expires_at.is_some());
        assert!(!creds.needs_refresh());
    }

    #[test]
    fn test_save_credentials_atomic_preserves_extra_fields() {
        let _guard = env_lock().lock().unwrap();
        let temp_home = tempfile::tempdir().unwrap();
        let claude_dir = temp_home.path().join(".claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        let credentials_path = claude_dir.join(".credentials.json");
        std::fs::write(
            &credentials_path,
            serde_json::json!({
                "claudeAiOauth": {
                    "accessToken": "old-access",
                    "refreshToken": "old-refresh",
                    "expiresAt": 123.0,
                    "subscriptionType": "pro",
                    "userId": "user-123",
                    "createdAt": 111.0,
                    "scopes": ["user:profile"]
                },
                "other": "keep-me"
            })
            .to_string(),
        )
        .unwrap();

        let old_home = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", temp_home.path()) };

        let result = save_credentials_atomic(&ClaudeOAuthCredentials {
            access_token: "new-access".to_string(),
            refresh_token: Some("new-refresh".to_string()),
            expires_at: Some(456.0),
            subscription_type: Some("max".to_string()),
        });

        match old_home {
            Some(home) => unsafe { std::env::set_var("HOME", home) },
            None => unsafe { std::env::remove_var("HOME") },
        }

        assert!(result.is_ok());

        let updated: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&credentials_path).unwrap()).unwrap();
        assert_eq!(updated["other"], "keep-me");
        assert_eq!(updated["claudeAiOauth"]["userId"], "user-123");
        assert_eq!(updated["claudeAiOauth"]["createdAt"], 111.0);
        assert_eq!(updated["claudeAiOauth"]["scopes"][0], "user:profile");
        assert_eq!(updated["claudeAiOauth"]["accessToken"], "new-access");
        assert_eq!(updated["claudeAiOauth"]["refreshToken"], "new-refresh");
        assert_eq!(updated["claudeAiOauth"]["expiresAt"], 456.0);
        assert_eq!(updated["claudeAiOauth"]["subscriptionType"], "max");
    }
}
