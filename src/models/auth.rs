//! Provider 授权来源模型（GPUI-free）。
//!
//! 模型：`Provider（怎么拉数据） × Token 来源（怎么拿 token）`。
//! 每个已配置的额外来源 = 一个监控条目（卡片 / 历史 / 告警的单位）。
//! 默认条目是隐式的本机登录态（`ResolvedAuth::LocalDefault`），不在配置里出现。

use super::provider::{ProviderId, ProviderKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Provider 在默认本机登录态之外支持的授权方式。
///
/// 由 `ProviderCapabilities::extra_auth_methods()` 声明；未声明的方式不允许配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    /// 指定一个 CLI 配置目录（如 `CODEX_HOME` / `CLAUDE_CONFIG_DIR` 指向的目录）。
    /// BananaTray 对该目录只读；token 续期与写回由目录内的 CLI 负责。
    ConfigDir,
    /// BananaTray 托管密钥，存于 `credentials.json` 对应实例条目。
    Key,
}

/// 账号授权方式的持久化配置（`settings.provider.accounts[].source`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthSource {
    /// 指定 CLI 配置目录；外部凭据只读。
    ConfigDir { path: PathBuf },
    /// BananaTray 托管密钥；值存于 `credentials.json` 中该实例的条目。
    Key,
}

impl AuthSource {
    pub fn method(&self) -> AuthMethod {
        match self {
            Self::ConfigDir { .. } => AuthMethod::ConfigDir,
            Self::Key => AuthMethod::Key,
        }
    }

    /// 该来源是否把凭据所有权交给外部程序（BananaTray 只读）。
    pub fn is_external(&self) -> bool {
        matches!(self, Self::ConfigDir { .. })
    }
}

/// 单次刷新时传给 provider 的授权解析结果。
///
/// 语义约束：命名账号（`Account` 实例）只允许使用自己声明的来源，
/// 不允许回落本机探测链——回落会把默认账号的数据混进别的账号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedAuth {
    /// 默认本机登录态：provider 走既有探测链（settings 凭证 → env → 本地文件）。
    LocalDefault,
    /// 指定的 CLI 配置目录（只读）。
    ConfigDir(PathBuf),
    /// 托管密钥（已从 credentials.json 解析出值）。
    Token(String),
    /// 声明了托管密钥但存储缺失。
    MissingToken,
}

impl ResolvedAuth {
    /// 对应的授权方式（`LocalDefault` 是隐式默认，不算"额外方式"）。
    pub fn method(&self) -> Option<AuthMethod> {
        match self {
            Self::LocalDefault => None,
            Self::ConfigDir(_) => Some(AuthMethod::ConfigDir),
            Self::Token(_) | Self::MissingToken => Some(AuthMethod::Key),
        }
    }
}

/// `settings.provider.accounts` 中的一条额外账号实例。
///
/// 一个 ProviderKind 的默认账号（本机登录态）是隐式的；
/// 这里登记的每一条都是独立的监控条目。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderAccount {
    /// 实例 slug；完整 id_key 为 `{provider}@{id}`，如 `codex@work`。
    pub id: String,
    /// 内置 provider 的 id_key（如 `codex`）。只允许内置类型。
    pub provider: String,
    /// 显示名；为空时 UI 用远端 email 或 slug 兜底。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub source: AuthSource,
}

impl ProviderAccount {
    pub fn id_key(&self) -> String {
        format!("{}@{}", self.provider, self.id)
    }

    /// 由持久化字段解析运行时 ProviderId；provider 不是内置类型时返回 None。
    pub fn provider_id(&self) -> Option<ProviderId> {
        ProviderKind::from_id_key(&self.provider)
            .map(|kind| ProviderId::Account(kind, self.id.clone()))
    }

    /// 该实例在 credentials.json / 凭证快照中的 secret key。
    pub fn credential_key(&self) -> String {
        self.provider_id()
            .map(|id| id.credential_key())
            .unwrap_or_else(|| format!("{}#token", self.id_key()))
    }

    /// 用户可见名：label 缺省时回落到 slug。
    pub fn display_label(&self) -> String {
        self.label.clone().unwrap_or_else(|| self.id.clone())
    }
}

/// 校验账号 slug：非空、不含 `@` / `:` / `#`（保证 id_key 可解析、secret key 不冲突）。
pub fn valid_account_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// 归一化加载时读到的账号列表：丢弃非法条目（坏 slug、非内置 provider、重复 id_key）。
/// 单条非法不拖垮整份配置。
pub fn normalize_accounts(accounts: Vec<ProviderAccount>) -> Vec<ProviderAccount> {
    let mut seen = std::collections::HashSet::new();
    accounts
        .into_iter()
        .filter(|account| {
            if !valid_account_slug(&account.id) {
                log::warn!(target: "settings", "dropping account with invalid slug: {}", account.id);
                return false;
            }
            if ProviderKind::from_id_key(&account.provider).is_none() {
                log::warn!(
                    target: "settings",
                    "dropping account {}: provider {} is not a built-in kind",
                    account.id,
                    account.provider
                );
                return false;
            }
            if !seen.insert(account.id_key()) {
                log::warn!(target: "settings", "dropping duplicate account id: {}", account.id_key());
                return false;
            }
            true
        })
        .collect()
}

/// 所有 `Key` 来源账号的 id_key 集合——credentials.json 启动修剪的保留清单。
/// ConfigDir 账号的凭据由目录内 CLI 持有，不需要托管 token，
/// 留在清单里会让已从 Key 改为 ConfigDir 的账号密钥永久闲置在磁盘上。
pub fn key_account_id_keys(accounts: &[ProviderAccount]) -> std::collections::BTreeSet<String> {
    accounts
        .iter()
        .filter(|account| matches!(account.source, AuthSource::Key))
        .map(ProviderAccount::id_key)
        .collect()
}

/// ProviderAccount 的非密钥参数预留位（region、base_url 等）。
pub type AccountParams = BTreeMap<String, String>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_id_key_and_provider_id_round_trip() {
        let account = ProviderAccount {
            id: "work".to_string(),
            provider: "codex".to_string(),
            label: Some("工作".to_string()),
            source: AuthSource::Key,
        };
        assert_eq!(account.id_key(), "codex@work");
        assert_eq!(
            account.provider_id(),
            Some(ProviderId::Account(ProviderKind::Codex, "work".into()))
        );
        assert_eq!(account.credential_key(), "codex@work#token");
    }

    #[test]
    fn key_account_id_keys_only_keeps_key_source() {
        let accounts = vec![
            ProviderAccount {
                id: "work".into(),
                provider: "kimi".into(),
                label: None,
                source: AuthSource::Key,
            },
            ProviderAccount {
                id: "home".into(),
                provider: "codex".into(),
                label: None,
                source: AuthSource::ConfigDir {
                    path: PathBuf::from("/tmp/codex-home"),
                },
            },
        ];
        let keys = key_account_id_keys(&accounts);
        assert!(keys.contains("kimi@work"));
        // ConfigDir 账号不需要托管 token,不应成为 credentials.json 的保留理由。
        assert!(!keys.contains("codex@home"));
    }

    #[test]
    fn normalize_drops_invalid_entries() {
        let accounts = vec![
            ProviderAccount {
                id: "bad slug".into(),
                provider: "codex".into(),
                label: None,
                source: AuthSource::Key,
            },
            ProviderAccount {
                id: "ok".into(),
                provider: "nosuchprovider".into(),
                label: None,
                source: AuthSource::Key,
            },
            ProviderAccount {
                id: "ok".into(),
                provider: "codex".into(),
                label: None,
                source: AuthSource::Key,
            },
            ProviderAccount {
                id: "ok".into(),
                provider: "codex".into(),
                label: None,
                source: AuthSource::ConfigDir {
                    path: PathBuf::from("/tmp"),
                },
            },
        ];
        let normalized = normalize_accounts(accounts);
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized[0].id_key(), "codex@ok");
    }
}
