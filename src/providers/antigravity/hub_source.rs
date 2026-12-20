//! 新版 Antigravity 本地 Hub Daemon 数据源。
//!
//! Antigravity v2.42+（standalone hub 架构）会在 `~/.gemini/antigravity/daemon/hub_<port>.json`
//! 写入运行中的 `language_server` 发现信息（PID、本地端口与 CSRF token）。
//! 直接请求其本地 Connect RPC `RetrieveUserQuotaSummary` 即可在数百毫秒内拿到与
//! `agy usage` 一致的实时配额，并顺带 best-effort 调用 `GetUserStatus` 补充账号邮箱与套餐，
//! 不依赖 macOS Keychain，也不会触发远端 429 限流。

use super::quota_summary::{
    build_refresh_data, log_quota_groups, AccountProfile, QuotaSummaryResponse,
    LOCAL_API_SOURCE_LABEL,
};
use crate::models::RefreshData;
use crate::providers::common::MAX_EXTERNAL_PAYLOAD_BYTES;
use crate::providers::ProviderError;
use anyhow::{Context, Result};
use log::{debug, info};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use ureq::Agent;

const HUB_QUOTA_RPC_PATH: &str =
    "exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary";
const HUB_USER_STATUS_RPC_PATH: &str = "exa.language_server_pb.LanguageServerService/GetUserStatus";
/// 健康本地 hub 实测耗时 ~0.3–0.6s；单次请求上限 5s 既留足 `forceRefresh` 的网络余量，
/// 又不至于在本地服务卡死时长期阻塞。
const HUB_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// 本地 `GetUserStatus` 走内存缓存，实测仅 ~4ms；单独设短超时作为 best-effort 辅助请求。
const HUB_USER_STATUS_TIMEOUT: Duration = Duration::from_secs(2);
/// 整个 hub 探测阶段的总预算（含多候选/双端口与账号查询）。
/// 配合 `cli_source` 的 20s 预算，确保 `hub + cli` 合计不超过刷新调度器的 30s 上限。
const HUB_TOTAL_BUDGET: Duration = Duration::from_secs(8);
const HUB_QUOTA_REQUEST_BODY: &str = r#"{"forceRefresh":true}"#;
const HUB_USER_STATUS_REQUEST_BODY: &str = "{}";
const MAX_DISCOVERY_FILE_BYTES: u64 = 64 * 1024;

fn build_agent(timeout: Duration, allow_insecure_tls: bool) -> Agent {
    let mut builder = ureq::config::Config::builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(timeout));
    if allow_insecure_tls {
        let tls = ureq::tls::TlsConfig::builder()
            .disable_verification(true)
            .build();
        builder = builder.tls_config(tls);
    }
    Agent::new_with_config(builder.build())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubDiscovery {
    pid: u32,
    #[serde(default)]
    http_port: u16,
    #[serde(default)]
    https_port: u16,
    #[serde(default)]
    csrf_token: Option<String>,
    #[serde(default)]
    subclient_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HubCandidate {
    pid: u32,
    http_port: u16,
    https_port: u16,
    csrf_token: String,
    is_primary_hub: bool,
    mtime: SystemTime,
    file_name: String,
}

#[derive(Debug, Deserialize)]
struct HubQuotaSummaryEnvelope {
    #[serde(default)]
    response: Option<QuotaSummaryResponse>,
    #[serde(flatten)]
    direct: QuotaSummaryResponse,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubUserStatusEnvelope {
    #[serde(default)]
    user_status: Option<HubUserStatus>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubUserStatus {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    user_tier: Option<HubUserTier>,
    #[serde(default)]
    plan_status: Option<HubPlanStatus>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubUserTier {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubPlanStatus {
    #[serde(default)]
    plan_info: Option<HubPlanInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HubPlanInfo {
    #[serde(default)]
    plan_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HubEndpoint {
    base_url: String,
    allow_insecure_tls: bool,
}

impl HubEndpoint {
    fn url(&self, rpc_path: &str) -> String {
        format!("{}/{}", self.base_url, rpc_path)
    }
}

/// 本地 Hub RPC 的失败分类：用于决定是否值得再试同一进程的另一个端口。
#[derive(Debug)]
enum HubRpcError {
    /// 传输层失败（连接拒绝 / TLS 握手失败 / 超时）：可尝试同一进程的备用端口。
    Transport(ProviderError),
    /// 进程已返回明确 HTTP 状态码：同一进程换端口结果相同，应直接跳下一个候选 hub。
    HttpStatus(u16),
}

impl HubRpcError {
    fn into_provider_error(self) -> ProviderError {
        match self {
            Self::Transport(err) => err,
            Self::HttpStatus(code) => map_hub_http_status(code),
        }
    }
}

fn map_hub_http_status(status: u16) -> ProviderError {
    match status {
        401 | 403 => ProviderError::auth_required(None),
        _ => ProviderError::fetch_failed(&format!("Antigravity hub returned status {status}")),
    }
}

/// 快速检查本机是否存在至少一个存活的 Antigravity Hub Daemon（纯本地检查，不发网络请求）。
pub(super) fn is_available() -> bool {
    let Some(dir) = daemon_dir() else {
        return false;
    };
    !discover_live_hubs(&dir, is_pid_alive).is_empty()
}

/// 尝试从存活的本地 Antigravity Hub Daemon 获取实时配额。
pub(super) fn fetch_refresh_data() -> Result<RefreshData> {
    let dir = daemon_dir().ok_or_else(|| {
        ProviderError::unavailable("cannot determine home directory for Antigravity hub daemon")
    })?;
    let hubs = discover_live_hubs(&dir, is_pid_alive);
    fetch_refresh_data_from_candidates(
        &hubs,
        Instant::now() + HUB_TOTAL_BUDGET,
        Instant::now,
        post_hub_rpc,
    )
}

fn daemon_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".gemini").join("antigravity").join("daemon"))
}

fn discover_live_hubs(dir: &Path, pid_alive: impl Fn(u32) -> bool) -> Vec<HubCandidate> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !is_hub_discovery_file(file_name) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > MAX_DISCOVERY_FILE_BYTES {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(discovery) = serde_json::from_str::<HubDiscovery>(&content) else {
            debug!(
                target: "providers",
                "antigravity hub: ignoring malformed discovery file {}",
                file_name
            );
            continue;
        };
        let Some(csrf_token) = discovery.csrf_token.filter(|token| !token.is_empty()) else {
            continue;
        };
        if discovery.http_port == 0 && discovery.https_port == 0 {
            continue;
        }
        if !pid_alive(discovery.pid) {
            continue;
        }

        let mtime = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let is_primary_hub = discovery
            .subclient_type
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("hub"));

        candidates.push(HubCandidate {
            pid: discovery.pid,
            http_port: discovery.http_port,
            https_port: discovery.https_port,
            csrf_token,
            is_primary_hub,
            mtime,
            file_name: file_name.to_string(),
        });
    }

    // Antigravity.app 主 hub（subclientType == "hub"）优先，同级按最新 mtime 降序。
    candidates.sort_by(|a, b| {
        b.is_primary_hub
            .cmp(&a.is_primary_hub)
            .then_with(|| b.mtime.cmp(&a.mtime))
            .then_with(|| a.file_name.cmp(&b.file_name))
    });
    candidates
}

fn is_hub_discovery_file(file_name: &str) -> bool {
    file_name.starts_with("hub_") && file_name.ends_with(".json")
}

fn build_hub_endpoints(candidate: &HubCandidate) -> Vec<HubEndpoint> {
    let mut endpoints = Vec::new();
    if candidate.http_port > 0 {
        endpoints.push(HubEndpoint {
            base_url: format!("http://127.0.0.1:{}", candidate.http_port),
            allow_insecure_tls: false,
        });
    }
    if candidate.https_port > 0 {
        endpoints.push(HubEndpoint {
            base_url: format!("https://127.0.0.1:{}", candidate.https_port),
            allow_insecure_tls: true,
        });
    }
    endpoints
}

fn fetch_refresh_data_from_candidates(
    candidates: &[HubCandidate],
    deadline: Instant,
    mut now: impl FnMut() -> Instant,
    mut post: impl FnMut(
        &HubEndpoint,
        &str,
        &str,
        &str,
        Duration,
    ) -> std::result::Result<String, HubRpcError>,
) -> Result<RefreshData> {
    if candidates.is_empty() {
        return Err(ProviderError::unavailable("Antigravity hub daemon not running").into());
    }

    let mut auth_err: Option<ProviderError> = None;
    let mut last_err: Option<anyhow::Error> = None;

    for candidate in candidates {
        let remaining = deadline.saturating_duration_since(now());
        if remaining.is_zero() {
            debug!(
                target: "providers",
                "antigravity hub: total discovery budget {:?} exhausted, stopping",
                HUB_TOTAL_BUDGET
            );
            last_err.get_or_insert_with(|| ProviderError::Timeout.into());
            break;
        }

        info!(
            target: "providers",
            "antigravity: fetching quota summary from local hub (pid={})",
            candidate.pid
        );

        for endpoint in build_hub_endpoints(candidate) {
            let remaining = deadline.saturating_duration_since(now());
            if remaining.is_zero() {
                last_err.get_or_insert_with(|| ProviderError::Timeout.into());
                break;
            }
            let timeout = HUB_REQUEST_TIMEOUT.min(remaining);

            match post(
                &endpoint,
                HUB_QUOTA_RPC_PATH,
                HUB_QUOTA_REQUEST_BODY,
                &candidate.csrf_token,
                timeout,
            ) {
                Ok(body) => match parse_hub_quota_summary(&body) {
                    Ok(summary) => {
                        let account = fetch_hub_account_profile(
                            &endpoint,
                            &candidate.csrf_token,
                            candidate.pid,
                            deadline,
                            &mut now,
                            &mut post,
                        );
                        return build_refresh_data(summary, LOCAL_API_SOURCE_LABEL, account);
                    }
                    Err(err) => {
                        debug!(
                            target: "providers",
                            "antigravity hub response invalid (pid={}): {}",
                            candidate.pid,
                            err
                        );
                        last_err = Some(err);
                        // 已经从该进程拿到完整 HTTP 200 响应，换它的另一端口没有意义。
                        break;
                    }
                },
                Err(rpc_err) => {
                    let received_http_status = matches!(rpc_err, HubRpcError::HttpStatus(_));
                    let provider_err = rpc_err.into_provider_error();
                    debug!(
                        target: "providers",
                        "antigravity hub request failed (pid={}, endpoint={}): {}",
                        candidate.pid,
                        endpoint.base_url,
                        provider_err
                    );
                    if matches!(
                        provider_err,
                        ProviderError::AuthRequired { .. } | ProviderError::SessionExpired { .. }
                    ) && auth_err.is_none()
                    {
                        auth_err = Some(provider_err.clone());
                    }
                    last_err = Some(provider_err.into());
                    if received_http_status {
                        // 同进程已明确返回 HTTP 状态码，跳过该进程的备用端口。
                        break;
                    }
                }
            }
        }
    }

    if let Some(err) = auth_err {
        return Err(err.into());
    }

    Err(last_err.unwrap_or_else(|| {
        ProviderError::fetch_failed("Antigravity hub daemon request failed").into()
    }))
}

fn fetch_hub_account_profile(
    endpoint: &HubEndpoint,
    csrf_token: &str,
    pid: u32,
    deadline: Instant,
    now: &mut impl FnMut() -> Instant,
    post: &mut impl FnMut(
        &HubEndpoint,
        &str,
        &str,
        &str,
        Duration,
    ) -> std::result::Result<String, HubRpcError>,
) -> AccountProfile {
    let remaining = deadline.saturating_duration_since(now());
    if remaining.is_zero() {
        return AccountProfile::default();
    }

    let timeout = HUB_USER_STATUS_TIMEOUT.min(remaining);
    match post(
        endpoint,
        HUB_USER_STATUS_RPC_PATH,
        HUB_USER_STATUS_REQUEST_BODY,
        csrf_token,
        timeout,
    ) {
        Ok(body) => parse_hub_user_status(&body),
        Err(err) => {
            debug!(
                target: "providers",
                "antigravity hub GetUserStatus failed (pid={}): {}",
                pid,
                err.into_provider_error()
            );
            AccountProfile::default()
        }
    }
}

fn parse_hub_quota_summary(body: &str) -> Result<QuotaSummaryResponse> {
    let envelope: HubQuotaSummaryEnvelope =
        serde_json::from_str(body).with_context(|| "Failed to parse Antigravity hub response")?;
    let response = envelope.response.unwrap_or(envelope.direct);
    log_quota_groups("hub", &response);
    Ok(response)
}

/// 从 `GetUserStatus` 响应中提取账号邮箱与套餐名（`userTier.name` 优先，缺失时回退 `planStatus.planInfo.planName`）。
fn parse_hub_user_status(body: &str) -> AccountProfile {
    let Ok(envelope) = serde_json::from_str::<HubUserStatusEnvelope>(body) else {
        debug!(
            target: "providers",
            "antigravity hub: failed to parse GetUserStatus JSON"
        );
        return AccountProfile::default();
    };
    let Some(status) = envelope.user_status else {
        return AccountProfile::default();
    };

    let email = status.email.and_then(non_empty_trimmed);
    let tier = status
        .user_tier
        .and_then(|tier| tier.name)
        .and_then(non_empty_trimmed)
        .or_else(|| {
            status
                .plan_status
                .and_then(|plan| plan.plan_info)
                .and_then(|info| info.plan_name)
                .and_then(non_empty_trimmed)
        });

    AccountProfile { email, tier }
}

fn non_empty_trimmed(value: String) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn post_hub_rpc(
    endpoint: &HubEndpoint,
    rpc_path: &str,
    body: &str,
    csrf_token: &str,
    timeout: Duration,
) -> std::result::Result<String, HubRpcError> {
    let agent = build_agent(timeout, endpoint.allow_insecure_tls);
    let url = endpoint.url(rpc_path);

    let response = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Connect-Protocol-Version", "1")
        .header("X-Codeium-Csrf-Token", csrf_token)
        .send(body.as_bytes())
        .map_err(|err| match err {
            ureq::Error::Timeout(_) => HubRpcError::Transport(ProviderError::Timeout),
            other => HubRpcError::Transport(ProviderError::fetch_failed(&format!(
                "hub RPC transport failed: {other}"
            ))),
        })?;

    let status = response.status().as_u16();
    if status >= 400 {
        // 不读取或记录错误正文，避免本地服务错误体泄漏账号信息。
        return Err(HubRpcError::HttpStatus(status));
    }

    response
        .into_body()
        .into_with_config()
        .limit(MAX_EXTERNAL_PAYLOAD_BYTES)
        .read_to_string()
        .map_err(|err| {
            HubRpcError::Transport(ProviderError::fetch_failed(&format!(
                "failed to read Antigravity hub response: {err}"
            )))
        })
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 只做内核进程存在性检查，不向目标进程投递信号。
    let result = unsafe { libc::kill(pid, 0) };
    if result == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn is_pid_alive(pid: u32) -> bool {
    pid > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{QuotaDetailSpec, QuotaLabelSpec, QuotaType};
    use std::cell::Cell;
    use std::fs;
    use tempfile::tempdir;

    const SAMPLE_OK_BODY: &str = r#"{"response":{"groups":[{"displayName":"Gemini Models","buckets":[{"bucketId":"gemini-weekly","window":"weekly","remainingFraction":0.75}]}]}}"#;
    const SAMPLE_USER_STATUS_BODY: &str = r#"{"userStatus":{"email":"alice@example.com","userTier":{"id":"g1-ultra-tier","name":"Google AI Ultra"},"planStatus":{"planInfo":{"planName":"Pro"}}}}"#;

    fn make_candidate(pid: u32, http_port: u16, https_port: u16, primary: bool) -> HubCandidate {
        HubCandidate {
            pid,
            http_port,
            https_port,
            csrf_token: format!("tok-{pid}"),
            is_primary_hub: primary,
            mtime: SystemTime::UNIX_EPOCH,
            file_name: format!("hub_{http_port}.json"),
        }
    }

    #[test]
    fn discover_live_hubs_filters_dead_and_sorts_primary_hub_first() {
        let dir = tempdir().unwrap();

        // 死进程文件：应过滤
        fs::write(
            dir.path().join("hub_10001.json"),
            r#"{"pid":1001,"httpPort":10001,"httpsPort":0,"csrfToken":"dead","subclientType":"hub"}"#,
        )
        .unwrap();
        // 缺少 csrfToken：应过滤
        fs::write(
            dir.path().join("hub_10002.json"),
            r#"{"pid":2002,"httpPort":10002,"httpsPort":0}"#,
        )
        .unwrap();
        // 非 hub_*.json 文件：应忽略
        fs::write(
            dir.path().join("other.json"),
            r#"{"pid":2003,"httpPort":10003,"httpsPort":0,"csrfToken":"tok"}"#,
        )
        .unwrap();
        // 存活的辅助 hub（如 Gemini.app 嵌入式 agy，无 subclientType）
        fs::write(
            dir.path().join("hub_63376.json"),
            r#"{"pid":3001,"httpPort":63376,"httpsPort":63383,"csrfToken":"secondary-tok"}"#,
        )
        .unwrap();
        // 存活的 Antigravity.app 主 hub
        fs::write(
            dir.path().join("hub_58647.json"),
            r#"{"pid":3002,"httpPort":58647,"httpsPort":0,"csrfToken":"primary-tok","subclientType":"hub"}"#,
        )
        .unwrap();

        let hubs = discover_live_hubs(dir.path(), |pid| pid >= 2000);
        assert_eq!(hubs.len(), 2);
        assert_eq!(hubs[0].pid, 3002);
        assert!(hubs[0].is_primary_hub);
        assert_eq!(hubs[1].pid, 3001);
        assert!(!hubs[1].is_primary_hub);
    }

    #[test]
    fn is_pid_alive_rejects_zero_and_overflow_and_accepts_current_process() {
        assert!(!is_pid_alive(0));
        #[cfg(unix)]
        assert!(!is_pid_alive(u32::MAX));
        assert!(is_pid_alive(std::process::id()));
    }

    #[test]
    fn build_hub_endpoints_prefers_http_then_https() {
        let candidate = make_candidate(42, 63376, 63383, false);

        let endpoints = build_hub_endpoints(&candidate);
        assert_eq!(endpoints.len(), 2);
        assert_eq!(
            endpoints[0].url(HUB_QUOTA_RPC_PATH),
            "http://127.0.0.1:63376/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary"
        );
        assert!(!endpoints[0].allow_insecure_tls);
        assert_eq!(
            endpoints[1].url(HUB_QUOTA_RPC_PATH),
            "https://127.0.0.1:63383/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary"
        );
        assert!(endpoints[1].allow_insecure_tls);
    }

    #[test]
    fn parse_hub_quota_summary_extracts_nested_response_groups() {
        let body = r#"{
            "response": {
                "groups": [
                    {
                        "displayName": "Gemini Models",
                        "buckets": [
                            {
                                "bucketId": "gemini-weekly",
                                "displayName": "Weekly Limit Remaining",
                                "window": "weekly",
                                "remainingFraction": 0.81,
                                "resetTime": "2026-12-24T08:39:04Z"
                            }
                        ]
                    },
                    {
                        "displayName": "Claude and GPT models",
                        "buckets": [
                            {
                                "bucketId": "3p-5h",
                                "displayName": "Five Hour Limit Remaining",
                                "window": "5h",
                                "remainingFraction": 1
                            }
                        ]
                    }
                ]
            }
        }"#;

        let summary = parse_hub_quota_summary(body).unwrap();
        let data =
            build_refresh_data(summary, LOCAL_API_SOURCE_LABEL, AccountProfile::default()).unwrap();
        assert_eq!(data.source_label.as_deref(), Some(LOCAL_API_SOURCE_LABEL));
        assert_eq!(data.quotas.len(), 2);

        let weekly = &data.quotas[0];
        assert_eq!(weekly.stable_key, "Gemini:gemini-weekly");
        assert_eq!(weekly.quota_type, QuotaType::Weekly);
        assert!(matches!(
            weekly.label_spec,
            QuotaLabelSpec::WeeklyModel { ref model } if model == "Gemini"
        ));
        assert!((weekly.used - 19.0).abs() < 0.01);
        assert!(matches!(
            weekly.detail_spec,
            Some(QuotaDetailSpec::ResetAt { .. })
        ));

        let session = &data.quotas[1];
        assert_eq!(session.stable_key, "Claude/GPT:3p-5h");
        assert_eq!(session.quota_type, QuotaType::Session);
        assert!((session.used - 0.0).abs() < 0.01);
    }

    #[test]
    fn parse_hub_quota_summary_accepts_direct_groups_without_response_wrapper() {
        let body = r#"{
            "groups": [
                {
                    "displayName": "Gemini Models",
                    "buckets": [
                        {
                            "bucketId": "gemini-weekly",
                            "window": "weekly",
                            "remainingFraction": 0.6
                        }
                    ]
                }
            ]
        }"#;

        let summary = parse_hub_quota_summary(body).unwrap();
        let data =
            build_refresh_data(summary, LOCAL_API_SOURCE_LABEL, AccountProfile::default()).unwrap();
        assert_eq!(data.quotas.len(), 1);
        assert_eq!(data.quotas[0].stable_key, "Gemini:gemini-weekly");
    }

    #[test]
    fn parse_hub_user_status_prefers_user_tier_over_plan_name() {
        let profile = parse_hub_user_status(SAMPLE_USER_STATUS_BODY);
        assert_eq!(profile.email.as_deref(), Some("alice@example.com"));
        assert_eq!(profile.tier.as_deref(), Some("Google AI Ultra"));
    }

    #[test]
    fn parse_hub_user_status_falls_back_to_plan_info_when_user_tier_missing() {
        let body = r#"{"userStatus":{"email":"bob@example.com","planStatus":{"planInfo":{"planName":"Pro"}}}}"#;
        let profile = parse_hub_user_status(body);
        assert_eq!(profile.email.as_deref(), Some("bob@example.com"));
        assert_eq!(profile.tier.as_deref(), Some("Pro"));
    }

    #[test]
    fn parse_hub_user_status_tolerates_malformed_json() {
        let profile = parse_hub_user_status("not json");
        assert_eq!(profile, AccountProfile::default());
    }

    #[test]
    fn map_hub_http_status_classifies_auth_errors() {
        assert!(matches!(
            map_hub_http_status(401),
            ProviderError::AuthRequired { .. }
        ));
        assert!(matches!(
            map_hub_http_status(403),
            ProviderError::AuthRequired { .. }
        ));
        assert!(matches!(
            map_hub_http_status(500),
            ProviderError::FetchFailed { .. }
        ));
    }

    #[test]
    fn fetch_refresh_data_populates_account_profile_from_get_user_status() {
        let hub = make_candidate(1, 58647, 0, true);
        let now = Instant::now();
        let mut called_rpcs = Vec::new();

        let data = fetch_refresh_data_from_candidates(
            &[hub],
            now + HUB_TOTAL_BUDGET,
            || now,
            |_, rpc_path, _, _, _| {
                called_rpcs.push(rpc_path.to_string());
                if rpc_path == HUB_QUOTA_RPC_PATH {
                    Ok(SAMPLE_OK_BODY.to_string())
                } else {
                    Ok(SAMPLE_USER_STATUS_BODY.to_string())
                }
            },
        )
        .unwrap();

        assert_eq!(
            called_rpcs,
            vec![HUB_QUOTA_RPC_PATH, HUB_USER_STATUS_RPC_PATH]
        );
        assert_eq!(data.account_email.as_deref(), Some("alice@example.com"));
        assert_eq!(data.account_tier.as_deref(), Some("Google AI Ultra"));
        assert_eq!(data.quotas[0].stable_key, "Gemini:gemini-weekly");
    }

    #[test]
    fn fetch_refresh_data_keeps_quotas_when_get_user_status_fails() {
        let hub = make_candidate(1, 58647, 0, true);
        let now = Instant::now();

        let data = fetch_refresh_data_from_candidates(
            &[hub],
            now + HUB_TOTAL_BUDGET,
            || now,
            |_, rpc_path, _, _, _| {
                if rpc_path == HUB_QUOTA_RPC_PATH {
                    Ok(SAMPLE_OK_BODY.to_string())
                } else {
                    Err(HubRpcError::Transport(ProviderError::Timeout))
                }
            },
        )
        .unwrap();

        assert_eq!(data.quotas.len(), 1);
        assert_eq!(data.account_email, None);
        assert_eq!(data.account_tier, None);
    }

    #[test]
    fn fetch_refresh_data_skips_second_port_of_same_hub_after_http_error() {
        // 第一个 hub 同时有 HTTP 和 HTTPS 端口：HTTP 返回 401 后直接跳下一个 hub，不再白试它的 HTTPS。
        let first = make_candidate(1, 58647, 58648, true);
        let second = make_candidate(2, 63376, 0, false);

        let now = Instant::now();
        let mut seen_quota_urls = Vec::new();
        let data = fetch_refresh_data_from_candidates(
            &[first, second],
            now + HUB_TOTAL_BUDGET,
            || now,
            |endpoint, rpc_path, _, token, _| {
                if rpc_path == HUB_USER_STATUS_RPC_PATH {
                    return Ok(SAMPLE_USER_STATUS_BODY.to_string());
                }
                seen_quota_urls.push(endpoint.url(rpc_path));
                if token == "tok-1" {
                    Err(HubRpcError::HttpStatus(401))
                } else {
                    Ok(SAMPLE_OK_BODY.to_string())
                }
            },
        )
        .unwrap();

        assert_eq!(seen_quota_urls.len(), 2);
        assert!(seen_quota_urls[0].starts_with("http://127.0.0.1:58647/"));
        assert!(seen_quota_urls[1].starts_with("http://127.0.0.1:63376/"));
        assert_eq!(data.quotas[0].stable_key, "Gemini:gemini-weekly");
    }

    #[test]
    fn fetch_refresh_data_tries_https_port_of_same_hub_after_transport_error() {
        let only = make_candidate(1, 63376, 63383, false);

        let now = Instant::now();
        let mut seen_quota_urls = Vec::new();
        let data = fetch_refresh_data_from_candidates(
            &[only],
            now + HUB_TOTAL_BUDGET,
            || now,
            |endpoint, rpc_path, _, _, _| {
                if rpc_path == HUB_USER_STATUS_RPC_PATH {
                    return Ok(SAMPLE_USER_STATUS_BODY.to_string());
                }
                seen_quota_urls.push(endpoint.url(rpc_path));
                if !endpoint.allow_insecure_tls {
                    Err(HubRpcError::Transport(ProviderError::fetch_failed(
                        "connection refused",
                    )))
                } else {
                    Ok(SAMPLE_OK_BODY.to_string())
                }
            },
        )
        .unwrap();

        assert_eq!(seen_quota_urls.len(), 2);
        assert!(seen_quota_urls[0].starts_with("http://127.0.0.1:63376/"));
        assert!(seen_quota_urls[1].starts_with("https://127.0.0.1:63383/"));
        assert_eq!(data.quotas[0].stable_key, "Gemini:gemini-weekly");
    }

    #[test]
    fn fetch_refresh_data_stops_when_total_budget_is_exhausted() {
        let first = make_candidate(1, 58647, 0, true);
        let second = make_candidate(2, 63376, 0, false);

        let start = Instant::now();
        let clock = Cell::new(start);
        let mut calls = 0;

        let err = fetch_refresh_data_from_candidates(
            &[first, second],
            start + HUB_TOTAL_BUDGET,
            || clock.get(),
            |_, _, _, _, timeout| {
                calls += 1;
                assert!(timeout <= HUB_REQUEST_TIMEOUT);
                // 模拟第一次请求耗尽了全部预算
                clock.set(start + HUB_TOTAL_BUDGET);
                Err(HubRpcError::Transport(ProviderError::Timeout))
            },
        )
        .unwrap_err();

        assert_eq!(calls, 1, "预算耗尽后不应再请求第二个 hub");
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::Timeout)
        ));
    }

    #[test]
    fn fetch_refresh_data_preserves_auth_required_when_all_candidates_fail() {
        let first = make_candidate(1, 58647, 0, true);
        let second = make_candidate(2, 63376, 0, false);

        let now = Instant::now();
        let err = fetch_refresh_data_from_candidates(
            &[first, second],
            now + HUB_TOTAL_BUDGET,
            || now,
            |_, _, _, token, _| {
                if token == "tok-1" {
                    Err(HubRpcError::HttpStatus(401))
                } else {
                    Err(HubRpcError::Transport(ProviderError::fetch_failed(
                        "connection refused",
                    )))
                }
            },
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::AuthRequired { .. })
        ));
    }

    #[test]
    fn fetch_refresh_data_returns_unavailable_when_no_live_hubs() {
        let now = Instant::now();
        let err = fetch_refresh_data_from_candidates(
            &[],
            now + HUB_TOTAL_BUDGET,
            || now,
            |_, _, _, _, _| panic!("post should not be called without candidates"),
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::Unavailable { .. })
        ));
    }
}
