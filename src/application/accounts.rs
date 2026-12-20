use crate::models::{ProviderAccount, ProviderId};

/// 托管 OAuth 账号保存时携带的凭证来源（均不得出现在 Debug / 日志 / settings.json 中）。
pub enum AccountOAuthPayload {
    /// 应用内 OAuth 浏览器登录刚换回的记录。
    Record(Box<crate::oauth::CpaOAuthRecord>),
    /// 用户粘贴的 CPA JSON 文本或文件路径（在后台 I/O 线程解析并校验）。
    CpaImport(String),
    /// 后台落盘成功后的脱敏标记（供 `AccountWriteFinished` 识别凭证已更新，不把 token 回传前台）。
    Persisted,
}

impl std::fmt::Debug for AccountOAuthPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Record(_) => f.write_str("Record(<redacted>)"),
            Self::CpaImport(_) => f.write_str("CpaImport(<redacted>)"),
            Self::Persisted => f.write_str("Persisted"),
        }
    }
}

pub enum AccountWrite {
    Save {
        account: ProviderAccount,
        creating: bool,
        token: Option<String>,
        oauth: Option<AccountOAuthPayload>,
    },
    Delete(ProviderId),
}

/// 账号写入或 OAuth 登录失败的用户可见错误类别，i18n 文案经 `message_key` 查表。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountError {
    Invalid,
    Token,
    OAuthImport,
    OAuthProviderMismatch,
    OAuthPortBusy,
    GeminiClientConfig,
    OAuthFailed,
    Save,
}

impl AccountError {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::Invalid => "provider.accounts.error_invalid",
            Self::Token => "provider.accounts.error_token",
            Self::OAuthImport => "provider.accounts.error_oauth_import",
            Self::OAuthProviderMismatch => "provider.accounts.error_oauth_provider_mismatch",
            Self::OAuthPortBusy => "provider.accounts.error_oauth_port_busy",
            Self::GeminiClientConfig => "provider.accounts.error_gemini_client_config",
            Self::OAuthFailed => "provider.accounts.error_oauth_failed",
            Self::Save => "provider.accounts.error_save",
        }
    }
}

impl std::fmt::Debug for AccountWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountWrite").finish_non_exhaustive()
    }
}

impl AccountWrite {
    pub(crate) fn apply_settings(&self, settings: &mut crate::models::AppSettings) {
        match self {
            Self::Save {
                account, creating, ..
            } => {
                let config = &mut settings.provider;
                if let Some(existing) = config
                    .accounts
                    .iter_mut()
                    .find(|a| a.id_key() == account.id_key())
                {
                    *existing = account.clone();
                } else if *creating {
                    config.accounts.push(account.clone());
                    config.register_discovered_accounts();
                }
            }
            Self::Delete(id) => settings.provider.remove_provider_references(id),
        }
    }

    pub(crate) fn apply_credentials(
        &self,
        credentials: &mut crate::credentials_store::CredentialsStore,
    ) {
        match self {
            Self::Save {
                account,
                token: Some(token),
                ..
            } => credentials.set_token(&account.id_key(), token.clone()),
            Self::Delete(id) => {
                credentials.remove(&id.id_key());
            }
            Self::Save { token: None, .. } => {}
        }
    }
}
