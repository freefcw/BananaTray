//! Antigravity 配额摘要的共享领域模型与解析逻辑。
//!
//! 本地 Hub Daemon 与 `agy usage --json` 返回的都是同一套 `groups` / `buckets` 结构
//! （仅字段命名风格略有差异）。将解析与标签映射收敛在此处，确保两条来源产出的
//! `stable_key`、周期语义与重置时间完全一致。

use crate::models::{
    FailureAdvice, QuotaDetailSpec, QuotaInfo, QuotaLabelSpec, QuotaType, RefreshData,
};
use crate::providers::ProviderError;
use crate::utils::time_utils::parse_iso8601_to_epoch;
use anyhow::Result;
use log::info;
use serde::Deserialize;

pub(super) const LOCAL_API_SOURCE_LABEL: &str = "local api";
pub(crate) const CLOUD_API_SOURCE_LABEL: &str = "antigravity cloud";

/// 可选的账号元信息，由各数据源 best-effort 补充。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct AccountProfile {
    pub(super) email: Option<String>,
    pub(super) tier: Option<String>,
}

/// 响应里的单个 bucket：
/// - 远端 CCPA / 本地 Hub RPC 使用 camelCase（`bucketId` / `displayName` / `remainingFraction` / `resetTime`）
/// - `agy usage --json` 使用 snake_case 与短键名（`id` / `name` / `remaining_fraction` / `reset_time`）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct QuotaSummaryBucket {
    #[serde(default, alias = "bucket_id", alias = "id")]
    bucket_id: Option<String>,
    #[serde(default, alias = "display_name", alias = "name")]
    display_name: Option<String>,
    #[serde(default, alias = "window")]
    window: Option<String>,
    #[serde(default, alias = "remaining_fraction")]
    remaining_fraction: Option<f64>,
    #[serde(default, alias = "reset_time")]
    reset_time: Option<String>,
}

/// 实际响应把 bucket 按模型组归类（Gemini 组 / Claude+GPT 组），各组共享
/// weekly + 5h 两个窗口；顶层 `buckets` 字段实测未出现，但保留兼容。
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct QuotaSummaryResponse {
    #[serde(default)]
    buckets: Vec<QuotaSummaryBucket>,
    #[serde(default)]
    groups: Vec<QuotaSummaryGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct QuotaSummaryGroup {
    #[serde(default)]
    buckets: Vec<QuotaSummaryBucket>,
    /// 组名，如 "Gemini Models" / "Claude and GPT models"
    #[serde(default, alias = "display_name", alias = "name")]
    display_name: Option<String>,
}

/// 构造统一的 `agy` CLI 会话过期错误，引导用户重新登录。
pub(super) fn agy_session_expired_error() -> ProviderError {
    ProviderError::session_expired(Some(FailureAdvice::LoginCli {
        cli: "agy".to_string(),
    }))
}

/// 记录上游返回的配额组名与 bucket 数量，便于诊断静默少组。
pub(super) fn log_quota_groups(source: &str, response: &QuotaSummaryResponse) {
    info!(
        target: "providers",
        "antigravity ({}): quota summary returned groups [{}]",
        source,
        response
            .groups
            .iter()
            .map(|group| format!(
                "{} ({} buckets)",
                group.display_name.as_deref().unwrap_or("<unnamed>"),
                group.buckets.len()
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

pub(super) fn build_refresh_data(
    response: QuotaSummaryResponse,
    source_label: &str,
    account: AccountProfile,
) -> Result<RefreshData> {
    // 实测响应只有 groups（每组共享 weekly + 5h 两个 bucket）；
    // 顶层 buckets 保留为兼容形状，groups 缺失时兜底。
    let mut quotas: Vec<QuotaInfo> = response
        .groups
        .iter()
        .flat_map(|group| {
            group
                .buckets
                .iter()
                .filter_map(|bucket| build_bucket_quota(bucket, group.display_name.as_deref()))
        })
        .collect();

    if quotas.is_empty() {
        quotas = response
            .buckets
            .iter()
            .filter_map(|bucket| build_bucket_quota(bucket, None))
            .collect();
    }

    if quotas.is_empty() {
        return Err(ProviderError::no_data().into());
    }

    Ok(
        RefreshData::with_account(quotas, account.email, account.tier)
            .with_source_label(source_label),
    )
}

/// 把单个 bucket 转成 QuotaInfo；无法解释的 bucket（缺 id / 缺剩余量）跳过。
/// stable_key 带 group 前缀避免两组同 window 的 bucket 互相覆盖显示状态。
/// label 走结构化语义（如 "Weekly (Gemini)"），不透传上游长文案，
/// 避免挤爆托盘弹窗的右对齐状态区。
fn build_bucket_quota(bucket: &QuotaSummaryBucket, group: Option<&str>) -> Option<QuotaInfo> {
    let bucket_id = bucket.bucket_id.as_deref()?;
    let group_name = group.and_then(short_group_name);

    let stable_key = match &group_name {
        Some(group) => format!("{group}:{bucket_id}"),
        None => bucket_id.to_string(),
    };

    let reset_detail = bucket.reset_time.as_deref().and_then(parse_reset_time);

    // window 字段（如 "weekly" / "5h"）决定标题语义，缺省退回 Raw 展示。
    let quota_type = classify_window(bucket.window.as_deref());
    let label = match (bucket.window.as_deref(), group_name) {
        (Some(window), Some(group)) => window_label(window, &group),
        (Some(window), None) => window_label_plain(window),
        _ => QuotaLabelSpec::Raw(
            bucket
                .display_name
                .clone()
                .unwrap_or_else(|| bucket_id.to_string()),
        ),
    };

    Some(QuotaInfo::with_key_from_remaining_fraction(
        stable_key,
        label,
        bucket.remaining_fraction?,
        quota_type,
        reset_detail,
    ))
}

/// 组名压缩成短标识："Gemini Models" → "Gemini"、"Gemini 4 Argon" → "Argon"、
/// "Claude and GPT models" → "Claude/GPT"；argon 必须先于 gemini 判断。
fn short_group_name(group: &str) -> Option<String> {
    let lowered = group.to_ascii_lowercase();
    if lowered.contains("argon") {
        Some("Argon".to_string())
    } else if lowered.contains("gemini") {
        Some("Gemini".to_string())
    } else if lowered.contains("claude") {
        Some("Claude/GPT".to_string())
    } else {
        // 未知组：取首个词，仍比全名短
        group
            .split_whitespace()
            .next()
            .map(str::to_string)
            .filter(|s| !s.is_empty())
    }
}

/// window + group → "Weekly (Gemini)" / "Session (Gemini)" 形态的标题语义。
fn window_label(window: &str, group: &str) -> QuotaLabelSpec {
    match window.to_ascii_uppercase().as_str() {
        "WEEKLY" | "WEEK" => QuotaLabelSpec::WeeklyModel {
            model: group.to_string(),
        },
        "5H" => QuotaLabelSpec::ModelSpecificSession {
            model: group.to_string(),
        },
        _ => QuotaLabelSpec::Raw(format!("{window} ({group})")),
    }
}

/// 无 group 时的标题：直接用周期语义（"周配额" / "会话"）。
fn window_label_plain(window: &str) -> QuotaLabelSpec {
    match window.to_ascii_uppercase().as_str() {
        "WEEKLY" | "WEEK" => QuotaLabelSpec::Weekly,
        "5H" => QuotaLabelSpec::Session,
        _ => QuotaLabelSpec::Raw(window.to_string()),
    }
}

/// Google.protobuf.Timestamp 的 JSON 形态是 RFC3339 字符串。
fn parse_reset_time(reset_time: &str) -> Option<QuotaDetailSpec> {
    parse_iso8601_to_epoch(reset_time).map(|epoch_secs| QuotaDetailSpec::ResetAt { epoch_secs })
}

/// window 实测取值：`weekly` / `5h`；DAY / MONTH 保留映射，未知窗口按 General。
fn classify_window(window: Option<&str>) -> QuotaType {
    match window.map(str::to_ascii_uppercase).as_deref() {
        Some("WEEKLY") | Some("WEEK") => QuotaType::Weekly,
        Some("5H") => QuotaType::Session,
        Some("DAY") => QuotaType::General,
        Some("MONTH") => QuotaType::Monthly,
        _ => QuotaType::General,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_quota_summary_camel_case() {
        // 实测形态：bucket 全部在 groups 里，每组共享 weekly + 5h 两个窗口
        let body = r#"{
            "groups": [
                {
                    "displayName": "Gemini Models",
                    "buckets": [
                        {
                            "bucketId": "gemini-weekly",
                            "displayName": "Weekly Limit Remaining",
                            "window": "weekly",
                            "resetTime": "2026-08-19T17:17:06Z",
                            "remainingFraction": 0.98
                        },
                        {
                            "bucketId": "gemini-5h",
                            "displayName": "Five Hour Limit Remaining",
                            "window": "5h",
                            "resetTime": "2026-08-15T20:33:37Z",
                            "remainingFraction": 0.75
                        }
                    ]
                }
            ]
        }"#;
        let response: QuotaSummaryResponse = serde_json::from_str(body).unwrap();
        let data = build_refresh_data(
            response,
            CLOUD_API_SOURCE_LABEL,
            AccountProfile {
                email: Some("alice@example.com".to_string()),
                tier: Some("Google AI Ultra".to_string()),
            },
        )
        .unwrap();

        assert_eq!(data.source_label, Some(CLOUD_API_SOURCE_LABEL.to_string()));
        assert_eq!(data.account_email.as_deref(), Some("alice@example.com"));
        assert_eq!(data.account_tier.as_deref(), Some("Google AI Ultra"));
        assert_eq!(data.quotas.len(), 2);
        let weekly = &data.quotas[0];
        assert_eq!(weekly.stable_key, "Gemini:gemini-weekly");
        assert_eq!(weekly.quota_type, QuotaType::Weekly);
        assert!(matches!(
            weekly.label_spec,
            QuotaLabelSpec::WeeklyModel { .. }
        ));
        assert!((weekly.used - 2.0).abs() < 0.01);
        let session = &data.quotas[1];
        assert_eq!(session.stable_key, "Gemini:gemini-5h");
        assert_eq!(session.quota_type, QuotaType::Session);
        assert!(matches!(
            session.label_spec,
            QuotaLabelSpec::ModelSpecificSession { .. }
        ));
        // remaining fraction 0.75 → used 25%
        assert!((session.used - 25.0).abs() < 0.01);
        assert!(matches!(
            session.detail_spec,
            Some(QuotaDetailSpec::ResetAt { .. })
        ));
    }

    #[test]
    fn parse_quota_summary_claude_group_short_name() {
        // 用户实际遇到的场景：Claude and GPT 组的长文案标题挤爆 UI，
        // 压缩为 "Claude/GPT" 短名并走结构化标签
        let body = r#"{
            "groups": [
                {
                    "displayName": "Claude and GPT models",
                    "buckets": [
                        {
                            "bucketId": "3p-weekly",
                            "displayName": "Weekly Limit Remaining",
                            "window": "weekly",
                            "remainingFraction": 0.4
                        },
                        {
                            "bucketId": "3p-5h",
                            "displayName": "Five Hour Limit Remaining",
                            "window": "5h",
                            "remainingFraction": 0.9
                        }
                    ]
                }
            ]
        }"#;
        let response: QuotaSummaryResponse = serde_json::from_str(body).unwrap();
        let data = build_refresh_data(response, CLOUD_API_SOURCE_LABEL, AccountProfile::default())
            .unwrap();

        let weekly = &data.quotas[0];
        assert_eq!(weekly.stable_key, "Claude/GPT:3p-weekly");
        assert!(matches!(
            weekly.label_spec,
            QuotaLabelSpec::WeeklyModel { ref model } if model == "Claude/GPT"
        ));
        let session = &data.quotas[1];
        assert_eq!(session.stable_key, "Claude/GPT:3p-5h");
        assert!(matches!(
            session.label_spec,
            QuotaLabelSpec::ModelSpecificSession { ref model } if model == "Claude/GPT"
        ));
    }

    #[test]
    fn parse_quota_summary_argon_group_gets_distinct_label() {
        // Pro 账户的 "Gemini 4 Argon" 组不能被 contains("gemini") 归并成 Gemini，
        // 否则会和 Gemini Models 组出同名的 "Weekly (Gemini)" 卡。
        let body = r#"{
            "groups": [
                {
                    "displayName": "Gemini 4 Argon",
                    "buckets": [
                        {
                            "bucketId": "gemini-argon-wtu-weekly",
                            "displayName": "Gemini 4 Argon Weekly Limit",
                            "window": "weekly",
                            "remainingFraction": 0.63
                        }
                    ]
                }
            ]
        }"#;
        let response: QuotaSummaryResponse = serde_json::from_str(body).unwrap();
        let data = build_refresh_data(response, CLOUD_API_SOURCE_LABEL, AccountProfile::default())
            .unwrap();

        let quota = &data.quotas[0];
        assert_eq!(quota.stable_key, "Argon:gemini-argon-wtu-weekly");
        assert!(matches!(
            quota.label_spec,
            QuotaLabelSpec::WeeklyModel { ref model } if model == "Argon"
        ));
    }

    #[test]
    fn short_group_name_maps_argon_before_gemini() {
        assert_eq!(short_group_name("Gemini 4 Argon").as_deref(), Some("Argon"));
        assert_eq!(short_group_name("Gemini Models").as_deref(), Some("Gemini"));
        assert_eq!(
            short_group_name("Claude and GPT models").as_deref(),
            Some("Claude/GPT")
        );
        assert_eq!(short_group_name("Some New Group").as_deref(), Some("Some"));
    }

    #[test]
    fn parse_quota_summary_snake_case_top_level_buckets_fallback() {
        // groups 缺失时退回顶层 buckets（兼容形状，group 前缀为空）
        let body = r#"{
            "buckets": [
                {
                    "bucket_id": "weekly",
                    "display_name": "Weekly quota",
                    "window": "WEEK",
                    "remaining_fraction": 0.5
                }
            ]
        }"#;
        let response: QuotaSummaryResponse = serde_json::from_str(body).unwrap();
        let data = build_refresh_data(response, CLOUD_API_SOURCE_LABEL, AccountProfile::default())
            .unwrap();

        let quota = &data.quotas[0];
        assert_eq!(quota.stable_key, "weekly");
        assert_eq!(quota.quota_type, QuotaType::Weekly);
        assert!((quota.used - 50.0).abs() < 0.01);
    }

    #[test]
    fn parse_quota_summary_skips_unusable_buckets() {
        let body = r#"{
            "groups": [
                {
                    "displayName": "G",
                    "buckets": [
                        {"bucketId": "no-fraction"},
                        {"bucketId": "disabled-bucket", "remainingFraction": 0.1, "disabled": true}
                    ]
                }
            ]
        }"#;
        let response: QuotaSummaryResponse = serde_json::from_str(body).unwrap();
        let data = build_refresh_data(response, CLOUD_API_SOURCE_LABEL, AccountProfile::default())
            .unwrap();

        // 缺 remaining_fraction 的 bucket 被跳过；disabled 的仍保留（由用户自己隐藏）
        assert_eq!(data.quotas.len(), 1);
        assert_eq!(data.quotas[0].stable_key, "G:disabled-bucket");
    }

    #[test]
    fn parse_quota_summary_empty_buckets_is_no_data() {
        let response: QuotaSummaryResponse = serde_json::from_str("{}").unwrap();
        let err = build_refresh_data(response, CLOUD_API_SOURCE_LABEL, AccountProfile::default())
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::NoData)
        ));
    }

    #[test]
    fn classify_window_maps_known_windows() {
        assert_eq!(classify_window(Some("weekly")), QuotaType::Weekly);
        assert_eq!(classify_window(Some("5h")), QuotaType::Session);
        assert_eq!(classify_window(Some("DAY")), QuotaType::General);
        assert_eq!(classify_window(Some("MONTH")), QuotaType::Monthly);
        assert_eq!(classify_window(None), QuotaType::General);
        assert_eq!(classify_window(Some("ROLLING")), QuotaType::General);
    }
}
