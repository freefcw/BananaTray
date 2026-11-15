//! Codex CLI RPC fallback：通过 `codex app-server` 读取结构化 rate limit。
//!
//! 这条路径位于 OAuth HTTP 之后、PTY `/status` 之前。相比 PTY 文本解析，
//! app-server 返回 JSON-RPC 结构化字段（usedPercent / resetsAt / credits / planType），
//! 不依赖 TUI 布局、ANSI 或输出文案；但它仍属于 Codex CLI 的 experimental 接口，
//! 因此失败时继续保留 PTY `/status` 作为最后兜底。

use crate::models::QuotaInfo;
use crate::providers::common::path_resolver;
use crate::providers::{ProviderError, ProviderResult};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::quota::{self, CreditBalance, CreditsInput, ParsedUsage, WindowQuotaInput, WindowRole};
use super::resets;

const CODEX_BINARY: &str = "codex";
const RPC_TIMEOUT: Duration = Duration::from_secs(8);

/// `home` 为账号实例的 `CODEX_HOME`；`None` 时 app-server 用默认登录态。
pub(super) fn fetch_via_rpc(home: Option<&std::path::Path>) -> ProviderResult<ParsedUsage> {
    let executable = path_resolver::locate_executable(CODEX_BINARY)
        .ok_or_else(|| ProviderError::cli_not_found(CODEX_BINARY))?;
    let mut client = RpcClient::spawn(&executable, home)?;
    client.initialize()?;
    let rate_limits = client.fetch_rate_limits()?;
    parse_rate_limits(rate_limits)
}

struct RpcClient {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<Result<Value, String>>,
    next_id: u64,
}

impl RpcClient {
    fn spawn(executable: &str, home: Option<&std::path::Path>) -> ProviderResult<Self> {
        let mut command = Command::new(executable);
        command
            .args(["-s", "read-only", "-a", "untrusted", "app-server"])
            .env("PATH", path_resolver::enriched_path());
        if let Some(dir) = home {
            command.env("CODEX_HOME", dir);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| ProviderError::fetch_failed(&format!("codex app-server: {err}")))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| ProviderError::fetch_failed("codex app-server stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ProviderError::fetch_failed("codex app-server stdout unavailable"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| ProviderError::fetch_failed("codex app-server stderr unavailable"))?;

        // app-server 以 newline-delimited JSON-RPC 通信。单独线程阻塞读 stdout，
        // 主线程用 recv_timeout 控制每个请求的最大等待时间。
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let line = match line {
                    Ok(line) => line,
                    Err(err) => {
                        let _ = tx.send(Err(format!("read stdout failed: {err}")));
                        break;
                    }
                };
                if line.trim().is_empty() {
                    continue;
                }
                let parsed = serde_json::from_str::<Value>(&line)
                    .map_err(|err| format!("invalid JSON-RPC line: {err}"));
                if tx.send(parsed).is_err() {
                    break;
                }
            }
        });
        // stderr 只用于 Codex CLI 自身诊断；必须 drain，避免子进程日志写满管道后
        // 阻塞 app-server，导致主 JSON-RPC stdout 永远等不到响应。
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                log::debug!(target: "providers", "Codex app-server stderr: {line}");
            }
        });

        Ok(Self {
            child,
            stdin,
            rx,
            next_id: 1,
        })
    }

    fn initialize(&mut self) -> ProviderResult<()> {
        let id = self.next_request_id();
        self.send_request(
            id,
            "initialize",
            json!({
                "clientInfo": {
                    "name": "bananatray",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )?;
        let _ = self.read_response(id)?;
        self.send_notification("initialized", json!({}))
    }

    fn fetch_rate_limits(&mut self) -> ProviderResult<Value> {
        let id = self.next_request_id();
        self.send_request(id, "account/rateLimits/read", json!({}))?;
        self.read_response(id)
    }

    fn next_request_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn send_request(&mut self, id: u64, method: &str, params: Value) -> ProviderResult<()> {
        self.write_payload(json!({
            "id": id,
            "method": method,
            "params": params,
        }))
    }

    fn send_notification(&mut self, method: &str, params: Value) -> ProviderResult<()> {
        self.write_payload(json!({
            "method": method,
            "params": params,
        }))
    }

    fn write_payload(&mut self, payload: Value) -> ProviderResult<()> {
        serde_json::to_writer(&mut self.stdin, &payload)
            .map_err(|err| ProviderError::fetch_failed(&format!("encode JSON-RPC: {err}")))?;
        self.stdin
            .write_all(b"\n")
            .map_err(|err| ProviderError::fetch_failed(&format!("write JSON-RPC: {err}")))?;
        self.stdin
            .flush()
            .map_err(|err| ProviderError::fetch_failed(&format!("flush JSON-RPC: {err}")))
    }

    fn read_response(&mut self, id: u64) -> ProviderResult<Value> {
        loop {
            let message = self.recv_message()?;
            if message.get("id").and_then(json_id) != Some(id) {
                // app-server 可能先发 notification；它们没有 id，直接跳过。
                continue;
            }

            if let Some(error) = message.get("error") {
                let detail = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown JSON-RPC error");
                return Err(ProviderError::fetch_failed(&format!(
                    "codex app-server RPC error: {detail}"
                )));
            }

            return message
                .get("result")
                .cloned()
                .ok_or_else(|| ProviderError::parse_failed("codex app-server response"));
        }
    }

    fn recv_message(&mut self) -> ProviderResult<Value> {
        match self.rx.recv_timeout(RPC_TIMEOUT) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => Err(ProviderError::parse_failed(&format!(
                "codex app-server output: {err}"
            ))),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let _ = self.child.kill();
                Err(ProviderError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(ProviderError::fetch_failed(
                "codex app-server closed stdout before response",
            )),
        }
    }
}

impl Drop for RpcClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn json_id(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|n| u64::try_from(n).ok()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetAccountRateLimitsResponse {
    rate_limits: RateLimitSnapshot,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitSnapshot {
    credits: Option<CreditsSnapshot>,
    plan_type: Option<String>,
    primary: Option<RateLimitWindow>,
    secondary: Option<RateLimitWindow>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreditsSnapshot {
    balance: Option<RpcCreditBalance>,
    #[serde(default)]
    has_credits: bool,
    #[serde(default)]
    unlimited: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RpcCreditBalance {
    Number(f64),
    Text(String),
}

impl RpcCreditBalance {
    fn as_credit_balance(&self) -> CreditBalance<'_> {
        match self {
            RpcCreditBalance::Number(balance) => CreditBalance::Number(*balance),
            RpcCreditBalance::Text(balance) => CreditBalance::Text(balance),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitWindow {
    resets_at: Option<i64>,
    used_percent: f64,
    window_duration_mins: Option<i64>,
}

fn parse_rate_limits(value: Value) -> ProviderResult<ParsedUsage> {
    let resets = resets::find_reset_credits(&value)
        .map(resets::snapshot_from_value)
        .unwrap_or_default();
    let response: GetAccountRateLimitsResponse = serde_json::from_value(value)
        .map_err(|_| ProviderError::parse_failed("codex app-server rate limits"))?;

    let mut quotas = Vec::new();
    if let Some(primary) = response.rate_limits.primary {
        quotas.push(parse_window_quota(WindowRole::Session, primary));
    }
    if let Some(secondary) = response.rate_limits.secondary {
        quotas.push(parse_window_quota(WindowRole::Weekly, secondary));
    }

    quota::deduplicate_window_roles(&mut quotas);
    if let Some(credits) = response.rate_limits.credits {
        if let Some(balance) = read_rpc_credits_balance(&credits) {
            quotas.push(quota::build_credit_balance_quota(balance));
        }
    }

    if quotas.is_empty() && resets.presentation().is_none() {
        return Err(ProviderError::no_data());
    }

    Ok(ParsedUsage {
        quotas,
        plan_type: response
            .rate_limits
            .plan_type
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        resets,
    })
}

fn parse_window_quota(default_role: WindowRole, window: RateLimitWindow) -> QuotaInfo {
    quota::build_window_quota(WindowQuotaInput {
        default_role,
        used_percent: window.used_percent,
        reset_at: window.resets_at,
        window_minutes: window.window_duration_mins,
    })
}

fn read_rpc_credits_balance(credits: &CreditsSnapshot) -> Option<f64> {
    quota::read_credits_balance(CreditsInput {
        has_credits: credits.has_credits,
        unlimited: credits.unlimited,
        balance: credits
            .balance
            .as_ref()
            .map(RpcCreditBalance::as_credit_balance),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{QuotaDetailSpec, QuotaLabelSpec, QuotaType};

    #[test]
    fn parse_rate_limits_maps_windows_credits_and_plan() {
        let _locale_guard = crate::i18n::test_locale_guard("en");
        let raw = json!({
            "rateLimits": {
                "planType": "pro",
                "primary": {
                    "usedPercent": 30,
                    "resetsAt": 1735000000,
                    "windowDurationMins": 300
                },
                "secondary": {
                    "usedPercent": 50,
                    "resetsAt": 1735500000,
                    "windowDurationMins": 10080
                },
                "credits": {
                    "balance": "12.5",
                    "hasCredits": true,
                    "unlimited": false
                }
            }
        });

        let parsed = parse_rate_limits(raw).unwrap();

        assert_eq!(parsed.plan_type.as_deref(), Some("pro"));
        assert_eq!(parsed.quotas.len(), 3);
        assert_eq!(parsed.quotas[0].label_spec, QuotaLabelSpec::Session);
        assert_eq!(parsed.quotas[0].used, 30.0);
        assert!(matches!(
            parsed.quotas[0].detail_spec,
            Some(QuotaDetailSpec::ResetAt {
                epoch_secs: 1735000000
            })
        ));
        assert_eq!(parsed.quotas[1].label_spec, QuotaLabelSpec::Weekly);
        assert_eq!(parsed.quotas[1].used, 50.0);
        assert_eq!(parsed.quotas[2].label_spec, QuotaLabelSpec::Credits);
        assert_eq!(parsed.quotas[2].remaining_balance, Some(12.5));
        assert!(parsed.resets.presentation().is_none());
    }

    #[test]
    fn parse_rate_limits_reads_reset_credit_details_without_a_quota() {
        let raw = json!({
            "rateLimits": {
                "primary": { "usedPercent": 10, "windowDurationMins": 300 }
            },
            "rateLimitResetCredits": {
                "availableCount": 1,
                "credits": [{
                    "resetType": "codex_rate_limits",
                    "status": "available",
                    "grantedAt": 1735689600,
                    "expiresAt": 1738368000,
                    "title": "Full reset (Weekly + 5 hr)"
                }]
            }
        });

        let parsed = parse_rate_limits(raw).unwrap();
        assert_eq!(parsed.quotas.len(), 1);
        assert_eq!(parsed.resets.available_count, Some(1));
        assert_eq!(parsed.resets.resets.len(), 1);
        assert_eq!(
            parsed.resets.resets[0].title.as_deref(),
            Some("Full reset (Weekly + 5 hr)")
        );
        assert_eq!(parsed.resets.resets[0].granted_at_secs, Some(1_735_689_600));
        assert_eq!(parsed.resets.resets[0].expires_at_secs, Some(1_738_368_000));
    }

    #[test]
    fn parse_rate_limits_accepts_numeric_credits_balance() {
        let raw = json!({
            "rateLimits": {
                "primary": { "usedPercent": 10 },
                "credits": {
                    "balance": 7.25,
                    "hasCredits": true,
                    "unlimited": false
                }
            }
        });

        let parsed = parse_rate_limits(raw).unwrap();
        let credit = parsed
            .quotas
            .iter()
            .find(|quota| quota.stable_key == "credit")
            .unwrap();

        assert_eq!(credit.quota_type, QuotaType::Points);
        assert!(credit.is_balance_only());
        assert_eq!(credit.remaining_balance, Some(7.25));
    }

    #[test]
    fn parse_rate_limits_uses_window_duration_for_primary_weekly() {
        let raw = json!({
            "rateLimits": {
                "planType": "free",
                "primary": {
                    "usedPercent": 72,
                    "resetsAt": 1735500000,
                    "windowDurationMins": 10080
                }
            }
        });

        let parsed = parse_rate_limits(raw).unwrap();

        assert_eq!(parsed.plan_type.as_deref(), Some("free"));
        assert_eq!(parsed.quotas.len(), 1);
        assert_eq!(parsed.quotas[0].label_spec, QuotaLabelSpec::Weekly);
        assert_eq!(parsed.quotas[0].quota_type, QuotaType::Weekly);
        assert_eq!(parsed.quotas[0].used, 72.0);
    }

    #[test]
    fn parse_rate_limits_defaults_missing_credit_flags_to_hidden() {
        let raw = json!({
            "rateLimits": {
                "primary": { "usedPercent": 10 },
                "credits": { "balance": "999" }
            }
        });

        let parsed = parse_rate_limits(raw).unwrap();

        assert_eq!(parsed.quotas.len(), 1);
        assert!(parsed
            .quotas
            .iter()
            .all(|quota| quota.stable_key != "credit"));
    }

    #[test]
    fn parse_rate_limits_skips_unlimited_credits() {
        let raw = json!({
            "rateLimits": {
                "planType": "team",
                "primary": { "usedPercent": 10 },
                "credits": {
                    "balance": "999",
                    "hasCredits": true,
                    "unlimited": true
                }
            }
        });

        let parsed = parse_rate_limits(raw).unwrap();

        assert_eq!(parsed.quotas.len(), 1);
        assert_eq!(parsed.quotas[0].label_spec, QuotaLabelSpec::Session);
    }

    #[test]
    fn parse_rate_limits_returns_no_data_when_all_sources_empty() {
        let raw = json!({
            "rateLimits": {
                "planType": "free",
                "credits": {
                    "balance": null,
                    "hasCredits": false,
                    "unlimited": false
                }
            }
        });

        assert!(matches!(parse_rate_limits(raw), Err(ProviderError::NoData)));
    }

    #[test]
    fn json_id_accepts_unsigned_and_non_negative_signed_ids() {
        assert_eq!(json_id(&json!(2)), Some(2));
        assert_eq!(json_id(&json!(-1)), None);
        assert_eq!(json_id(&json!("2")), None);
    }
}
