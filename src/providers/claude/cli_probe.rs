//! Claude CLI Probe
//!
//! 通过执行 `claude /usage` 命令获取配额信息。

use super::probe::UsageProbe;
use crate::models::{FailureAdvice, QuotaDetailSpec, QuotaInfo, QuotaLabelSpec, QuotaType};
use crate::providers::common::cli;
use crate::providers::common::runner::{InteractiveOptions, InteractiveRunner};
use crate::providers::{ProviderError, ProviderResult};
use crate::utils::text_utils;
use log::debug;
use regex::Regex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

// 预编译的正则表达式
static PCT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)%\s+(left|used)").unwrap());
static RESET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^Resets?\s+(.+)").unwrap());
static COST_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$([0-9,]+\.?\d*)\s*/\s*\$([0-9,]+\.?\d*)").unwrap());
static MODEL_NAME_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([^)]+)\)").unwrap());

/// Claude CLI 命令名，用于执行探测与错误建议
const CLAUDE_CLI: &str = "claude";

/// Claude CLI 获取方式
pub struct ClaudeCliProbe;

impl ClaudeCliProbe {
    /// 获取用于探测的工作目录（专用信任目录）
    fn probe_working_directory() -> PathBuf {
        let base = dirs::cache_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join("bananatray").join("claude-probe");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// 获取自动应答映射
    fn auto_responses() -> HashMap<String, String> {
        let mut map = HashMap::new();
        // 信任提示 - 发送 Enter 确认
        map.insert("Esc to cancel".to_string(), "\r".to_string());
        map.insert("Ready to code here?".to_string(), "\r".to_string());
        map.insert("Press Enter to continue".to_string(), "\r".to_string());
        map.insert("ctrl+t to disable".to_string(), "\r".to_string());
        map.insert("Yes, I trust this folder".to_string(), "\r".to_string());
        map.insert(
            "Do you trust the files in this folder?".to_string(),
            "y\r".to_string(),
        );
        // /usage 命令面板操作
        map.insert("Show plan".to_string(), "\r".to_string());
        map.insert("Show plan usage limits".to_string(), "\r".to_string());
        map
    }

    /// 解析 `claude /usage` 输出。
    ///
    /// 本函数永不失败：无法识别的段落被静默丢弃，空结果的整体错误分类
    /// 由调用方 `probe()` 统一处理。
    fn parse_usage_output(raw: &str) -> Vec<QuotaInfo> {
        let clean = text_utils::strip_ansi(raw);
        Self::split_sections(&clean)
            .iter()
            .filter_map(|section| Self::parse_usage_section(section))
            .collect()
    }

    /// 解析单个 `claude /usage` 段落；无法识别或无法读取用量时返回 None。
    fn parse_usage_section(section: &str) -> Option<QuotaInfo> {
        let lines: Vec<&str> = section.lines().map(|line| line.trim()).collect();
        let header = lines.first()?;
        let (quota_type, label) = Self::section_kind_from_header(header)?;
        let reset_at = Self::reset_detail_from_lines(&lines);
        let section_text = lines.join("\n");

        if quota_type == QuotaType::Credit {
            if let Some((spent, budget)) = Self::credit_amounts_from_section(&section_text) {
                return Some(QuotaInfo::with_details(
                    label, spent, budget, quota_type, reset_at,
                ));
            }
        }

        Self::parse_percent_quota(&section_text, quota_type, label, reset_at)
    }

    /// 提取重置时间（CLI 直接输出，不经过 format_countdown，需手动加 ⏱ 前缀）。
    fn reset_detail_from_lines(lines: &[&str]) -> Option<QuotaDetailSpec> {
        lines.iter().find_map(|line| {
            RESET_RE
                .captures(line)
                .map(|caps| QuotaDetailSpec::ResetDate {
                    date: caps[1].trim().to_string(),
                })
        })
    }

    /// 提取 Credit 段的美元金额；无金额时由调用方继续尝试百分比解析。
    fn credit_amounts_from_section(section_text: &str) -> Option<(f64, f64)> {
        let caps = COST_RE.captures(section_text)?;
        let spent = caps[1].replace(',', "").parse().unwrap_or(0.0);
        let budget = caps[2].replace(',', "").parse().unwrap_or(0.0);
        Some((spent, budget))
    }

    /// 解析百分比用量；`left` 语义由 QuotaInfo 统一换算为 used%。
    fn parse_percent_quota(
        section_text: &str,
        quota_type: QuotaType,
        label: QuotaLabelSpec,
        reset_at: Option<QuotaDetailSpec>,
    ) -> Option<QuotaInfo> {
        let caps = PCT_RE.captures(section_text)?;
        let value: f64 = caps[1].parse().unwrap_or(0.0);
        let quota_type = if quota_type == QuotaType::Credit {
            QuotaType::General
        } else {
            quota_type
        };
        let quota = match &caps[2] {
            "used" => QuotaInfo::from_used_percent(label, value, quota_type, reset_at),
            "left" => QuotaInfo::from_remaining_percent(label, value, quota_type, reset_at),
            _ => return None,
        };

        Some(quota)
    }

    /// 将清理后的文本按空行分割为段落，跳过版本标题行
    fn split_sections(text: &str) -> Vec<String> {
        let mut sections = Vec::new();
        let mut current = String::new();

        for line in text.lines() {
            let trimmed = line.trim();
            // 跳过版本标题（如 "Claude Code v1.0.27"）
            if trimmed.starts_with("Claude Code") {
                continue;
            }
            if trimmed.is_empty() {
                if !current.trim().is_empty() {
                    sections.push(current.clone());
                }
                current.clear();
            } else {
                if !current.is_empty() {
                    current.push('\n');
                }
                current.push_str(trimmed);
            }
        }
        if !current.trim().is_empty() {
            sections.push(current);
        }

        sections
    }

    /// 识别段落标题对应的配额类型；无法识别返回 None。
    fn section_kind_from_header(header: &str) -> Option<(QuotaType, QuotaLabelSpec)> {
        let header_lower = header.to_lowercase();
        if header_lower.contains("extra usage") {
            Some((QuotaType::Credit, QuotaLabelSpec::ExtraUsage))
        } else if header_lower.contains("session") {
            Some((QuotaType::Session, QuotaLabelSpec::Session))
        } else if header_lower.contains("week") {
            match Self::extract_model_name(header) {
                Some(model) => Some((
                    QuotaType::ModelSpecific(model.clone()),
                    QuotaLabelSpec::WeeklyModel { model },
                )),
                None => Some((QuotaType::Weekly, QuotaLabelSpec::Weekly)),
            }
        } else {
            None
        }
    }

    /// 从标题中提取模型名称（如 "Current week (Opus)"）
    fn extract_model_name(header: &str) -> Option<String> {
        let caps = MODEL_NAME_RE.captures(header)?;
        let name = caps[1].trim().to_string();
        let lower = name.to_lowercase();
        // "all models" 是汇总周配额，不是特定模型
        if lower == "all models" {
            None
        } else {
            Some(name)
        }
    }

    /// 将 CLI 输出中的 auth/update 错误信号归类为 ProviderError；无错误信号返回 None。
    fn classify_cli_output_error(output_lower: &str) -> Option<ProviderError> {
        if output_lower.contains("not logged in") || output_lower.contains("authentication") {
            return Some(ProviderError::auth_required(Some(
                FailureAdvice::LoginCli {
                    cli: CLAUDE_CLI.to_string(),
                },
            )));
        }
        if output_lower.contains("update") && output_lower.contains("required") {
            return Some(ProviderError::update_required(None));
        }
        None
    }
}

impl UsageProbe for ClaudeCliProbe {
    fn probe(&self, config_dir: Option<&std::path::Path>) -> ProviderResult<Vec<QuotaInfo>> {
        let runner = InteractiveRunner::new();
        let options = InteractiveOptions {
            timeout: Duration::from_secs(25),
            idle_timeout: Duration::from_secs(4),
            working_directory: Some(Self::probe_working_directory()),
            arguments: vec!["--allowed-tools".to_string(), "".to_string()],
            auto_responses: Self::auto_responses(),
            // 排除进程级 OAuth token：它只会劫持默认账号，对命名账号是污染源。
            environment_exclusions: vec!["CLAUDE_CODE_OAUTH_TOKEN".to_string()],
            environment_overrides: config_dir
                .map(|dir| vec![("CLAUDE_CONFIG_DIR".to_string(), dir.display().to_string())])
                .unwrap_or_default(),
            send_enter_every: Some(Duration::from_millis(500)), // 周期性发送 Enter 以渲染 /usage
            ..Default::default()
        };

        let result = runner
            .run(CLAUDE_CLI, "/usage", options)
            .map_err(|err| ProviderError::classify(&err))?;

        debug!(target: "providers", "claude command completed, output length: {} bytes", result.output.len());

        // 解析配额
        let quotas = Self::parse_usage_output(&result.output);

        if quotas.is_empty() {
            let output_lower = result.output.to_lowercase();
            // 检查 CLI 错误信号
            if let Some(err) = Self::classify_cli_output_error(&output_lower) {
                return Err(err);
            }
            // 检查信任提示是否阻塞
            if output_lower.contains("trust the files") && !output_lower.contains("current session")
            {
                return Err(ProviderError::unavailable_with_advice(
                    FailureAdvice::TrustFolder {
                        cli: CLAUDE_CLI.to_string(),
                    },
                ));
            }
            return Err(ProviderError::parse_failed_with_advice(
                FailureAdvice::CannotParseQuota,
            ));
        }

        Ok(quotas)
    }

    fn is_available(&self, _config_dir: Option<&std::path::Path>) -> bool {
        cli::command_exists(CLAUDE_CLI)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_sections() {
        let output = r#"
Extra usage
$5.00 / $20.00
"#;
        let sections = ClaudeCliProbe::split_sections(output);
        assert_eq!(sections.len(), 1);
        assert!(sections[0].contains("Extra usage"));
    }

    #[test]
    fn test_cost_regex() {
        let text = "$5.00 / $20.00";
        if let Some(caps) = COST_RE.captures(text) {
            let spent: f64 = caps[1].replace(',', "").parse().unwrap_or(0.0);
            let budget: f64 = caps[2].replace(',', "").parse().unwrap_or(0.0);
            assert_eq!(spent, 5.0);
            assert_eq!(budget, 20.0);
        } else {
            panic!("COST_RE did not match");
        }
    }

    #[test]
    fn test_parse_session_quota() {
        let output = r#"
Claude Code v1.0.27

Current session
45% used
Resets in 2h 15m

Current week
30% left
"#;
        let quotas = ClaudeCliProbe::parse_usage_output(output);
        assert_eq!(quotas.len(), 2);

        // Session
        assert_eq!(quotas[0].label_spec, QuotaLabelSpec::Session);
        assert_eq!(quotas[0].used, 45.0);
        assert_eq!(quotas[0].quota_type, QuotaType::Session);
        assert_eq!(
            quotas[0].detail_spec,
            Some(QuotaDetailSpec::ResetDate {
                date: "in 2h 15m".to_string()
            })
        );

        // Weekly
        assert_eq!(quotas[1].label_spec, QuotaLabelSpec::Weekly);
        assert_eq!(quotas[1].used, 70.0); // 30% left = 70% used
    }

    #[test]
    fn test_parse_model_specific_quota() {
        let output = r#"
Current week (Opus)
60% used

Current week (Sonnet)
20% left
"#;
        let quotas = ClaudeCliProbe::parse_usage_output(output);
        assert_eq!(quotas.len(), 2);

        assert_eq!(
            quotas[0].label_spec,
            QuotaLabelSpec::WeeklyModel {
                model: "Opus".to_string()
            }
        );
        assert_eq!(
            quotas[0].quota_type,
            QuotaType::ModelSpecific("Opus".to_string())
        );

        assert_eq!(
            quotas[1].label_spec,
            QuotaLabelSpec::WeeklyModel {
                model: "Sonnet".to_string()
            }
        );
        assert_eq!(
            quotas[1].quota_type,
            QuotaType::ModelSpecific("Sonnet".to_string())
        );
    }

    #[test]
    fn test_parse_credit_quota() {
        let output = r#"
Extra usage
$5.00 / $20.00
"#;
        let quotas = ClaudeCliProbe::parse_usage_output(output);
        assert_eq!(quotas.len(), 1);

        assert_eq!(quotas[0].label_spec, QuotaLabelSpec::ExtraUsage);
        assert_eq!(quotas[0].used, 5.0);
        assert_eq!(quotas[0].limit, 20.0);
        assert_eq!(quotas[0].quota_type, QuotaType::Credit);
    }

    #[test]
    fn test_parse_credit_quota_without_cost_uses_percent() {
        let output = r#"
Extra usage
25% used
"#;
        let quotas = ClaudeCliProbe::parse_usage_output(output);
        assert_eq!(quotas.len(), 1);

        assert_eq!(quotas[0].label_spec, QuotaLabelSpec::ExtraUsage);
        assert_eq!(quotas[0].stable_key, "extra-usage");
        assert_eq!(quotas[0].used, 25.0);
        assert_eq!(quotas[0].limit, 100.0);
        assert_eq!(quotas[0].quota_type, QuotaType::General);
        assert_eq!(
            quotas[0].threshold_measurement().unwrap().unit,
            crate::models::QuotaThresholdUnit::Percentage
        );
    }

    #[test]
    fn test_parse_percent_extra_usage_alerts_as_percentage() {
        let rules = crate::models::QuotaRules::default();
        for later in ["Extra usage\n95% used\n", "Extra usage\n5% left\n"] {
            let mut engine = crate::application::AlertEngine::new();
            let provider = crate::models::ProviderId::BuiltIn(crate::models::ProviderKind::Claude);

            let baseline = ClaudeCliProbe::parse_usage_output("Extra usage\n25% used\n");
            let current = ClaudeCliProbe::parse_usage_output(later);
            assert_eq!(current.len(), 1, "{later:?}");

            let q = &current[0];
            assert_eq!(q.quota_type, QuotaType::General, "{later:?}");
            assert_eq!(q.stable_key, "extra-usage");
            let m = q.threshold_measurement().unwrap();
            assert_eq!(
                m.unit,
                crate::models::QuotaThresholdUnit::Percentage,
                "{later:?}"
            );
            assert!((m.remaining - 5.0).abs() < 1e-9, "{later:?}");
            assert_eq!(
                q.status_level(&rules),
                crate::models::StatusLevel::Red,
                "{later:?}"
            );

            let baseline_events = engine.evaluate(crate::application::QuotaObservation {
                provider_id: &provider,
                provider_name: "Claude",
                quotas: &baseline,
                rules: &rules,
                usage_step_pct: 0,
            });
            assert!(baseline_events.is_empty(), "{later:?}");
            let events = engine.evaluate(crate::application::QuotaObservation {
                provider_id: &provider,
                provider_name: "Claude",
                quotas: &current,
                rules: &rules,
                usage_step_pct: 0,
            });
            assert_eq!(events.len(), 1, "{later:?}");
            match &events[0] {
                crate::application::QuotaNotificationEvent::LowQuota { quota, .. } => {
                    assert_eq!(quota.stable_key, "extra-usage");
                }
                other => panic!("{later:?}: expected LowQuota, got {other:?}"),
            }
        }
    }

    #[test]
    fn test_parse_credit_amount_at_limit_100_stays_currency() {
        let quotas = ClaudeCliProbe::parse_usage_output("Extra usage\n$95.00 / $100.00\n");
        assert_eq!(quotas.len(), 1);

        let q = &quotas[0];
        assert_eq!(q.quota_type, QuotaType::Credit);
        assert_eq!(q.stable_key, "extra-usage");
        let m = q.threshold_measurement().unwrap();
        assert_eq!(m.unit, crate::models::QuotaThresholdUnit::Currency);
        assert!((m.remaining - 5.0).abs() < 1e-9);
        assert_eq!(
            q.status_level(&crate::models::QuotaRules::default()),
            crate::models::StatusLevel::Yellow
        );
    }

    #[test]
    fn test_section_kind_from_header() {
        assert_eq!(
            ClaudeCliProbe::section_kind_from_header("Extra usage"),
            Some((QuotaType::Credit, QuotaLabelSpec::ExtraUsage))
        );
        assert_eq!(
            ClaudeCliProbe::section_kind_from_header("Current session"),
            Some((QuotaType::Session, QuotaLabelSpec::Session))
        );
        assert_eq!(
            ClaudeCliProbe::section_kind_from_header("Current week"),
            Some((QuotaType::Weekly, QuotaLabelSpec::Weekly))
        );
        assert_eq!(
            ClaudeCliProbe::section_kind_from_header("Current week (Opus)"),
            Some((
                QuotaType::ModelSpecific("Opus".to_string()),
                QuotaLabelSpec::WeeklyModel {
                    model: "Opus".to_string()
                }
            ))
        );
        // "all models" 是汇总周配额，归为 Weekly
        assert_eq!(
            ClaudeCliProbe::section_kind_from_header("Current week (all models)"),
            Some((QuotaType::Weekly, QuotaLabelSpec::Weekly))
        );
        assert_eq!(
            ClaudeCliProbe::section_kind_from_header("Unknown header"),
            None
        );
    }

    #[test]
    fn test_classify_cli_output_error_auth() {
        let err = ClaudeCliProbe::classify_cli_output_error("not logged in, run claude login")
            .expect("auth signal should classify");
        assert!(matches!(err, ProviderError::AuthRequired { .. }));
    }

    #[test]
    fn test_classify_cli_output_error_authentication() {
        let err = ClaudeCliProbe::classify_cli_output_error("authentication failed")
            .expect("authentication signal should classify");
        assert!(matches!(err, ProviderError::AuthRequired { .. }));
    }

    #[test]
    fn test_classify_cli_output_error_update() {
        let err = ClaudeCliProbe::classify_cli_output_error("update required to continue")
            .expect("update signal should classify");
        assert!(matches!(err, ProviderError::UpdateRequired { .. }));
    }

    #[test]
    fn test_classify_cli_output_error_none() {
        // 仅含 update 但无 required 不算更新错误
        assert!(ClaudeCliProbe::classify_cli_output_error("please update your plan").is_none());
        // 正常配额输出不算错误
        assert!(ClaudeCliProbe::classify_cli_output_error("extra usage\n$5 / $20").is_none());
    }
}
