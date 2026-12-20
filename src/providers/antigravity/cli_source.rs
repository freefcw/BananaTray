//! Antigravity 官方 CLI 数据源（`agy usage --json` + `agy login --status`）。
//!
//! 跨平台支持 macOS 与 Linux：由官方 `agy` CLI 自行处理 `antigravity-unified`
//! 凭证读取、OAuth 续期与 Google CCPA → AICode 后端路由，避免 BananaTray 引入
//! 私有 gRPC 客户端依赖。拿到配额后再 best-effort 运行 `agy login --status`
//! 补充当前登录邮箱。

use super::quota_summary::{
    agy_session_expired_error, build_refresh_data, log_quota_groups, AccountProfile,
    QuotaSummaryResponse, CLOUD_API_SOURCE_LABEL,
};
use crate::models::{FailureAdvice, RefreshData};
use crate::providers::common::cli;
use crate::providers::ProviderError;
use anyhow::Result;
use log::{debug, info};
use serde::Deserialize;
use std::process::Output;
use std::time::Duration;

/// `agy usage --json` 冷启动时需拉起嵌入式 language server 并完成路由握手，
/// 实测约 4~5 秒；配合 `AGY_STATUS_TIMEOUT`（2s）与 `hub_source` 的 8s 总预算，
/// 保证完整降级链路留在外层 30s 单飞刷新超时之内。
const AGY_USAGE_TIMEOUT: Duration = Duration::from_secs(18);
/// `agy login --status` 仅读取本地凭证状态，实测约 0.85s；作 best-effort 账号查询。
const AGY_STATUS_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Deserialize)]
struct AgyUsageEnvelope {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    response: Option<String>,
    #[serde(default)]
    command: Option<AgyUsageCommand>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageCommand {
    #[serde(default)]
    data: Option<QuotaSummaryResponse>,
}

pub(super) fn is_available() -> bool {
    cli::command_exists("agy")
}

pub(super) fn fetch_refresh_data() -> Result<RefreshData> {
    fetch_refresh_data_with(cli::run_command_with_timeout)
}

fn fetch_refresh_data_with(
    mut run: impl FnMut(&str, &[&str], Duration) -> Result<Output>,
) -> Result<RefreshData> {
    info!(
        target: "providers",
        "antigravity: fetching quota summary via agy usage CLI"
    );
    let output = run("agy", &["usage", "--json"], AGY_USAGE_TIMEOUT)?;
    let mut data = parse_agy_usage_output(&output)?;
    data.account_email = fetch_account_email_via_agy_status(&mut run);
    Ok(data)
}

fn fetch_account_email_via_agy_status(
    run: &mut impl FnMut(&str, &[&str], Duration) -> Result<Output>,
) -> Option<String> {
    match run("agy", &["login", "--status"], AGY_STATUS_TIMEOUT) {
        Ok(output) if output.status.success() => {
            parse_agy_login_status_email(&cli::stdout_or_stderr_text(&output))
        }
        Ok(output) => {
            debug!(
                target: "providers",
                "antigravity: agy login --status exited with {:?}",
                output.status
            );
            None
        }
        Err(err) => {
            debug!(
                target: "providers",
                "antigravity: agy login --status failed: {err}"
            );
            None
        }
    }
}

/// 解析 `agy login --status` 输出（如 `Signed in as alice@example.com (Google OAuth).`）。
fn parse_agy_login_status_email(text: &str) -> Option<String> {
    const PREFIX: &str = "signed in as ";
    let lower = text.to_ascii_lowercase();
    let start = lower.find(PREFIX)? + PREFIX.len();
    let rest = text.get(start..)?.trim_start();
    let token = rest.split_whitespace().next()?;
    let cleaned = token.trim_end_matches(['.', ',', ';', ')']);
    (cleaned.contains('@') && !cleaned.starts_with('@') && !cleaned.ends_with('@'))
        .then(|| cleaned.to_string())
}

fn parse_agy_usage_output(output: &Output) -> Result<RefreshData> {
    let stdout = cli::stdout_text(output);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if let Some(envelope) = parse_agy_usage_envelope(&stdout) {
        let succeeded = envelope
            .status
            .as_deref()
            .is_none_or(|status| status.eq_ignore_ascii_case("SUCCESS"));

        if succeeded {
            if let Some(data) = envelope.command.and_then(|command| command.data) {
                log_quota_groups("agy cli", &data);
                return build_refresh_data(data, CLOUD_API_SOURCE_LABEL, AccountProfile::default());
            }
        }

        if envelope
            .error
            .as_deref()
            .is_some_and(looks_like_agy_auth_error)
            || envelope
                .response
                .as_deref()
                .is_some_and(looks_like_agy_auth_error)
        {
            return Err(agy_session_expired_error().into());
        }

        // JSON 合法但命令明确上报了非成功状态或非空错误字段：
        // 归类为 FetchFailed（不透传原始正文防敏感信息泄漏），避免误报 ParseFailed。
        let reported_error = !succeeded
            || envelope
                .error
                .as_deref()
                .is_some_and(|msg| !msg.trim().is_empty());
        if reported_error {
            return Err(ProviderError::fetch_failed("agy usage command reported an error").into());
        }
    }

    if looks_like_agy_auth_error(&stdout) || looks_like_agy_auth_error(&stderr) {
        return Err(agy_session_expired_error().into());
    }

    if !output.status.success() {
        return Err(
            ProviderError::fetch_failed_with_advice(FailureAdvice::CliExitFailed {
                code: output.status.code().unwrap_or(-1),
            })
            .into(),
        );
    }

    Err(ProviderError::parse_failed("agy usage JSON response").into())
}

fn parse_agy_usage_envelope(stdout: &str) -> Option<AgyUsageEnvelope> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(envelope) = serde_json::from_str::<AgyUsageEnvelope>(trimmed) {
        return Some(envelope);
    }
    // 兼容上游在 JSON 前输出告警/提示行：从最后一行有效 JSON 对象解析。
    trimmed.lines().rev().find_map(|line| {
        let candidate = line.trim();
        candidate
            .starts_with('{')
            .then(|| serde_json::from_str::<AgyUsageEnvelope>(candidate).ok())
            .flatten()
    })
}

fn looks_like_agy_auth_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("not signed in")
        || lower.contains("not logged in")
        || lower.contains("agy login")
        || lower.contains("unauthenticated")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_output(code: i32, stdout: &str, stderr: &str) -> Output {
        #[cfg(unix)]
        let status = std::os::unix::process::ExitStatusExt::from_raw(code << 8);
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(code as u32);
        Output {
            status,
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    const SAMPLE_USAGE_JSON: &str = r#"{
        "status": "SUCCESS",
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "name": "Weekly Limit Remaining",
                                "window": "weekly",
                                "remaining_fraction": 0.81,
                                "reset_time": "2026-12-24T08:39:04Z"
                            },
                            {
                                "id": "gemini-5h",
                                "name": "Five Hour Limit Remaining",
                                "window": "5h",
                                "remaining_fraction": 0.99,
                                "reset_time": "2026-12-20T17:02:53Z"
                            }
                        ]
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            {
                                "id": "3p-weekly",
                                "name": "Weekly Limit Remaining",
                                "window": "weekly",
                                "remaining_fraction": 0.85,
                                "reset_time": "2026-12-24T10:25:28Z"
                            }
                        ]
                    }
                ]
            }
        }
    }"#;

    #[test]
    fn agy_usage_cli_uses_bounded_command_runner_and_populates_email() {
        let mut observed = Vec::new();

        let data = fetch_refresh_data_with(|binary, args, timeout| {
            observed.push((
                binary.to_string(),
                args.iter()
                    .map(|arg| (*arg).to_string())
                    .collect::<Vec<_>>(),
                timeout,
            ));
            if args == ["usage", "--json"] {
                Ok(make_output(0, SAMPLE_USAGE_JSON, ""))
            } else {
                Ok(make_output(
                    0,
                    "Signed in as alice@example.com (Google OAuth).\n",
                    "",
                ))
            }
        })
        .unwrap();

        assert_eq!(observed.len(), 2);
        assert_eq!(observed[0].0, "agy");
        assert_eq!(observed[0].1, ["usage", "--json"]);
        assert_eq!(observed[0].2, Duration::from_secs(18));
        assert_eq!(observed[1].0, "agy");
        assert_eq!(observed[1].1, ["login", "--status"]);
        assert_eq!(observed[1].2, Duration::from_secs(2));

        assert_eq!(data.source_label.as_deref(), Some(CLOUD_API_SOURCE_LABEL));
        assert_eq!(data.account_email.as_deref(), Some("alice@example.com"));
        assert_eq!(data.account_tier, None);
        assert_eq!(data.quotas.len(), 3);
        assert_eq!(data.quotas[0].stable_key, "Gemini:gemini-weekly");
        assert!((data.quotas[0].used - 19.0).abs() < 0.01);
        assert_eq!(data.quotas[1].stable_key, "Gemini:gemini-5h");
        assert_eq!(data.quotas[2].stable_key, "Claude/GPT:3p-weekly");
    }

    #[test]
    fn agy_usage_cli_keeps_quotas_when_login_status_fails() {
        let data = fetch_refresh_data_with(|_, args, _| {
            if args == ["usage", "--json"] {
                Ok(make_output(0, SAMPLE_USAGE_JSON, ""))
            } else {
                Err(ProviderError::Timeout.into())
            }
        })
        .unwrap();

        assert_eq!(data.quotas.len(), 3);
        assert_eq!(data.account_email, None);
    }

    #[test]
    fn parse_agy_login_status_email_handles_standard_and_edge_formats() {
        assert_eq!(
            parse_agy_login_status_email("Signed in as alice@example.com (Google OAuth).\n")
                .as_deref(),
            Some("alice@example.com")
        );
        assert_eq!(
            parse_agy_login_status_email("Signed in as bob@example.org.").as_deref(),
            Some("bob@example.org")
        );
        assert_eq!(parse_agy_login_status_email("Not signed in.\n"), None);
        assert_eq!(parse_agy_login_status_email("Signed in as nobody"), None);
    }

    #[test]
    fn parse_agy_usage_output_tolerates_leading_notice_lines() {
        let stdout = "notice: starting server...\n{\"status\":\"SUCCESS\",\"command\":{\"name\":\"usage\",\"data\":{\"groups\":[{\"name\":\"Gemini Models\",\"buckets\":[{\"id\":\"gemini-weekly\",\"window\":\"weekly\",\"remaining_fraction\":0.5}]}]}}}\n";
        let data = parse_agy_usage_output(&make_output(0, stdout, "")).unwrap();
        assert_eq!(data.quotas.len(), 1);
        assert_eq!(data.quotas[0].stable_key, "Gemini:gemini-weekly");
    }

    #[test]
    fn parse_agy_usage_output_maps_not_signed_in_to_session_expired() {
        let output = make_output(1, "", "not signed in; run 'agy login' to sign in\n");
        let err = parse_agy_usage_output(&output).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::SessionExpired {
                advice: Some(FailureAdvice::LoginCli { cli })
            }) if cli == "agy"
        ));
    }

    #[test]
    fn parse_agy_usage_output_maps_json_auth_error_to_session_expired() {
        let output = make_output(
            0,
            r#"{"status":"ERROR","error":"You are not logged into Antigravity."}"#,
            "",
        );
        let err = parse_agy_usage_output(&output).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::SessionExpired { .. })
        ));
    }

    #[test]
    fn parse_agy_usage_output_maps_json_non_auth_error_to_fetch_failed_not_parse_failed() {
        let output = make_output(
            0,
            r#"{"status":"ERROR","error":"upstream service temporarily unavailable for user@example.com"}"#,
            "",
        );
        let err = parse_agy_usage_output(&output).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::FetchFailed { .. })
        ));
        assert!(
            !err.to_string().contains("user@example.com"),
            "上游 error 原文不应进入错误详情"
        );
    }

    #[test]
    fn parse_agy_usage_output_maps_unknown_subcommand_to_cli_exit_failed() {
        let output = make_output(2, "", "unknown subcommand \"usage\"\n");
        let err = parse_agy_usage_output(&output).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::FetchFailed {
                advice: Some(FailureAdvice::CliExitFailed { code: 2 }),
                ..
            })
        ));
        assert!(
            !err.to_string().contains("unknown subcommand"),
            "原始 CLI stderr 不应直接透传到用户错误详情中"
        );
    }
}
