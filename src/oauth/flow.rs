//! 应用内 OAuth 2.0 PKCE 浏览器登录与托管凭证刷新。
//!
//! 覆盖 Codex / Claude / Gemini / Grok 四个 OAuth Provider：
//! - 绑定本地回环端口（`localhost` 同时监听 IPv4 与 IPv6，避免 macOS 双栈抢占或延误）
//! - 端口就绪并拉起系统浏览器后立即通过回调暴露授权链接（方便用户复制到无痕窗 / 其他浏览器 Profile）
//! - 支持通过 `AtomicBool` 随时取消并立刻释放监听端口
//! - 换回 token 后直接生成与 CPA 兼容的 `CpaOAuthRecord`
//! - 运行期过期或 401/403 时由 BananaTray 独立刷新，返回结构化错误并以 CAS 条件写回，避免旧刷新覆盖新凭证

use super::pkce::PkceSession;
use super::store::{
    json_text, load_record, save_record_if_unchanged, CpaOAuthRecord, SaveIfUnchangedOutcome,
};
use crate::models::ProviderKind;
use crate::providers::common::http_client::{self, HttpError};
use crate::providers::ProviderError;
use crate::utils::time_utils;
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const LOGIN_TIMEOUT: Duration = Duration::from_secs(180);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const STREAM_READ_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CALLBACK_REQUEST_BYTES: usize = 8192;
/// 距离到期不足 5 分钟即触发预刷新。
pub const DEFAULT_REFRESH_SKEW_SECS: i64 = 5 * 60;

// ── Provider 公开 OAuth 常量（与官方 CLI / CPA 一致）────────────────────

pub(crate) const CODEX_CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const CODEX_AUTHORIZE_URL: &str = "https://auth.openai.com/oauth/authorize";
const CODEX_TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
const CODEX_SCOPE: &str = "openid profile email offline_access";

pub(crate) const CLAUDE_CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
const CLAUDE_AUTHORIZE_URL: &str = "https://claude.ai/oauth/authorize";
const CLAUDE_TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";
const CLAUDE_SCOPE: &str =
    "org:create_api_key user:profile user:inference user:sessions:claude_code";

const GEMINI_CLIENT_FILE: &str = "gemini-oauth-client.json";
const GEMINI_AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GEMINI_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GEMINI_USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v2/userinfo";
const GEMINI_SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/userinfo.profile openid";

pub(crate) const GROK_CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
pub(crate) const GROK_DEFAULT_ISSUER: &str = "https://auth.x.ai";
const GROK_AUTHORIZE_URL: &str = "https://auth.x.ai/oauth2/authorize";
const GROK_TOKEN_URL: &str = "https://auth.x.ai/oauth2/token";
const GROK_SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";

/// 应用内 OAuth 浏览器登录流程的错误类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthFlowError {
    UnsupportedProvider,
    GeminiClientConfig,
    PortBusy,
    BrowserOpenFailed,
    Cancelled,
    TimedOut,
    Denied,
    ExchangeFailed,
}

/// 托管 OAuth 凭证加载与刷新时的结构化错误，避免把网络超时误报为会话过期。
#[derive(Debug)]
pub enum OAuthRefreshError {
    /// 托管 OAuth JSON 文件不存在。
    MissingFile(PathBuf),
    /// 托管 OAuth JSON 无法读取或解析失败。
    InvalidFile(String),
    /// 缺少 refresh_token，或上游明确以 400/401/403 拒绝刷新（令牌已失效/撤销）。
    SessionExpired,
    /// 刷新端点 HTTP 错误（超时 / 断网 / 5xx 等），保留真实网络语义。
    Http(anyhow::Error),
    /// 刷新成功但响应体异常。
    InvalidResponse(String),
    /// 刷新后写回托管 JSON 失败。
    PersistFailed(String),
}

impl OAuthRefreshError {
    /// 转换为统一的 `ProviderError` 语义；托管账号过期不附带外部 CLI 重登建议。
    pub fn into_provider_error(self) -> ProviderError {
        match self {
            Self::MissingFile(path) => ProviderError::config_missing(&path.display().to_string()),
            Self::InvalidFile(detail) | Self::InvalidResponse(detail) => {
                ProviderError::parse_failed(&detail)
            }
            Self::SessionExpired => ProviderError::session_expired(None),
            Self::Http(err) => ProviderError::classify(&err),
            Self::PersistFailed(detail) => ProviderError::fetch_failed(&detail),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortPolicy {
    /// 服务端严格校验固定端口（Codex 1455 / Claude 54545）。
    Fixed(u16),
    /// 优先使用指定端口（与 CPA 一致），被占用时回落到系统随机空闲端口。
    PreferredOrEphemeral(u16),
    /// 直接向操作系统申请空闲回环端口（Grok）。
    Ephemeral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenEncoding {
    Form,
    Json,
}

struct OAuthProviderSpec {
    kind: ProviderKind,
    authorize_url: &'static str,
    token_url: String,
    client_id: String,
    client_secret: Option<String>,
    scope: &'static str,
    redirect_host: &'static str,
    callback_path: &'static str,
    port_policy: PortPolicy,
    extra_authorize_params: &'static [(&'static str, &'static str)],
    token_encoding: TokenEncoding,
}

fn gemini_client_path() -> PathBuf {
    crate::platform::paths::app_config_dir().join(GEMINI_CLIENT_FILE)
}

/// CPA 自带的完整凭证优先。缺少字段时只允许同一客户端补全，不能拼接两套凭证。
fn gemini_client(
    record: Option<&CpaOAuthRecord>,
    path: &Path,
) -> Result<(String, String), OAuthFlowError> {
    let id = record
        .and_then(|r| r.client_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let secret = record
        .and_then(|r| r.client_secret.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let (Some(id), Some(secret)) = (id, secret) {
        return Ok((id.to_owned(), secret.to_owned()));
    }

    // 只取 Google 桌面客户端的两个字段，授权和换码端点始终由应用指定。
    let invalid = OAuthFlowError::GeminiClientConfig;
    let data = std::fs::read(path).map_err(|_| invalid)?;
    let config: Value = serde_json::from_slice(&data).map_err(|_| invalid)?;
    let installed = config.get("installed").ok_or(invalid)?;
    let client_id = json_text(installed, "client_id").ok_or(invalid)?;
    let client_secret = json_text(installed, "client_secret").ok_or(invalid)?;
    if id.is_some_and(|value| value != client_id)
        || secret.is_some_and(|value| value != client_secret)
    {
        return Err(invalid);
    }
    Ok((client_id, client_secret))
}

fn provider_spec(
    kind: ProviderKind,
    record: Option<&CpaOAuthRecord>,
    gemini_path: &Path,
) -> Result<OAuthProviderSpec, OAuthFlowError> {
    match kind {
        ProviderKind::Codex => Ok(OAuthProviderSpec {
            kind,
            authorize_url: CODEX_AUTHORIZE_URL,
            token_url: CODEX_TOKEN_URL.into(),
            client_id: CODEX_CLIENT_ID.into(),
            client_secret: None,
            scope: CODEX_SCOPE,
            redirect_host: "localhost",
            callback_path: "/auth/callback",
            port_policy: PortPolicy::Fixed(1455),
            extra_authorize_params: &[
                ("id_token_add_organizations", "true"),
                ("codex_cli_simplified_flow", "true"),
                ("originator", "codex_cli_rs"),
            ],
            token_encoding: TokenEncoding::Form,
        }),
        ProviderKind::Claude => Ok(OAuthProviderSpec {
            kind,
            authorize_url: CLAUDE_AUTHORIZE_URL,
            token_url: CLAUDE_TOKEN_URL.into(),
            client_id: CLAUDE_CLIENT_ID.into(),
            client_secret: None,
            scope: CLAUDE_SCOPE,
            redirect_host: "localhost",
            callback_path: "/callback",
            port_policy: PortPolicy::Fixed(54545),
            extra_authorize_params: &[("code", "true")],
            token_encoding: TokenEncoding::Json,
        }),
        ProviderKind::Gemini => {
            let (client_id, client_secret) = gemini_client(record, gemini_path)?;
            Ok(OAuthProviderSpec {
                kind,
                authorize_url: GEMINI_AUTHORIZE_URL,
                token_url: GEMINI_TOKEN_URL.into(),
                client_id,
                client_secret: Some(client_secret),
                scope: GEMINI_SCOPE,
                redirect_host: "localhost",
                callback_path: "/oauth2callback",
                port_policy: PortPolicy::PreferredOrEphemeral(8085),
                // 强制弹出 Google 账号选择页，避免默认浏览器已登录主号时无法添加第二个账号。
                extra_authorize_params: &[
                    ("access_type", "offline"),
                    ("prompt", "select_account consent"),
                ],
                token_encoding: TokenEncoding::Form,
            })
        }
        ProviderKind::Grok => Ok(OAuthProviderSpec {
            kind,
            authorize_url: GROK_AUTHORIZE_URL,
            token_url: record
                .and_then(|r| r.oidc_issuer.as_deref())
                .map(|issuer| format!("{}/oauth2/token", issuer.trim_end_matches('/')))
                .unwrap_or_else(|| GROK_TOKEN_URL.into()),
            client_id: record
                .and_then(|r| r.oidc_client_id.as_deref())
                .unwrap_or(GROK_CLIENT_ID)
                .into(),
            client_secret: None,
            scope: GROK_SCOPE,
            redirect_host: "127.0.0.1",
            callback_path: "/callback",
            port_policy: PortPolicy::Ephemeral,
            extra_authorize_params: &[],
            token_encoding: TokenEncoding::Form,
        }),
        _ => Err(OAuthFlowError::UnsupportedProvider),
    }
}

/// 执行完整的应用内 OAuth PKCE 登录：绑定回环端口 → 拉起系统浏览器 → 接回调 → 换取 Token。
pub fn run_browser_login(
    kind: ProviderKind,
    cancel: &AtomicBool,
) -> Result<CpaOAuthRecord, OAuthFlowError> {
    run_browser_login_with_hook(kind, cancel, |_| {})
}

/// 同 [`run_browser_login`]，并在回环端口监听就绪、拉起浏览器后立即把授权 URL 交给 `on_auth_url`
/// （供 UI 展示「复制授权链接」以便在无痕窗口或其他浏览器 Profile 登录第二个账号）。
pub fn run_browser_login_with_hook(
    kind: ProviderKind,
    cancel: &AtomicBool,
    on_auth_url: impl FnOnce(&str),
) -> Result<CpaOAuthRecord, OAuthFlowError> {
    let spec = provider_spec(kind, None, &gemini_client_path())?;
    login_with_spec(&spec, cancel, |url| {
        crate::platform::system::open_url(url).map_err(|err| {
            log::warn!(target: "providers", "oauth: failed to open browser for {kind:?}: {err:#}");
            OAuthFlowError::BrowserOpenFailed
        })?;
        on_auth_url(url);
        Ok(())
    })
}

fn login_with_spec(
    spec: &OAuthProviderSpec,
    cancel: &AtomicBool,
    open_browser: impl FnOnce(&str) -> Result<(), OAuthFlowError>,
) -> Result<CpaOAuthRecord, OAuthFlowError> {
    let pkce = PkceSession::generate().map_err(|_| OAuthFlowError::ExchangeFailed)?;
    let (listeners, port) = bind_loopback(spec.port_policy, spec.redirect_host == "localhost")?;
    let redirect_uri = format!(
        "http://{}:{}{}",
        spec.redirect_host, port, spec.callback_path
    );
    let auth_url = build_authorize_url(spec, &redirect_uri, &pkce);

    open_browser(&auth_url)?;

    let code = wait_for_callback(
        &listeners,
        spec.callback_path,
        &pkce.state,
        cancel,
        LOGIN_TIMEOUT,
    )?;

    exchange_code_for_record(spec, &code, &redirect_uri, &pkce)
}

/// 读取托管 OAuth 文件；若已接近过期则刷新并通过 CAS 条件原子写回。
///
/// `force_refresh = true` 用于上游返回 401/403 后的主动强制刷新；此时刷新失败直接返回结构化错误。
/// `force_refresh = false` 时若预刷新遇临时失败且现有 `access_token` 非空，则保留旧 token 继续试请求。
pub fn load_valid_record(
    kind: ProviderKind,
    path: &Path,
    force_refresh: bool,
) -> Result<CpaOAuthRecord, OAuthRefreshError> {
    load_valid_record_with(
        kind,
        path,
        force_refresh,
        time_utils::now_epoch_secs(),
        refresh_record_in_place,
    )
}

fn load_valid_record_with(
    kind: ProviderKind,
    path: &Path,
    force_refresh: bool,
    now_epoch: i64,
    refresher: impl FnOnce(ProviderKind, &mut CpaOAuthRecord, i64) -> Result<(), OAuthRefreshError>,
) -> Result<CpaOAuthRecord, OAuthRefreshError> {
    let mut record = load_record(path).map_err(|err| {
        if err.kind() == ErrorKind::NotFound {
            OAuthRefreshError::MissingFile(path.to_path_buf())
        } else {
            OAuthRefreshError::InvalidFile(format!("read oauth file: {err}"))
        }
    })?;
    let original_refresh = record.refresh_token.clone();
    let original_access = record.access_token.clone();

    if force_refresh {
        refresher(kind, &mut record, now_epoch)?;
        persist_refreshed_cas(path, original_refresh.as_deref(), &original_access, &record)?;
    } else if record.needs_refresh(now_epoch, DEFAULT_REFRESH_SKEW_SECS) {
        match refresher(kind, &mut record, now_epoch) {
            Ok(()) => {
                if let Err(err) = persist_refreshed_cas(
                    path,
                    original_refresh.as_deref(),
                    &original_access,
                    &record,
                ) {
                    log::warn!(
                        target: "providers",
                        "oauth: failed to persist refreshed record for {kind:?}: {err:?}"
                    );
                }
            }
            Err(err) => {
                if record.access_token.trim().is_empty() {
                    return Err(err);
                }
                log::warn!(
                    target: "providers",
                    "oauth: proactive refresh failed for {kind:?} ({err:?}); trying existing token"
                );
            }
        }
    }
    Ok(record)
}

fn persist_refreshed_cas(
    path: &Path,
    original_refresh: Option<&str>,
    original_access: &str,
    updated: &CpaOAuthRecord,
) -> Result<(), OAuthRefreshError> {
    match save_record_if_unchanged(path, original_refresh, original_access, updated) {
        Ok(SaveIfUnchangedOutcome::Saved) => Ok(()),
        Ok(SaveIfUnchangedOutcome::SkippedReplaced) => {
            log::info!(
                target: "providers",
                "oauth: skipping stale refresh writeback because credentials file was replaced"
            );
            Ok(())
        }
        Ok(SaveIfUnchangedOutcome::SkippedMissing) => {
            log::info!(
                target: "providers",
                "oauth: skipping refresh writeback because credentials file was removed"
            );
            Ok(())
        }
        Err(err) => Err(OAuthRefreshError::PersistFailed(format!(
            "save refreshed oauth file: {err}"
        ))),
    }
}

/// 使用 `record.refresh_token` 向对应 Provider 的 OAuth 端点换新 token 并更新 `record`。
///
/// 刷新端点统一从 [`OAuthProviderSpec`] 解析，不额外传硬编码 `scope`，
/// 以兼容不同来源（如旧版 CPA / 官方 CLI）颁发的授权范围。
pub fn refresh_record_in_place(
    kind: ProviderKind,
    record: &mut CpaOAuthRecord,
    now_epoch: i64,
) -> Result<(), OAuthRefreshError> {
    let path = gemini_client_path();
    let spec = provider_spec(kind, Some(record), &path).map_err(|err| match err {
        OAuthFlowError::GeminiClientConfig => OAuthRefreshError::InvalidFile(format!(
            "missing, invalid or mismatched Gemini OAuth client: {}",
            path.display()
        )),
        _ => OAuthRefreshError::InvalidFile("unsupported OAuth provider".into()),
    })?;
    refresh_with_spec(&spec, record, now_epoch)
}

fn refresh_with_spec(
    spec: &OAuthProviderSpec,
    record: &mut CpaOAuthRecord,
    now_epoch: i64,
) -> Result<(), OAuthRefreshError> {
    let refresh_token = record
        .refresh_token
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .ok_or(OAuthRefreshError::SessionExpired)?
        .to_string();

    let client_id = spec.client_id.as_str();
    let response = match spec.token_encoding {
        TokenEncoding::Form => {
            let mut params = vec![
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.as_str()),
                ("client_id", client_id),
            ];
            if let Some(secret) = spec.client_secret.as_deref() {
                params.push(("client_secret", secret));
            }
            let body = form_encode(&params);
            http_client::post_form(&spec.token_url, &[], &body)
        }
        TokenEncoding::Json => {
            // 按 RFC 6749 §6 刷新不传 scope，默认沿用原 token 授权范围，兼容各种 CPA 导入的 Claude token。
            let payload = serde_json::json!({
                "grant_type": "refresh_token",
                "refresh_token": refresh_token,
                "client_id": client_id,
            });
            http_client::post_json(
                &spec.token_url,
                &["Content-Type: application/json"],
                &payload.to_string(),
            )
        }
    };

    let response_body = response.map_err(classify_refresh_http_error)?;
    apply_token_response(spec.kind, record, &response_body, now_epoch)
        .map_err(OAuthRefreshError::InvalidResponse)
}

fn classify_refresh_http_error(err: anyhow::Error) -> OAuthRefreshError {
    if matches!(
        err.downcast_ref::<HttpError>(),
        Some(HttpError::HttpStatus {
            code: 400 | 401 | 403
        })
    ) {
        // OAuth 2.0 刷新端点返回 400 (invalid_grant) / 401 / 403 表示 refresh_token 已失效或被撤销。
        OAuthRefreshError::SessionExpired
    } else {
        OAuthRefreshError::Http(err)
    }
}

struct LoopbackListeners {
    v4: TcpListener,
    v6: Option<TcpListener>,
}

impl LoopbackListeners {
    fn accept_nonblocking(&self) -> Option<TcpStream> {
        if let Ok((stream, _)) = self.v4.accept() {
            return Some(stream);
        }
        if let Some(v6) = &self.v6 {
            if let Ok((stream, _)) = v6.accept() {
                return Some(stream);
            }
        }
        None
    }
}

fn bind_loopback(
    policy: PortPolicy,
    dual_stack_localhost: bool,
) -> Result<(LoopbackListeners, u16), OAuthFlowError> {
    match policy {
        PortPolicy::Fixed(port) => bind_port_pair(port, dual_stack_localhost, true),
        PortPolicy::PreferredOrEphemeral(port) => bind_port_pair(port, dual_stack_localhost, true)
            .or_else(|_| bind_port_pair(0, dual_stack_localhost, false)),
        PortPolicy::Ephemeral => bind_port_pair(0, dual_stack_localhost, false),
    }
}

fn bind_port_pair(
    port: u16,
    dual_stack: bool,
    fail_on_v6_in_use: bool,
) -> Result<(LoopbackListeners, u16), OAuthFlowError> {
    let v4 = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .map_err(|_| OAuthFlowError::PortBusy)?;
    v4.set_nonblocking(true)
        .map_err(|_| OAuthFlowError::PortBusy)?;
    let actual_port = v4
        .local_addr()
        .map_err(|_| OAuthFlowError::PortBusy)?
        .port();

    let v6 = if dual_stack {
        match TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, actual_port))) {
            Ok(listener) => {
                let _ = listener.set_nonblocking(true);
                Some(listener)
            }
            Err(err) if err.kind() == ErrorKind::AddrInUse && fail_on_v6_in_use => {
                return Err(OAuthFlowError::PortBusy);
            }
            Err(_) => None,
        }
    } else {
        None
    };

    Ok((LoopbackListeners { v4, v6 }, actual_port))
}

fn build_authorize_url(spec: &OAuthProviderSpec, redirect_uri: &str, pkce: &PkceSession) -> String {
    let mut params: Vec<(&str, &str)> = vec![
        ("response_type", "code"),
        ("client_id", spec.client_id.as_str()),
        ("redirect_uri", redirect_uri),
        ("scope", spec.scope),
        ("code_challenge", &pkce.code_challenge),
        ("code_challenge_method", "S256"),
        ("state", &pkce.state),
    ];
    params.extend_from_slice(spec.extra_authorize_params);
    format!("{}?{}", spec.authorize_url, form_encode(&params))
}

fn wait_for_callback(
    listeners: &LoopbackListeners,
    expected_path: &str,
    expected_state: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<String, OAuthFlowError> {
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(OAuthFlowError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(OAuthFlowError::TimedOut);
        }
        if let Some(mut stream) = listeners.accept_nonblocking() {
            if let Some(outcome) =
                handle_callback_connection(&mut stream, expected_path, expected_state)
            {
                return outcome;
            }
        } else {
            std::thread::sleep(POLL_INTERVAL);
        }
    }
}

fn handle_callback_connection(
    stream: &mut TcpStream,
    expected_path: &str,
    expected_state: &str,
) -> Option<Result<String, OAuthFlowError>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(STREAM_READ_TIMEOUT));
    let mut buf = [0u8; MAX_CALLBACK_REQUEST_BYTES];
    let n = stream.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let request = String::from_utf8_lossy(&buf[..n]);
    let request_line = request.lines().next()?;
    let target = request_line.split_whitespace().nth(1)?;

    match parse_callback_target(target, expected_path, expected_state) {
        CallbackParse::Ignore => {
            write_http_response(stream, "404 Not Found", "Not found");
            None
        }
        CallbackParse::StateMismatch => {
            write_http_response(stream, "400 Bad Request", "Invalid OAuth state.");
            None
        }
        CallbackParse::Denied => {
            write_http_response(
                stream,
                "200 OK",
                "<!doctype html><html><body style='font-family:system-ui;padding:32px'><h2>Sign-in cancelled</h2><p>You can close this tab and return to BananaTray.</p></body></html>",
            );
            Some(Err(OAuthFlowError::Denied))
        }
        CallbackParse::Code(code) => {
            write_http_response(
                stream,
                "200 OK",
                "<!doctype html><html><body style='font-family:system-ui;padding:32px'><h2>Sign-in complete</h2><p>You can close this tab and return to BananaTray.</p></body></html>",
            );
            Some(Ok(code))
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum CallbackParse {
    Ignore,
    StateMismatch,
    Denied,
    Code(String),
}

fn parse_callback_target(target: &str, expected_path: &str, expected_state: &str) -> CallbackParse {
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    if path != expected_path {
        return CallbackParse::Ignore;
    }

    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut error: Option<String> = None;
    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode(raw_k);
        let value = percent_decode(raw_v);
        match key.as_str() {
            "code" => code = Some(value),
            "state" => state = Some(value),
            "error" => error = Some(value),
            _ => {}
        }
    }

    if state.as_deref() != Some(expected_state) {
        return CallbackParse::StateMismatch;
    }
    if error.is_some() {
        return CallbackParse::Denied;
    }
    match code.filter(|c| !c.trim().is_empty()) {
        Some(raw) => {
            // 部分 Claude OAuth 回调会在 code 后拼 `#state`，剥离片段保留纯授权码。
            let clean = raw.split('#').next().unwrap_or(&raw).trim().to_string();
            if clean.is_empty() {
                CallbackParse::Denied
            } else {
                CallbackParse::Code(clean)
            }
        }
        None => CallbackParse::Denied,
    }
}

fn write_http_response(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn exchange_code_for_record(
    spec: &OAuthProviderSpec,
    code: &str,
    redirect_uri: &str,
    pkce: &PkceSession,
) -> Result<CpaOAuthRecord, OAuthFlowError> {
    let response_body = match spec.token_encoding {
        TokenEncoding::Form => {
            let mut params = vec![
                ("grant_type", "authorization_code"),
                ("client_id", spec.client_id.as_str()),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("code_verifier", &pkce.code_verifier),
            ];
            if let Some(secret) = spec.client_secret.as_deref() {
                params.push(("client_secret", secret));
            }
            let body = form_encode(&params);
            http_client::post_form(&spec.token_url, &[], &body)
        }
        TokenEncoding::Json => {
            let payload = serde_json::json!({
                "grant_type": "authorization_code",
                "client_id": spec.client_id,
                "code": code,
                "redirect_uri": redirect_uri,
                "code_verifier": pkce.code_verifier,
                "state": pkce.state,
            });
            http_client::post_json(
                &spec.token_url,
                &["Content-Type: application/json"],
                &payload.to_string(),
            )
        }
    }
    .map_err(|err| {
        log::warn!(target: "providers", "oauth code exchange failed for {:?}: {err}", spec.kind);
        OAuthFlowError::ExchangeFailed
    })?;

    let mut record = CpaOAuthRecord {
        provider_type: spec.kind.id_key().to_string(),
        token_type: Some("Bearer".to_string()),
        ..Default::default()
    };
    if spec.kind == ProviderKind::Gemini {
        record.client_id = Some(spec.client_id.clone());
        record.client_secret = spec.client_secret.clone();
    } else if spec.kind == ProviderKind::Grok {
        record.oidc_issuer = Some(GROK_DEFAULT_ISSUER.to_string());
        record.oidc_client_id = Some(GROK_CLIENT_ID.to_string());
    }

    apply_token_response(
        spec.kind,
        &mut record,
        &response_body,
        time_utils::now_epoch_secs(),
    )
    .map_err(|err| {
        log::warn!(target: "providers", "oauth token parse failed for {:?}: {err}", spec.kind);
        OAuthFlowError::ExchangeFailed
    })?;

    // Gemini 登录若未返回 id_token，顺手查一次 userinfo 补齐邮箱用于展示名。
    if spec.kind == ProviderKind::Gemini && record.email.is_none() {
        record.email = fetch_google_email(&record.access_token);
    }

    Ok(record)
}

fn apply_token_response(
    kind: ProviderKind,
    record: &mut CpaOAuthRecord,
    body: &str,
    now_epoch: i64,
) -> Result<(), String> {
    let resp: Value = serde_json::from_str(body).map_err(|_| "invalid token json".to_string())?;
    let access_token =
        json_text(&resp, "access_token").ok_or_else(|| "missing access_token".to_string())?;
    let refresh_token = json_text(&resp, "refresh_token");
    let id_token = json_text(&resp, "id_token");
    let expires_in = resp
        .get("expires_in")
        .and_then(Value::as_i64)
        .filter(|secs| *secs > 0)
        .or(match kind {
            ProviderKind::Grok => Some(1800),
            ProviderKind::Gemini => Some(3600),
            _ => None,
        });
    if record.email.is_none() {
        record.email = resp
            .get("account")
            .and_then(|acc| json_text(acc, "email_address"))
            .or_else(|| json_text(&resp, "email"));
    }
    record.apply_refreshed(access_token, refresh_token, id_token, expires_in, now_epoch);
    Ok(())
}

fn fetch_google_email(access_token: &str) -> Option<String> {
    let auth = format!("Authorization: Bearer {access_token}");
    let body = http_client::get(GEMINI_USERINFO_URL, &[&auth, "Accept: application/json"]).ok()?;
    let resp: Value = serde_json::from_str(&body).ok()?;
    json_text(&resp, "email")
}

pub(crate) fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth::store::save_record;

    const DESKTOP_CLIENT: &str = r#"{"installed":{"client_id":"desktop-test","client_secret":"test+only&value","token_uri":"https://ignored.invalid"}}"#;

    #[test]
    fn gemini_rejects_missing_invalid_and_mismatched_client_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(GEMINI_CLIENT_FILE);
        let invalid = Err(OAuthFlowError::GeminiClientConfig);
        assert_eq!(gemini_client(None, &path), invalid);
        for body in [
            "invalid",
            r#"{"web":{"client_id":"test","client_secret":"example"}}"#,
            r#"{"installed":{"client_id":"test","client_secret":"  "}}"#,
            r#"{"installed":{"client_secret":"example"}}"#,
        ] {
            std::fs::write(&path, body).unwrap();
            assert_eq!(gemini_client(None, &path), invalid);
        }
        std::fs::write(&path, DESKTOP_CLIENT).unwrap();
        let mut record = CpaOAuthRecord::default();
        let expected = gemini_client(None, &path).unwrap();
        assert_eq!(gemini_client(Some(&record), &path).unwrap(), expected);
        record.client_id = Some(expected.0.clone());
        assert_eq!(gemini_client(Some(&record), &path).unwrap(), expected);
        record.client_id = Some("another-client".into());
        assert_eq!(gemini_client(Some(&record), &path), invalid);
        record.client_id = None;
        record.client_secret = Some("another-value".into());
        assert_eq!(gemini_client(Some(&record), &path), invalid);
    }

    #[test]
    fn gemini_browser_callback_exchange_and_cpa_refresh_use_same_client() {
        use crate::providers::common::http_client::TestServer;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(GEMINI_CLIENT_FILE);
        std::fs::write(&path, DESKTOP_CLIENT).unwrap();
        let kind = ProviderKind::Gemini;
        let mut spec = provider_spec(kind, None, &path).unwrap();
        assert_eq!(spec.token_url, GEMINI_TOKEN_URL);
        let exchange = TestServer::responding(
            200,
            r#"{"access_token":"first","refresh_token":"refresh","email":"dev@example.org","expires_in":3600}"#,
        );
        spec.token_url.clone_from(&exchange.url);
        spec.port_policy = PortPolicy::Ephemeral;
        let secret = spec.client_secret.as_deref().unwrap();
        let mut redirect = String::new();
        let record = login_with_spec(&spec, &AtomicBool::new(false), |url| {
            assert!(url.contains("client_id=desktop-test"));
            assert!(!url.contains("client_secret") && !url.contains(&percent_encode(secret)));
            assert!(url.contains("code_challenge_method=S256"));
            let param = |name: &str| {
                url.split_once('?')
                    .unwrap()
                    .1
                    .split('&')
                    .filter_map(|pair| pair.split_once('='))
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| percent_decode(v))
                    .unwrap()
            };
            redirect = param("redirect_uri");
            let port: u16 = redirect
                .strip_prefix("http://localhost:")
                .unwrap()
                .strip_suffix("/oauth2callback")
                .unwrap()
                .parse()
                .unwrap();
            let mut browser = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            write!(
                browser,
                "GET /oauth2callback?code=test-code&state={} HTTP/1.1\r\nHost: localhost\r\n\r\n",
                param("state")
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
        let request = exchange.take_request();
        assert!(request.contains("grant_type=authorization_code"));
        assert!(request.contains("code=test-code"));
        assert!(request.contains("code_verifier="));
        assert!(request.contains(&form_encode(&[("redirect_uri", &redirect)])));
        let client_param = form_encode(&[("client_secret", secret)]);
        assert!(request.contains("client_id=desktop-test") && request.contains(&client_param));
        assert_eq!(record.access_token, "first");
        assert_eq!(record.client_id.as_deref(), Some("desktop-test"));
        assert_eq!(record.client_secret.as_deref(), Some(secret));

        // 模拟另一台没有客户端配置的机器导入该 CPA 文件。
        let saved = dir.path().join("gemini-test.json");
        save_record(&saved, &record).unwrap();
        let mut imported = crate::oauth::load_cpa_import(kind, saved.to_str().unwrap()).unwrap();
        let mut refresh_spec =
            provider_spec(kind, Some(&imported), &dir.path().join("missing")).unwrap();
        let refresh = TestServer::responding(200, r#"{"access_token":"second","expires_in":3600}"#);
        refresh_spec.token_url.clone_from(&refresh.url);
        refresh_with_spec(&refresh_spec, &mut imported, 1_800_000_000).unwrap();
        let request = refresh.take_request();
        assert!(request.contains("grant_type=refresh_token"));
        assert!(request.contains("refresh_token=refresh"));
        assert!(request.contains("client_id=desktop-test") && request.contains(&client_param));
        assert_eq!(imported.access_token, "second");
        assert_eq!(imported.refresh_token.as_deref(), Some("refresh"));
    }

    #[test]
    fn builds_expected_authorize_urls_for_all_four_oauth_providers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(GEMINI_CLIENT_FILE);
        std::fs::write(&path, DESKTOP_CLIENT).unwrap();
        let pkce = PkceSession {
            code_verifier: "verifier-123".into(),
            code_challenge: "challenge-456".into(),
            state: "state-789".into(),
        };

        let codex = provider_spec(ProviderKind::Codex, None, &path).unwrap();
        let codex_url = build_authorize_url(&codex, "http://localhost:1455/auth/callback", &pkce);
        assert!(codex_url.starts_with("https://auth.openai.com/oauth/authorize?"));
        assert!(codex_url.contains("client_id=app_EMoamEEZ73f0CkXaXp7hrann"));
        assert!(codex_url.contains("codex_cli_simplified_flow=true"));
        assert!(codex_url.contains("code_challenge=challenge-456"));

        let claude = provider_spec(ProviderKind::Claude, None, &path).unwrap();
        let claude_url = build_authorize_url(&claude, "http://localhost:54545/callback", &pkce);
        assert!(claude_url.starts_with("https://claude.ai/oauth/authorize?"));
        assert!(claude_url.contains("code=true"));
        assert!(claude_url.contains("client_id=9d1c250a-e61b-44d9-88ed-5944d1962f5e"));

        let gemini = provider_spec(ProviderKind::Gemini, None, &path).unwrap();
        let gemini_url =
            build_authorize_url(&gemini, "http://localhost:8085/oauth2callback", &pkce);
        assert!(gemini_url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(gemini_url.contains("access_type=offline"));
        assert!(gemini_url.contains("prompt=select_account%20consent"));

        let grok = provider_spec(ProviderKind::Grok, None, &path).unwrap();
        let grok_url = build_authorize_url(&grok, "http://127.0.0.1:50000/callback", &pkce);
        assert!(grok_url.starts_with("https://auth.x.ai/oauth2/authorize?"));
        assert!(grok_url.contains("client_id=b1a00492-073a-47ea-816f-4c329264a828"));
    }

    #[test]
    fn callback_parser_validates_path_state_and_strips_claude_fragment() {
        assert_eq!(
            parse_callback_target("/favicon.ico", "/callback", "st"),
            CallbackParse::Ignore
        );
        assert_eq!(
            parse_callback_target("/callback?code=abc&state=wrong", "/callback", "st"),
            CallbackParse::StateMismatch
        );
        assert_eq!(
            parse_callback_target("/callback?error=access_denied&state=st", "/callback", "st"),
            CallbackParse::Denied
        );
        assert_eq!(
            parse_callback_target("/callback?code=abc%23st&state=st", "/callback", "st"),
            CallbackParse::Code("abc".into())
        );
    }

    #[test]
    fn apply_token_response_parses_claude_account_email_and_expiry() {
        let mut record = CpaOAuthRecord {
            provider_type: "claude".into(),
            ..Default::default()
        };
        let body = r#"{
            "access_token": "sk-ant-oat01-new",
            "refresh_token": "sk-ant-ort01-new",
            "expires_in": 3600,
            "account": { "email_address": "dev@anthropic.example" }
        }"#;
        apply_token_response(ProviderKind::Claude, &mut record, body, 1_800_000_000).unwrap();
        assert_eq!(record.access_token, "sk-ant-oat01-new");
        assert_eq!(record.refresh_token.as_deref(), Some("sk-ant-ort01-new"));
        assert_eq!(record.email.as_deref(), Some("dev@anthropic.example"));
        assert!(record.expired.is_some());
    }

    #[test]
    fn refresh_http_errors_distinguish_session_expired_from_transient_network() {
        let err_400 = classify_refresh_http_error(HttpError::HttpStatus { code: 400 }.into());
        assert!(matches!(
            err_400.into_provider_error(),
            ProviderError::SessionExpired { advice: None }
        ));

        let err_timeout = classify_refresh_http_error(HttpError::Timeout.into());
        assert!(matches!(
            err_timeout.into_provider_error(),
            ProviderError::Timeout
        ));

        let err_net = classify_refresh_http_error(HttpError::Transport("dns failed".into()).into());
        assert!(matches!(
            err_net.into_provider_error(),
            ProviderError::NetworkFailed { .. }
        ));

        let err_503 = classify_refresh_http_error(HttpError::HttpStatus { code: 503 }.into());
        assert!(matches!(
            err_503.into_provider_error(),
            ProviderError::FetchFailed { .. }
        ));
    }

    #[test]
    fn stale_refresh_does_not_overwrite_newly_reauthenticated_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("codex-work.json");
        let old = CpaOAuthRecord {
            provider_type: "codex".into(),
            access_token: "old-at".into(),
            refresh_token: Some("old-rt".into()),
            expired: Some("2020-01-01T00:00:00Z".into()),
            ..Default::default()
        };
        save_record(&path, &old).unwrap();

        let refreshed = load_valid_record_with(
            ProviderKind::Codex,
            &path,
            true,
            1_800_000_000,
            |_, record, now| {
                // 模拟用户在后台刷新请求尚未返回时重新登录写入了新凭证。
                let newer = CpaOAuthRecord {
                    provider_type: "codex".into(),
                    access_token: "brand-new-at".into(),
                    refresh_token: Some("brand-new-rt".into()),
                    ..Default::default()
                };
                save_record(&path, &newer).unwrap();

                record.apply_refreshed(
                    "stale-refreshed-at".into(),
                    Some("stale-refreshed-rt".into()),
                    None,
                    Some(3600),
                    now,
                );
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(refreshed.access_token, "stale-refreshed-at");

        // 磁盘上必须保留用户刚写入的新凭证，不能被迟到的旧刷新回写覆盖。
        let on_disk = load_record(&path).unwrap();
        assert_eq!(on_disk.access_token, "brand-new-at");
        assert_eq!(on_disk.refresh_token.as_deref(), Some("brand-new-rt"));
    }

    #[test]
    fn load_valid_record_reports_missing_file_as_config_missing_and_preserves_timeout_on_force() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.json");
        let err = load_valid_record_with(
            ProviderKind::Codex,
            &missing,
            false,
            1_800_000_000,
            |_, _, _| unreachable!(),
        )
        .unwrap_err();
        assert!(matches!(
            err.into_provider_error(),
            ProviderError::ConfigMissing { .. }
        ));

        let path = dir.path().join("claude-work.json");
        let expired = CpaOAuthRecord {
            provider_type: "claude".into(),
            access_token: "at".into(),
            refresh_token: Some("rt".into()),
            expired: Some("2020-01-01T00:00:00Z".into()),
            ..Default::default()
        };
        save_record(&path, &expired).unwrap();

        // 预刷新遇到网络超时时保留旧 token 继续试请求，不提前判死刑。
        let kept = load_valid_record_with(
            ProviderKind::Claude,
            &path,
            false,
            1_800_000_000,
            |_, _, _| Err(OAuthRefreshError::Http(HttpError::Timeout.into())),
        )
        .unwrap();
        assert_eq!(kept.access_token, "at");

        // 强制刷新遇到网络超时时返回 Timeout，而不是误报 SessionExpired。
        let err = load_valid_record_with(
            ProviderKind::Claude,
            &path,
            true,
            1_800_000_000,
            |_, _, _| Err(OAuthRefreshError::Http(HttpError::Timeout.into())),
        )
        .unwrap_err();
        assert!(matches!(err.into_provider_error(), ProviderError::Timeout));
    }
}
