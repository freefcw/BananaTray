//! CPA（CLIProxyAPI）兼容的单账号 OAuth JSON 存储与导入解析。
//!
//! 落盘位置：`<app_config_dir>/auth/{provider}-{slug}.json`（Unix `0600` 原子写入）。
//! 扁平结构与 CPA `auth-dir` 一致，可直接互导；未知字段经 `#[serde(flatten)]` 透传保留。

use crate::models::{AuthSource, ProviderAccount, ProviderId, ProviderKind};
use crate::platform::atomic_file::write_private_file_atomically;
use crate::utils::time_utils;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// 串行化托管 OAuth 文件的写/删与条件回写，防止后台刷新覆盖刚完成重登的新凭证。
static OAUTH_FILE_LOCK: Mutex<()> = Mutex::new(());

/// 刷新结果条件写回（CAS）的执行结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveIfUnchangedOutcome {
    Saved,
    SkippedReplaced,
    SkippedMissing,
}

/// 导入或解析 CPA JSON 时的错误分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpaImportError {
    /// 文件读取失败（路径无效或不可读）。
    Unreadable,
    /// JSON 语法或结构不合法，或缺少可用 token。
    InvalidFormat,
    /// JSON 中声明的 `type` 与目标服务商不匹配。
    ProviderMismatch,
}

/// CPA 兼容的单账号 OAuth 凭证记录。
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpaOAuthRecord {
    /// CPA provider 标识：`codex` / `claude` / `gemini` / `grok`。
    #[serde(rename = "type")]
    pub provider_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_type: Option<String>,
    /// CPA 主到期时间字段（RFC3339）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired: Option<String>,
    /// Gemini / Google OAuth 兼容到期时间字段（RFC3339）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_refresh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_issuer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc_client_id: Option<String>,
    /// 保留 CPA 其他未知字段（如 `model_aliases`、`disabled`、`organization_type` 等）。
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl std::fmt::Debug for CpaOAuthRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CpaOAuthRecord")
            .field("provider_type", &self.provider_type)
            .field("has_access_token", &!self.access_token.is_empty())
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("expired", &self.expired)
            .finish_non_exhaustive()
    }
}

impl CpaOAuthRecord {
    /// 返回最可靠的到期时间戳（秒），同时兼容 `expired` 与 `expiry`。
    pub fn expiry_epoch_secs(&self) -> Option<i64> {
        self.expired
            .as_deref()
            .or(self.expiry.as_deref())
            .and_then(time_utils::parse_iso8601_to_epoch)
    }

    /// 距离到期不足 `skew_secs` 秒（或已过期）时返回 true。
    pub fn needs_refresh(&self, now_epoch: i64, skew_secs: i64) -> bool {
        if self.access_token.trim().is_empty() {
            return true;
        }
        match self.expiry_epoch_secs() {
            Some(expiry) => expiry - now_epoch <= skew_secs,
            None => false,
        }
    }

    /// 刷新成功后更新 token 与时间戳，同时同步 Gemini 嵌套 `token` 对象（若存在）。
    pub fn apply_refreshed(
        &mut self,
        access_token: String,
        refresh_token: Option<String>,
        id_token: Option<String>,
        expires_in_secs: Option<i64>,
        now_epoch: i64,
    ) {
        self.access_token = access_token;
        if let Some(rt) = refresh_token.filter(|v| !v.trim().is_empty()) {
            self.refresh_token = Some(rt);
        }
        if let Some(id_tok) = id_token.filter(|v| !v.trim().is_empty()) {
            self.id_token = Some(id_tok);
        }
        let now_iso = time_utils::epoch_to_iso8601(now_epoch.max(0) as u64);
        self.last_refresh = Some(now_iso);
        if let Some(secs) = expires_in_secs.filter(|s| *s > 0) {
            let exp_iso = time_utils::epoch_to_iso8601((now_epoch + secs).max(0) as u64);
            self.expired = Some(exp_iso.clone());
            if self.provider_type == "gemini" || self.expiry.is_some() {
                self.expiry = Some(exp_iso);
            }
        }
        // 清理可能从旧 CPA / 原生文件带入的过期别名字段，避免写出两套互相矛盾的过期时间。
        self.extra.remove("expires_at");
        self.extra.remove("expiry_date");
        self.backfill_identity_from_jwt();
        self.sync_nested_token_object();
    }

    /// 若 `id_token` 为 JWT，补齐缺失的 `email` / `account_id` / `plan_type`。
    pub fn backfill_identity_from_jwt(&mut self) {
        let Some(payload) = self.id_token.as_deref().and_then(decode_jwt_payload) else {
            return;
        };
        if self.email.is_none() {
            self.email = json_text(&payload, "email").or_else(|| {
                payload
                    .get("https://api.openai.com/profile")
                    .and_then(|v| json_text(v, "email"))
            });
        }
        if self.account_id.is_none() {
            self.account_id = payload
                .get("https://api.openai.com/auth")
                .and_then(|v| json_text(v, "chatgpt_account_id"))
                .or_else(|| json_text(&payload, "chatgpt_account_id"));
        }
        if self.plan_type.is_none() {
            self.plan_type = payload
                .get("https://api.openai.com/auth")
                .and_then(|v| json_text(v, "chatgpt_plan_type"))
                .or_else(|| json_text(&payload, "chatgpt_plan_type"));
        }
    }

    /// Gemini 记录若带 CPA 嵌套 `token` 对象（或本身为 Gemini），保持嵌套字段与顶层同步。
    pub fn sync_nested_token_object(&mut self) {
        if self.provider_type != "gemini" && !self.extra.contains_key("token") {
            return;
        }
        let mut token_obj = self
            .extra
            .get("token")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if !self.access_token.is_empty() {
            token_obj.insert(
                "access_token".into(),
                Value::String(self.access_token.clone()),
            );
        }
        if let Some(rt) = &self.refresh_token {
            token_obj.insert("refresh_token".into(), Value::String(rt.clone()));
        }
        let token_type = self
            .token_type
            .clone()
            .unwrap_or_else(|| "Bearer".to_string());
        token_obj.insert("token_type".into(), Value::String(token_type));
        if let Some(exp) = self.expiry.as_ref().or(self.expired.as_ref()) {
            token_obj.insert("expiry".into(), Value::String(exp.clone()));
        }
        if let Some(cid) = &self.client_id {
            token_obj.insert("client_id".into(), Value::String(cid.clone()));
        }
        if let Some(csec) = &self.client_secret {
            token_obj.insert("client_secret".into(), Value::String(csec.clone()));
        }
        self.extra.insert("token".into(), Value::Object(token_obj));
    }
}

/// BananaTray 托管的 OAuth 凭证目录。
pub fn oauth_dir() -> PathBuf {
    crate::platform::paths::oauth_accounts_dir()
}

/// 按账号实例生成托管凭证文件名：`{provider}-{slug}.json`（兼容 CPA 命名习惯且无路径遍历）。
pub fn account_filename(provider_id_key: &str, slug: &str) -> String {
    format!("{provider_id_key}-{slug}.json")
}

/// 按 `ProviderId::Account(kind, slug)` 构造默认托管文件路径。
pub fn path_for_id(id: &ProviderId) -> Option<PathBuf> {
    path_for_id_in(&oauth_dir(), id)
}

pub fn path_for_id_in(dir: &Path, id: &ProviderId) -> Option<PathBuf> {
    match id {
        ProviderId::Account(kind, slug) => Some(dir.join(account_filename(kind.id_key(), slug))),
        _ => None,
    }
}

pub fn path_for_account_in(dir: &Path, account: &ProviderAccount) -> Option<PathBuf> {
    let id = account.provider_id()?;
    path_for_id_in(dir, &id)
}

/// 原子写入单账号 CPA JSON（目录 `0700`，文件 `0600`）。
pub fn save_record(path: &Path, record: &CpaOAuthRecord) -> std::io::Result<()> {
    let _guard = OAUTH_FILE_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    save_record_unlocked(path, record)
}

/// 仅当磁盘上的凭证仍等于本次刷新前读取的 `(expected_refresh, expected_access)` 时才写回。
///
/// 防止后台定时刷新在用户重新登录或重新导入 CPA JSON 期间落盘旧 token。
pub fn save_record_if_unchanged(
    path: &Path,
    expected_refresh: Option<&str>,
    expected_access: &str,
    updated: &CpaOAuthRecord,
) -> std::io::Result<SaveIfUnchangedOutcome> {
    let _guard = OAUTH_FILE_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let disk = match load_record(path) {
        Ok(record) => record,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SaveIfUnchangedOutcome::SkippedMissing);
        }
        Err(err) => return Err(err),
    };
    if disk.refresh_token.as_deref() != expected_refresh || disk.access_token != expected_access {
        return Ok(SaveIfUnchangedOutcome::SkippedReplaced);
    }
    save_record_unlocked(path, updated)?;
    Ok(SaveIfUnchangedOutcome::Saved)
}

fn save_record_unlocked(path: &Path, record: &CpaOAuthRecord) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let mut normalized = record.clone();
    normalized.backfill_identity_from_jwt();
    normalized.sync_nested_token_object();
    let content = serde_json::to_string_pretty(&normalized)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    write_private_file_atomically(path, content.as_bytes())
}

/// 读取单账号 CPA JSON；读取失败或解析失败返回错误。
pub fn load_record(path: &Path) -> std::io::Result<CpaOAuthRecord> {
    let content = std::fs::read_to_string(path)?;
    parse_stored_record(&content)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid oauth json"))
}

/// 删除单账号托管文件（文件不存在时视为成功）。
pub fn remove_record(path: &Path) -> std::io::Result<()> {
    let _guard = OAUTH_FILE_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// 启动时按 `settings.provider.accounts` 修剪不再存在的托管 OAuth JSON 文件。
pub fn prune_orphan_files(dir: &Path, accounts: &[ProviderAccount]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let expected: HashSet<String> = accounts
        .iter()
        .filter(|account| matches!(account.source, AuthSource::OAuth))
        .filter_map(|account| {
            let id = account.provider_id()?;
            match id {
                ProviderId::Account(kind, slug) => Some(account_filename(kind.id_key(), &slug)),
                _ => None,
            }
        })
        .collect();

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".json") || expected.contains(name) {
            continue;
        }
        if is_managed_oauth_filename(name) {
            if let Err(err) = std::fs::remove_file(&path) {
                log::warn!(
                    target: "settings",
                    "清理孤儿 OAuth 凭证文件失败 ({name}): {err}"
                );
            }
        }
    }
}

/// 仅修剪符合 `{builtin_kind}-{slug}.json` 命名形态的托管文件，避免误删用户手放的其他文件。
fn is_managed_oauth_filename(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json") else {
        return false;
    };
    ProviderKind::all().iter().any(|kind| {
        let prefix = format!("{}-", kind.id_key());
        stem.strip_prefix(&prefix)
            .is_some_and(crate::models::valid_account_slug)
    })
}

/// 解析用户手动导入的 CPA JSON 文本或文件路径。
///
/// 若 `raw_input` 以 `{` 开头，直接按 JSON 内容解析；否则按文件路径（支持 `~` 或绝对路径）读取后再解析。
pub fn load_cpa_import(
    expected_kind: ProviderKind,
    raw_input: &str,
) -> Result<CpaOAuthRecord, CpaImportError> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err(CpaImportError::InvalidFormat);
    }
    if trimmed.starts_with('{') {
        return parse_cpa_json(expected_kind, trimmed);
    }
    let path = normalize_import_path(trimmed).ok_or(CpaImportError::Unreadable)?;
    let content = std::fs::read_to_string(&path).map_err(|_| CpaImportError::Unreadable)?;
    parse_cpa_json(expected_kind, &content)
}

/// 将 CPA JSON（兼容各家常见变体与原生 CLI 导出形态）规范化为 `CpaOAuthRecord`。
pub fn parse_cpa_json(
    expected_kind: ProviderKind,
    content: &str,
) -> Result<CpaOAuthRecord, CpaImportError> {
    let root: Value = serde_json::from_str(content).map_err(|_| CpaImportError::InvalidFormat)?;
    let obj = root.as_object().ok_or(CpaImportError::InvalidFormat)?;

    if let Some(declared_type) = json_text(&root, "type") {
        if !cpa_type_matches_kind(&declared_type, expected_kind) {
            return Err(CpaImportError::ProviderMismatch);
        }
    }

    let mut record = match expected_kind {
        ProviderKind::Codex => parse_codex_import(&root, obj)?,
        ProviderKind::Claude => parse_claude_import(&root, obj)?,
        ProviderKind::Gemini => parse_gemini_import(&root, obj)?,
        ProviderKind::Grok => parse_grok_import(&root, obj)?,
        _ => return Err(CpaImportError::ProviderMismatch),
    };

    record.provider_type = expected_kind.id_key().to_string();
    record.backfill_identity_from_jwt();
    record.sync_nested_token_object();

    let has_access = !record.access_token.trim().is_empty();
    let has_refresh = record
        .refresh_token
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty());
    if !has_access && !has_refresh {
        return Err(CpaImportError::InvalidFormat);
    }
    Ok(record)
}

fn cpa_type_matches_kind(declared: &str, kind: ProviderKind) -> bool {
    let normalized = declared.trim().to_ascii_lowercase();
    match kind {
        ProviderKind::Codex => normalized == "codex",
        ProviderKind::Claude => normalized == "claude" || normalized == "claude-code",
        ProviderKind::Gemini => normalized == "gemini" || normalized == "gemini-cli",
        ProviderKind::Grok => normalized == "grok",
        _ => false,
    }
}

fn parse_stored_record(content: &str) -> Option<CpaOAuthRecord> {
    let mut record: CpaOAuthRecord = serde_json::from_str(content).ok()?;
    // 若读取到旧嵌套形态（例如 Gemini 的 `token` 对象），补齐顶层字段。
    if record.access_token.is_empty() {
        if let Some(token_obj) = record.extra.get("token") {
            if let Some(at) = json_text(token_obj, "access_token") {
                record.access_token = at;
            }
            if record.refresh_token.is_none() {
                record.refresh_token = json_text(token_obj, "refresh_token");
            }
            if record.expiry.is_none() {
                record.expiry = json_text(token_obj, "expiry");
            }
            if record.expired.is_none() {
                record.expired = record.expiry.clone();
            }
            if record.client_id.is_none() {
                record.client_id = json_text(token_obj, "client_id");
            }
            if record.client_secret.is_none() {
                record.client_secret = json_text(token_obj, "client_secret");
            }
        }
    }
    record.backfill_identity_from_jwt();
    Some(record)
}

fn parse_codex_import(
    root: &Value,
    obj: &serde_json::Map<String, Value>,
) -> Result<CpaOAuthRecord, CpaImportError> {
    // 同时兼容 CPA 扁平 JSON 与原生 ~/.codex/auth.json 的 `tokens` 嵌套结构。
    let mut record = parse_flat_base(root, obj);
    if let Some(tokens) = root.get("tokens") {
        if record.access_token.is_empty() {
            if let Some(at) = json_text(tokens, "access_token") {
                record.access_token = at;
            }
        }
        if record.refresh_token.is_none() {
            record.refresh_token = json_text(tokens, "refresh_token");
        }
        if record.id_token.is_none() {
            record.id_token = json_text(tokens, "id_token");
        }
        if record.account_id.is_none() {
            record.account_id = json_text(tokens, "account_id");
        }
        record.extra.remove("tokens");
    }
    Ok(record)
}

fn parse_claude_import(
    root: &Value,
    obj: &serde_json::Map<String, Value>,
) -> Result<CpaOAuthRecord, CpaImportError> {
    // 兼容 CPA 扁平 JSON 与原生 ~/.claude/.credentials.json 的 `claudeAiOauth` 嵌套结构。
    let mut record = parse_flat_base(root, obj);
    if let Some(oauth) = root.get("claudeAiOauth") {
        if record.access_token.is_empty() {
            if let Some(at) = json_text(oauth, "accessToken") {
                record.access_token = at;
            }
        }
        if record.refresh_token.is_none() {
            record.refresh_token = json_text(oauth, "refreshToken");
        }
        if record.expired.is_none() {
            if let Some(ms) = oauth.get("expiresAt").and_then(Value::as_f64) {
                if ms > 0.0 {
                    record.expired = Some(time_utils::epoch_to_iso8601((ms / 1000.0) as u64));
                }
            }
        }
        record.extra.remove("claudeAiOauth");
    }
    Ok(record)
}

fn parse_gemini_import(
    root: &Value,
    obj: &serde_json::Map<String, Value>,
) -> Result<CpaOAuthRecord, CpaImportError> {
    // 兼容 CPA 扁平 JSON、CPA 嵌套 `token` 结构以及原生 ~/.gemini/oauth_creds.json。
    let mut record = parse_flat_base(root, obj);
    if let Some(token_obj) = root.get("token") {
        if record.access_token.is_empty() {
            if let Some(at) = json_text(token_obj, "access_token") {
                record.access_token = at;
            }
        }
        if record.refresh_token.is_none() {
            record.refresh_token = json_text(token_obj, "refresh_token");
        }
        if record.id_token.is_none() {
            record.id_token = json_text(token_obj, "id_token");
        }
        if record.token_type.is_none() {
            record.token_type = json_text(token_obj, "token_type");
        }
        if record.expiry.is_none() {
            record.expiry = json_text(token_obj, "expiry");
        }
        if record.client_id.is_none() {
            record.client_id = json_text(token_obj, "client_id");
        }
        if record.client_secret.is_none() {
            record.client_secret = json_text(token_obj, "client_secret");
        }
    }
    if record.expiry.is_none() {
        if let Some(ms) = root.get("expiry_date").and_then(Value::as_f64) {
            if ms > 0.0 {
                record.expiry = Some(time_utils::epoch_to_iso8601((ms / 1000.0) as u64));
            }
        }
    }
    if record.expired.is_none() {
        record.expired = record.expiry.clone();
    } else if record.expiry.is_none() {
        record.expiry = record.expired.clone();
    }
    Ok(record)
}

fn parse_grok_import(
    root: &Value,
    obj: &serde_json::Map<String, Value>,
) -> Result<CpaOAuthRecord, CpaImportError> {
    let mut record = parse_flat_base(root, obj);
    // 若用户直接导入原生 `~/.grok/auth.json`（`issuer::id -> session` 映射），自动挑选最新 session。
    if record.access_token.is_empty() && record.refresh_token.is_none() {
        let mut best: Option<(&Value, i64)> = None;
        for session in obj.values() {
            let Some(key) = json_text(session, "key") else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            let expiry = json_text(session, "expires_at")
                .and_then(|ts| time_utils::parse_iso8601_to_epoch(&ts))
                .unwrap_or(0);
            if best.is_none_or(|(_, best_expiry)| expiry >= best_expiry) {
                best = Some((session, expiry));
            }
        }
        if let Some((session, _)) = best {
            record = CpaOAuthRecord {
                provider_type: "grok".into(),
                email: json_text(session, "email"),
                access_token: json_text(session, "key").unwrap_or_default(),
                refresh_token: json_text(session, "refresh_token"),
                expired: json_text(session, "expires_at"),
                oidc_issuer: json_text(session, "oidc_issuer"),
                oidc_client_id: json_text(session, "oidc_client_id"),
                ..Default::default()
            };
        }
    }
    if record.expired.is_none() {
        record.expired = json_text(root, "expires_at");
    }
    Ok(record)
}

fn parse_flat_base(root: &Value, obj: &serde_json::Map<String, Value>) -> CpaOAuthRecord {
    const KNOWN_KEYS: &[&str] = &[
        "type",
        "email",
        "access_token",
        "refresh_token",
        "id_token",
        "account_id",
        "plan_type",
        "project_id",
        "token_type",
        "expired",
        "expiry",
        "expires_at",
        "expiry_date",
        "last_refresh",
        "client_id",
        "client_secret",
        "oidc_issuer",
        "oidc_client_id",
    ];
    let mut extra = BTreeMap::new();
    for (k, v) in obj {
        if !KNOWN_KEYS.contains(&k.as_str()) {
            extra.insert(k.clone(), v.clone());
        }
    }
    let expired = json_text(root, "expired")
        .or_else(|| json_text(root, "expires_at"))
        .or_else(|| json_text(root, "expiry"));
    CpaOAuthRecord {
        provider_type: json_text(root, "type").unwrap_or_default(),
        email: json_text(root, "email"),
        access_token: json_text(root, "access_token").unwrap_or_default(),
        refresh_token: json_text(root, "refresh_token"),
        id_token: json_text(root, "id_token"),
        account_id: json_text(root, "account_id"),
        plan_type: json_text(root, "plan_type"),
        project_id: json_text(root, "project_id"),
        token_type: json_text(root, "token_type"),
        expired,
        expiry: json_text(root, "expiry"),
        last_refresh: json_text(root, "last_refresh"),
        client_id: json_text(root, "client_id"),
        client_secret: json_text(root, "client_secret"),
        oidc_issuer: json_text(root, "oidc_issuer"),
        oidc_client_id: json_text(root, "oidc_client_id"),
        extra,
    }
}

/// 规整用户粘贴的文件路径：剥离 Finder / 终端常带的首尾匹配引号与 `file://` 前缀，并展开 `~`。
fn normalize_import_path(raw: &str) -> Option<PathBuf> {
    let mut s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s = s[1..s.len() - 1].trim();
    }
    let owned;
    let candidate = if let Some(rest) = s.strip_prefix("file://localhost/") {
        owned = format!("/{}", percent_decode_uri_path(rest));
        owned.as_str()
    } else if let Some(rest) = s.strip_prefix("file://") {
        owned = percent_decode_uri_path(rest);
        owned.as_str()
    } else {
        s
    };
    let path = Path::new(candidate);
    if let Ok(relative) = path.strip_prefix("~") {
        Some(dirs::home_dir()?.join(relative))
    } else if path.is_absolute() {
        Some(path.to_path_buf())
    } else {
        None
    }
}

fn percent_decode_uri_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub(crate) fn json_text(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn decode_jwt_payload(token: &str) -> Option<Value> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    let bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_codex_cpa_record_and_preserves_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("codex-work.json");
        let raw = r#"{
            "type": "codex",
            "email": "work@example.com",
            "access_token": "at-codex",
            "refresh_token": "rt-codex",
            "id_token": "id-codex",
            "account_id": "acct-1",
            "expired": "2026-12-31T23:59:59Z",
            "model_aliases": [{"name": "gpt-5", "alias": "fast"}]
        }"#;
        let record = parse_cpa_json(ProviderKind::Codex, raw).unwrap();
        save_record(&path, &record).unwrap();

        let loaded = load_record(&path).unwrap();
        assert_eq!(loaded.provider_type, "codex");
        assert_eq!(loaded.email.as_deref(), Some("work@example.com"));
        assert_eq!(loaded.access_token, "at-codex");
        assert_eq!(loaded.refresh_token.as_deref(), Some("rt-codex"));
        assert_eq!(loaded.account_id.as_deref(), Some("acct-1"));
        assert!(loaded.extra.contains_key("model_aliases"));

        let debug = format!("{loaded:?}");
        assert!(!debug.contains("at-codex"));
        assert!(!debug.contains("rt-codex"));
        assert!(!debug.contains("id-codex"));
    }

    #[test]
    fn rejects_mismatched_cpa_provider_type() {
        let raw = r#"{"type":"claude","access_token":"at","refresh_token":"rt"}"#;
        assert_eq!(
            parse_cpa_json(ProviderKind::Codex, raw),
            Err(CpaImportError::ProviderMismatch)
        );
    }

    #[test]
    fn imports_gemini_nested_cpa_token_and_syncs_on_refresh() {
        let raw = r#"{
            "type": "gemini",
            "email": "dev@gmail.com",
            "project_id": "my-proj",
            "token": {
                "access_token": "ya29.old",
                "refresh_token": "1//rt",
                "token_type": "Bearer",
                "expiry": "2026-01-01T00:00:00Z"
            }
        }"#;
        let mut record = parse_cpa_json(ProviderKind::Gemini, raw).unwrap();
        assert_eq!(record.access_token, "ya29.old");
        assert_eq!(record.refresh_token.as_deref(), Some("1//rt"));
        assert_eq!(record.project_id.as_deref(), Some("my-proj"));

        record.apply_refreshed("ya29.new".into(), None, None, Some(3600), 1_800_000_000);
        assert_eq!(record.access_token, "ya29.new");
        let nested = record.extra.get("token").unwrap();
        assert_eq!(nested["access_token"], "ya29.new");
        assert_eq!(nested["refresh_token"], "1//rt");
    }

    #[test]
    fn imports_native_grok_auth_json_into_cpa_record() {
        let raw = r#"{
            "https://auth.x.ai::abc": {
                "key": "grok-at",
                "refresh_token": "grok-rt",
                "email": "grok@example.com",
                "expires_at": "2026-12-31T23:59:59Z",
                "oidc_issuer": "https://auth.x.ai",
                "oidc_client_id": "client-1"
            }
        }"#;
        let record = parse_cpa_json(ProviderKind::Grok, raw).unwrap();
        assert_eq!(record.provider_type, "grok");
        assert_eq!(record.access_token, "grok-at");
        assert_eq!(record.refresh_token.as_deref(), Some("grok-rt"));
        assert_eq!(record.email.as_deref(), Some("grok@example.com"));
        assert_eq!(record.oidc_client_id.as_deref(), Some("client-1"));
    }

    #[test]
    fn prunes_only_orphaned_managed_oauth_files() {
        let dir = tempfile::tempdir().unwrap();
        let keep_file = dir.path().join("codex-work.json");
        let orphan_file = dir.path().join("claude-old.json");
        let unrelated_file = dir.path().join("notes.json");
        for f in [&keep_file, &orphan_file, &unrelated_file] {
            std::fs::write(f, "{}").unwrap();
        }
        let accounts = vec![ProviderAccount {
            id: "work".into(),
            provider: "codex".into(),
            label: None,
            source: AuthSource::OAuth,
        }];
        prune_orphan_files(dir.path(), &accounts);
        assert!(keep_file.exists());
        assert!(!orphan_file.exists());
        assert!(unrelated_file.exists());
    }

    fn make_jwt(payload: Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(b"{\"alg\":\"none\"}");
        let body = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        let sig = URL_SAFE_NO_PAD.encode(b"sig");
        format!("{header}.{body}.{sig}")
    }

    #[test]
    fn imports_native_claude_codex_and_gemini_formats_without_stale_expiry_aliases() {
        // 1. Claude 原生 .credentials.json (claudeAiOauth)
        let claude_raw = r#"{
            "claudeAiOauth": {
                "accessToken": "sk-ant-at",
                "refreshToken": "sk-ant-rt",
                "expiresAt": 1800000000000
            }
        }"#;
        let claude = parse_cpa_json(ProviderKind::Claude, claude_raw).unwrap();
        assert_eq!(claude.provider_type, "claude");
        assert_eq!(claude.access_token, "sk-ant-at");
        assert_eq!(claude.refresh_token.as_deref(), Some("sk-ant-rt"));
        assert!(claude.expired.is_some());
        assert!(!claude.extra.contains_key("claudeAiOauth"));

        // 2. Codex 原生 auth.json (tokens + JWT id_token 回填身份)
        let jwt = make_jwt(serde_json::json!({
            "email": "codex@example.com",
            "https://api.openai.com/auth": {
                "chatgpt_account_id": "acct-jwt",
                "chatgpt_plan_type": "pro"
            }
        }));
        let codex_raw = serde_json::json!({
            "tokens": {
                "access_token": "codex-at",
                "refresh_token": "codex-rt",
                "id_token": jwt
            },
            "expires_at": "2026-01-01T00:00:00Z"
        })
        .to_string();
        let codex = parse_cpa_json(ProviderKind::Codex, &codex_raw).unwrap();
        assert_eq!(codex.email.as_deref(), Some("codex@example.com"));
        assert_eq!(codex.account_id.as_deref(), Some("acct-jwt"));
        assert_eq!(codex.plan_type.as_deref(), Some("pro"));
        assert!(!codex.extra.contains_key("tokens"));
        assert!(!codex.extra.contains_key("expires_at"));

        // 3. Gemini 原生 oauth_creds.json (expiry_date 毫秒时间戳)
        let gemini_raw = r#"{
            "access_token": "ya29.at",
            "refresh_token": "1//rt",
            "expiry_date": 1800000000000
        }"#;
        let mut gemini = parse_cpa_json(ProviderKind::Gemini, gemini_raw).unwrap();
        assert_eq!(gemini.provider_type, "gemini");
        assert!(gemini.expiry.is_some());
        assert!(!gemini.extra.contains_key("expiry_date"));
        gemini.apply_refreshed("ya29.new".into(), None, None, Some(3600), 1_800_000_000);
        assert!(!gemini.extra.contains_key("expiry_date"));
        assert!(!gemini.extra.contains_key("expires_at"));
    }

    #[test]
    fn load_cpa_import_reads_plain_quoted_and_file_uri_paths() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("my creds");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("codex-work.json");
        std::fs::write(
            &file,
            r#"{"type":"codex","email":"file@example.com","access_token":"at","refresh_token":"rt"}"#,
        )
        .unwrap();

        let plain = file.to_string_lossy().into_owned();
        let single_quoted = format!("'{plain}'");
        let double_quoted = format!("\"{plain}\"");
        let file_uri = format!("file://{}", plain.replace(' ', "%20"));

        for input in [&plain, &single_quoted, &double_quoted, &file_uri] {
            let record = load_cpa_import(ProviderKind::Codex, input).unwrap();
            assert_eq!(record.email.as_deref(), Some("file@example.com"));
            assert_eq!(record.access_token, "at");
        }
    }

    #[test]
    fn save_record_if_unchanged_respects_cas_and_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("codex-work.json");

        let v1 = CpaOAuthRecord {
            provider_type: "codex".into(),
            access_token: "at-1".into(),
            refresh_token: Some("rt-1".into()),
            ..Default::default()
        };
        let v2 = CpaOAuthRecord {
            provider_type: "codex".into(),
            access_token: "at-2".into(),
            refresh_token: Some("rt-2".into()),
            ..Default::default()
        };
        let stale = CpaOAuthRecord {
            provider_type: "codex".into(),
            access_token: "stale".into(),
            refresh_token: Some("stale-rt".into()),
            ..Default::default()
        };

        assert_eq!(
            save_record_if_unchanged(&path, Some("rt-1"), "at-1", &stale).unwrap(),
            SaveIfUnchangedOutcome::SkippedMissing
        );

        save_record(&path, &v1).unwrap();
        assert_eq!(
            save_record_if_unchanged(&path, Some("rt-1"), "at-1", &v2).unwrap(),
            SaveIfUnchangedOutcome::Saved
        );
        assert_eq!(load_record(&path).unwrap().access_token, "at-2");

        // 磁盘已变成 v2，用 v1 指纹回写必须跳过。
        assert_eq!(
            save_record_if_unchanged(&path, Some("rt-1"), "at-1", &stale).unwrap(),
            SaveIfUnchangedOutcome::SkippedReplaced
        );
        assert_eq!(load_record(&path).unwrap().access_token, "at-2");
    }
}
