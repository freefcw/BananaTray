//! `credentials.json` — BananaTray 托管密钥的持久化存储。
//!
//! 与 `settings.json` 分离：settings 存用户偏好（可读可备份），
//! credentials 存 `AuthSource::Key` 账号实例的密钥（文件权限 0600，原子写入）。
//! `AuthSource::OAuth` 账号则以 CPA 兼容单账号 JSON 独立存放于 `auth/` 目录。

use crate::platform::atomic_file::write_private_file_atomically;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// credentials.json 中单个账号实例的密钥记录。
///
/// 扁平字段设计为后续扩展预留：OAuth 落地后可增加
/// `refresh_token` / `expires_at` 等可选字段而不破坏已有文件。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AccountSecret {
    /// `AuthSource::Key` 来源的密钥值。
    pub token: String,
}

/// credentials.json 的完整持久化模型。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CredentialsStore {
    #[serde(default)]
    version: u32,
    /// key = 账号实例 id_key（如 `codex@work`）。
    #[serde(default)]
    entries: BTreeMap<String, AccountSecret>,
}

impl CredentialsStore {
    pub fn token_for(&self, account_id_key: &str) -> Option<&str> {
        self.entries
            .get(account_id_key)
            .map(|secret| secret.token.as_str())
            .filter(|token| !token.is_empty())
    }

    pub fn set_token(&mut self, account_id_key: &str, token: String) {
        self.entries
            .insert(account_id_key.to_string(), AccountSecret { token });
    }

    pub fn remove(&mut self, account_id_key: &str) -> bool {
        self.entries.remove(account_id_key).is_some()
    }

    /// 清理"长得像账号实例但已不在配置里"的密钥；返回是否有条目被清掉。
    /// 只动 `kind@slug` 形态的 key：其它形态的 key（如未来默认条目的
    /// OAuth token）不属于账号密钥，不能误删。
    pub fn retain(&mut self, keep: &std::collections::BTreeSet<String>) -> bool {
        let before = self.entries.len();
        self.entries.retain(|key, _| {
            !matches!(
                crate::models::ProviderId::from_id_key(key),
                crate::models::ProviderId::Account(..)
            ) || keep.contains(key)
        });
        self.entries.len() != before
    }

    /// 所有 id_key → token 的快照，供 UpdateConfig 注入。
    pub fn tokens(&self) -> BTreeMap<String, String> {
        self.entries
            .iter()
            .filter(|(_, secret)| !secret.token.is_empty())
            .map(|(key, secret)| (key.clone(), secret.token.clone()))
            .collect()
    }

    fn normalized(self) -> Self {
        Self {
            version: CREDENTIALS_VERSION,
            ..self
        }
    }
}

const CREDENTIALS_VERSION: u32 = 1;

/// credentials.json 的默认存放路径（与 settings.json 同目录）。
pub fn credentials_path() -> PathBuf {
    crate::platform::paths::app_config_dir().join("credentials.json")
}

/// 启动加载托管密钥并按当前账号配置修剪：手改 settings.json 删了账号、
/// 或把账号改回 OAuth 来源后，残留的密钥在启动时清掉并落盘。
pub fn load_for_accounts(
    path: &Path,
    accounts: &[crate::models::ProviderAccount],
) -> CredentialsStore {
    let mut store = load(path);
    // 只保留 Key 来源账号：OAuth 账号的凭据在 auth/ 独立文件中，托管 token 无需留存。
    let configured_keys = crate::models::key_account_id_keys(accounts);
    if store.retain(&configured_keys) {
        if let Err(err) = save(path, &store) {
            log::warn!(target: "settings", "credentials.json 清理后保存失败: {}", err);
        }
    }
    store
}

/// 加载 credentials.json；文件缺失或损坏时返回空 store
/// （损坏不打断启动——最坏后果是 Key 账号报"密钥缺失"，而非全部设置回退）。
/// 损坏文件会被备份为 `credentials.json.corrupt-{ts}` 后移出加载路径，
/// 防止后续保存把空存储覆盖到原始内容上。
pub fn load(path: &Path) -> CredentialsStore {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(_) => return CredentialsStore::default(),
    };
    match serde_json::from_str::<CredentialsStore>(&content) {
        Ok(store) => store.normalized(),
        Err(err) => {
            // 与 settings.json 同一语义：备份损坏现场供人工恢复，
            // 避免后续保存把空存储写回、彻底覆盖原始密钥。
            let backup = crate::settings_store::backup_corrupt_file_at(path);
            log::warn!(
                target: "settings",
                "credentials.json 解析失败，按空存储处理: {} (备份: {})",
                err,
                backup
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "失败".to_string())
            );
            CredentialsStore::default()
        }
    }
}

/// 原子写入 credentials.json（0600）。
pub fn save(path: &Path, store: &CredentialsStore) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut store = store.clone();
    store.version = CREDENTIALS_VERSION;
    let content = serde_json::to_string_pretty(&store)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    write_private_file_atomically(path, content.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_persists_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.json");

        let mut store = CredentialsStore::default();
        store.set_token("codex@work", "secret-token".to_string());
        save(&path, &store).unwrap();

        let loaded = load(&path);
        assert_eq!(loaded.token_for("codex@work"), Some("secret-token"));
        assert_eq!(loaded.token_for("missing"), None);
    }

    #[test]
    fn missing_file_loads_empty_store() {
        let loaded = load(Path::new("/nonexistent/credentials.json"));
        assert!(loaded.tokens().is_empty());
    }

    #[test]
    fn corrupt_file_loads_empty_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(load(&path).tokens().is_empty());
        // 损坏现场被备份移出加载路径,而不是留在原地被后续保存覆盖。
        assert!(!path.exists());
        let backup = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .find(|name| name.starts_with("credentials.json.corrupt-"));
        assert!(backup.is_some(), "expected corrupt backup file");
    }

    #[test]
    fn retain_only_prunes_account_shaped_keys() {
        let keep = ["kimi@team".to_string()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>();
        let mut store = CredentialsStore::default();
        store.set_token("kimi@team", "t".to_string()); // 配置内 → 保留
        store.set_token("codex@work", "t".to_string()); // 账号形态但已删 → 清掉
        store.set_token("codex", "t".to_string()); // 非账号形态 → 不动

        assert!(store.retain(&keep));
        assert!(store.token_for("kimi@team").is_some());
        assert!(store.token_for("codex@work").is_none());
        assert!(store.token_for("codex").is_some());
    }

    #[test]
    fn remove_drops_entry() {
        let mut store = CredentialsStore::default();
        store.set_token("codex@work", "t".to_string());
        assert!(store.remove("codex@work"));
        assert!(store.token_for("codex@work").is_none());
    }
}
