//! 格式化与展示文案函数
//!
//! 将 Provider 状态/Quota/Failure → 展示文本 的转换逻辑集中于此。
//! 上次更新时间、配额标签/详情、错误文案等。
//! 从原 `app/provider_logic.rs` 合并而来。

use super::QuotaDisplayViewState;
use crate::models::{
    ConnectionStatus, FailureAdvice, FailureReason, ProviderCapability, ProviderFailure,
    ProviderKind, ProviderStatus, QuotaDetailSpec, QuotaDisplayMode, QuotaInfo, QuotaLabelSpec,
    QuotaRules, QuotaThresholdUnit, QuotaType, RateLimitReset, RateLimitResetSnapshot, StatusLevel,
    UpdateStatus,
};
use crate::utils::time_utils::{
    days_until_epoch, format_local_minute, format_local_minute_compact, now_epoch_secs,
};
use rust_i18n::t;

/// 将内部 `source_label` 转为设置页副标题用的用户向文案。
pub fn display_source_label(raw: &str) -> String {
    match raw {
        "github api" => t!("provider.source_label.github_api").to_string(),
        "seat api" => t!("provider.source_label.seat_api").to_string(),
        "seat api + local cache" => t!("provider.source_label.seat_api_local_cache").to_string(),
        "antigravity cloud" => t!("provider.source_label.antigravity_cloud").to_string(),
        "local api" => t!("provider.source_label.local_api").to_string(),
        "local cache" => t!("provider.source_label.local_cache").to_string(),
        "local/cloud fallback" => t!("provider.source_label.local_cloud_fallback").to_string(),
        "cursor api" => t!("provider.source_label.cursor_api").to_string(),
        "gemini api" => t!("provider.source_label.gemini_api").to_string(),
        "openai api" => t!("provider.source_label.openai_api").to_string(),
        "claude" => t!("provider.source_label.claude").to_string(),
        "cline api" => t!("provider.source_label.cline_api").to_string(),
        "vertex ai api" => t!("provider.source_label.vertex_ai_api").to_string(),
        "kiro cli" => t!("provider.source_label.kiro_cli").to_string(),
        "amp cli" => t!("provider.source_label.amp_cli").to_string(),
        "kilo api" => t!("provider.source_label.kilo_api").to_string(),
        "kimi api" => t!("provider.source_label.kimi_api").to_string(),
        "minimax api" => t!("provider.source_label.minimax_api").to_string(),
        "opencode api" => t!("provider.source_label.opencode_api").to_string(),
        "grok api" => t!("provider.source_label.grok_api").to_string(),
        "zcode api" => t!("provider.source_label.zcode_api").to_string(),
        "newapi api" => t!("provider.source_label.newapi_api").to_string(),
        "script" => t!("provider.source_label.script").to_string(),
        "merged" => t!("provider.source_label.merged").to_string(),
        "" => t!("provider.source_label.auto").to_string(),
        _ if raw.ends_with(" cli") => t!("provider.source_label.custom_cli").to_string(),
        _ => t!("provider.source_label.custom").to_string(),
    }
}

/// Provider 数据来源的用户向展示文案（UI 统一入口）。
pub fn provider_source_label(provider: &ProviderStatus) -> String {
    display_source_label(provider.source_label())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StaleAgeUnit {
    Minutes,
    Hours,
}

/// 将 stale 秒数拆成稳定的数值和单位；文案由各消费端自行决定。
pub(super) fn split_stale_age(secs: u64) -> (u64, StaleAgeUnit) {
    if secs < 3600 {
        (secs / 60, StaleAgeUnit::Minutes)
    } else {
        (secs / 3600, StaleAgeUnit::Hours)
    }
}

/// 相对刷新时间（仅在有 `last_refreshed_instant` 时使用）。
pub fn format_relative_refresh_age(secs: u64) -> String {
    if secs < 60 {
        return t!("provider.time.just_now").to_string();
    }

    match split_stale_age(secs) {
        (value, StaleAgeUnit::Minutes) => t!("provider.time.min_ago", n = value).to_string(),
        (value, StaleAgeUnit::Hours) => t!("provider.time.hr_ago", n = value).to_string(),
    }
}

/// 无刷新时间戳时的连接 / 更新状态文案（Debug、托盘等独立展示场景）。
pub fn format_refresh_status(provider: &ProviderStatus) -> String {
    if let Some(status) = provider.update_status {
        match status {
            UpdateStatus::Failed => t!("quota.update_failed").to_string(),
        }
    } else {
        match provider.connection {
            ConnectionStatus::Connected => t!("provider.waiting_for_data").to_string(),
            ConnectionStatus::Refreshing => t!("provider.status.refreshing").to_string(),
            ConnectionStatus::Error => t!("provider.needs_attention").to_string(),
            ConnectionStatus::Disconnected => t!("provider.not_connected").to_string(),
        }
    }
}

/// 「更新时间」文案（托盘详情账户行与设置页 `updated_text` 字段共用）：
/// 有 instant 返回相对时间，否则「尚未获取」。
/// 上次刷新失败时明示失败与数据年龄——陈旧数据不能冒充正常数据。
/// 设置页头部摘要 `summary_text` 在已有陈旧数据的失败态只用相对时间，不叠这句失败文案。
pub fn format_provider_updated_at(provider: &ProviderStatus) -> String {
    let age = provider
        .last_refreshed_instant
        .map(|instant| format_relative_refresh_age(instant.elapsed().as_secs()));
    match (provider.update_status, age) {
        (Some(UpdateStatus::Failed), Some(age)) => {
            t!("provider.update_failed_stale", age = age).to_string()
        }
        (Some(UpdateStatus::Failed), None) => t!("quota.update_failed").to_string(),
        (None, Some(age)) => age,
        (None, None) => t!("provider.not_fetched").to_string(),
    }
}

/// 格式化 Provider 最近一次失败消息。
pub fn format_user_failure_message(failure: &ProviderFailure) -> String {
    match &failure.reason {
        FailureReason::CliNotFound { cli_name } => {
            t!("error.cli_not_found", cli = cli_name).to_string()
        }
        FailureReason::AuthRequired => failure
            .advice
            .as_ref()
            .map(format_failure_advice)
            .unwrap_or_else(|| t!("error.auth_required_default").to_string()),
        FailureReason::SessionExpired => failure
            .advice
            .as_ref()
            .map(format_failure_advice)
            .unwrap_or_else(|| t!("error.session_expired_default").to_string()),
        FailureReason::FolderTrustRequired => t!("error.folder_trust").to_string(),
        FailureReason::UpdateRequired { version } => match version {
            Some(v) => t!("error.update_required_ver", version = v).to_string(),
            None => t!("error.update_required").to_string(),
        },
        FailureReason::ConfigMissing { key } => t!("error.config_missing", key = key).to_string(),
        FailureReason::Unavailable => failure
            .advice
            .as_ref()
            .map(format_failure_advice)
            .unwrap_or_else(|| t!("error.unavailable_default").to_string()),
        FailureReason::ParseFailed => failure
            .advice
            .as_ref()
            .map(format_failure_advice)
            .unwrap_or_else(|| t!("error.parse_failed_default").to_string()),
        FailureReason::FetchFailed => failure
            .advice
            .as_ref()
            .map(format_failure_advice)
            .unwrap_or_else(|| t!("error.fetch_failed_default").to_string()),
        FailureReason::Timeout => t!("error.timeout").to_string(),
        FailureReason::NoData => t!("error.no_data").to_string(),
        FailureReason::NetworkFailed => t!("error.network_failed_default").to_string(),
    }
}

/// 格式化供 Debug 诊断使用的失败信息。
///
/// Debug 面板明确承担技术诊断职责，因此在没有结构化 advice 时保留
/// `raw_detail`；普通用户向展示统一使用 `format_user_failure_message`，不会泄漏原始细节。
pub fn format_failure_diagnostic(failure: &ProviderFailure) -> String {
    if failure.advice.is_none() {
        if let Some(raw_detail) = &failure.raw_detail {
            return raw_detail.clone();
        }
    }
    format_user_failure_message(failure)
}

/// 为非可监控 provider 生成统一说明文案。
pub fn format_non_monitoring_message(provider: &ProviderStatus) -> String {
    if let Some(failure) = &provider.last_failure {
        return format_user_failure_message(failure);
    }

    match (provider.provider_capability, provider.kind()) {
        (ProviderCapability::Informational, ProviderKind::VertexAi) => {
            t!("hint.vertex_shared_quota").to_string()
        }
        (ProviderCapability::Placeholder, ProviderKind::Kilo) => {
            t!("hint.kilo_no_api", name = provider.display_label()).to_string()
        }
        (ProviderCapability::Informational | ProviderCapability::Placeholder, _) => {
            t!("hint.no_monitoring", name = provider.display_label()).to_string()
        }
        (ProviderCapability::Monitorable, _) => t!("provider.unknown_error").to_string(),
    }
}

fn format_failure_advice(advice: &FailureAdvice) -> String {
    match advice {
        FailureAdvice::LoginCli { cli } => t!("hint.login_cli", cli = cli).to_string(),
        FailureAdvice::ReloginCli { cli } => t!("hint.relogin_cli", cli = cli).to_string(),
        FailureAdvice::RefreshCli { cli } => t!("hint.refresh_cli", cli = cli).to_string(),
        FailureAdvice::LoginApp { app } => t!("hint.login_app", app = app).to_string(),
        FailureAdvice::OpenAppToRefresh { app } => {
            t!("hint.open_app_to_refresh", app = app).to_string()
        }
        FailureAdvice::CliExitFailed { code } => {
            t!("hint.cli_exit_failed", code = code).to_string()
        }
        FailureAdvice::ApiHttpError { status } => {
            t!("hint.api_http_error", status = status).to_string()
        }
        FailureAdvice::ApiError { code } => t!("hint.api_error", code = code).to_string(),
        FailureAdvice::CopilotTokenNoPermission => t!("hint.token_no_permission").to_string(),
        FailureAdvice::CopilotNotEnabled => t!("hint.copilot_not_enabled").to_string(),
        FailureAdvice::OpenCodeGoRequired => t!("hint.opencode_go_required").to_string(),
        FailureAdvice::NoOauthCreds { cli } => t!("hint.no_oauth_creds", cli = cli).to_string(),
        FailureAdvice::BothUnavailable { name } => {
            t!("hint.both_unavailable", name = name).to_string()
        }
        FailureAdvice::TrustFolder { cli } => t!("hint.trust_folder", cli = cli).to_string(),
        FailureAdvice::CannotParseQuota => t!("hint.cannot_parse_quota").to_string(),
        FailureAdvice::TokenStillInvalid => t!("hint.token_still_invalid").to_string(),
    }
}

/// 格式化配额标题。
pub(crate) fn format_quota_label(quota: &QuotaInfo) -> String {
    format_quota_label_spec(&quota.label_spec)
}

/// 格式化总览面板专用的紧凑配额标题（省去套餐等级等 Provider 级冗余前后缀，突出具体额度维度）。
pub(crate) fn format_overview_quota_label(quota: &QuotaInfo) -> String {
    format_overview_quota_label_spec(&quota.label_spec)
}

fn format_subscription_pool_label(pool: &str) -> String {
    match pool {
        "orb" => t!("quota.label.subscription_pool_orb").to_string(),
        "agent" => t!("quota.label.subscription_pool_agent").to_string(),
        "other" => t!("quota.label.subscription_pool_other").to_string(),
        "auto" => t!("quota.label.subscription_pool_auto").to_string(),
        "api" => t!("quota.label.subscription_pool_api").to_string(),
        // 未知池名原文透传，避免丢失上游信息
        other => other.to_string(),
    }
}

pub(crate) fn format_overview_quota_label_spec(label_spec: &QuotaLabelSpec) -> String {
    match label_spec {
        QuotaLabelSpec::SubscriptionUsage { pool, .. } => format_subscription_pool_label(pool),
        QuotaLabelSpec::WeeklyTier { .. } => t!("quota.label.weekly").to_string(),
        QuotaLabelSpec::MonthlyTier { .. } => t!("quota.label.monthly").to_string(),
        QuotaLabelSpec::PremiumRequests { .. } => {
            t!("quota.label.premium_requests_short").to_string()
        }
        QuotaLabelSpec::ChatCompletions { .. } => {
            t!("quota.label.chat_completions_short").to_string()
        }
        other => format_quota_label_spec(other),
    }
}

pub(crate) fn format_quota_label_spec(label_spec: &QuotaLabelSpec) -> String {
    match label_spec {
        QuotaLabelSpec::Raw(label) => label.clone(),
        QuotaLabelSpec::Daily => t!("quota.label.daily").to_string(),
        QuotaLabelSpec::Session => t!("quota.label.session").to_string(),
        QuotaLabelSpec::Weekly => t!("quota.label.weekly").to_string(),
        QuotaLabelSpec::Monthly => t!("quota.label.monthly").to_string(),
        QuotaLabelSpec::WeeklyModel { model } => {
            t!("quota.label.weekly_model", model = model).to_string()
        }
        QuotaLabelSpec::ModelSpecificSession { model } => {
            t!("quota.label.session_model", model = model).to_string()
        }
        QuotaLabelSpec::RollingHours { hours } => {
            t!("quota.label.rolling_hours", hours = hours).to_string()
        }
        QuotaLabelSpec::WeeklyTier { tier } => {
            format!("{} ({})", t!("quota.label.weekly"), tier)
        }
        QuotaLabelSpec::MonthlyCredits => t!("quota.label.monthly_credits").to_string(),
        QuotaLabelSpec::Credits => t!("quota.label.credits").to_string(),
        QuotaLabelSpec::BonusCredits => t!("quota.label.bonus_credits").to_string(),
        QuotaLabelSpec::CloudCredits => t!("quota.label.cloud_credits").to_string(),
        QuotaLabelSpec::LimitResetCredits => t!("quota.label.limit_reset_credits").to_string(),
        QuotaLabelSpec::ExtraUsage => t!("quota.label.extra_usage").to_string(),
        QuotaLabelSpec::PremiumRequests { plan } => {
            t!("quota.label.premium_requests", plan = plan).to_string()
        }
        QuotaLabelSpec::ChatCompletions { plan } => {
            t!("quota.label.chat_completions", plan = plan).to_string()
        }
        QuotaLabelSpec::MonthlyTier { tier } => {
            t!("quota.label.monthly_tier", tier = tier).to_string()
        }
        QuotaLabelSpec::OnDemand => t!("quota.label.on_demand").to_string(),
        QuotaLabelSpec::Team => t!("quota.label.team").to_string(),
        QuotaLabelSpec::SubscriptionUsage { plan, pool } => {
            let pool_label = format_subscription_pool_label(pool);
            t!(
                "quota.label.subscription_usage",
                plan = plan,
                pool = pool_label
            )
            .to_string()
        }
    }
}

/// 将用量严重程度转换为稳定、可本地化的短标签。
///
/// `StatusLevel` 描述的是配额余量，不是连接状态；因此 Red 必须显示为余量偏低，
/// 不能复用 Offline/Out 等连接或耗尽语义。
#[allow(dead_code)] // 仅 app feature 下的托盘和设置 UI 调用
pub fn format_quota_status_label(level: StatusLevel) -> String {
    match level {
        StatusLevel::Green => t!("quota.status.ok").to_string(),
        StatusLevel::Yellow => t!("quota.status.warn").to_string(),
        StatusLevel::Red => t!("quota.status.low").to_string(),
    }
}

/// 格式化配额详情（卡片第四行）。
pub fn format_quota_detail(quota: &QuotaInfo) -> String {
    match &quota.detail_spec {
        Some(QuotaDetailSpec::Raw(text)) => text.clone(),
        Some(QuotaDetailSpec::Unlimited) => t!("quota.label.unlimited").to_string(),
        Some(QuotaDetailSpec::RequestCount { used, total }) => {
            t!("quota.label.request_detail", used = used, total = total).to_string()
        }
        Some(QuotaDetailSpec::CreditRemaining { remaining, total }) => t!(
            "quota.label.credit_remaining",
            remaining = format!("{remaining:.2}"),
            total = format!("{total:.2}")
        )
        .to_string(),
        Some(QuotaDetailSpec::ResetAt { epoch_secs }) => {
            crate::utils::time_utils::format_reset_from_epoch(*epoch_secs)
        }
        Some(QuotaDetailSpec::ResetDate { date }) => {
            t!("quota.label.resets_on", date = date).to_string()
        }
        Some(QuotaDetailSpec::ExpiresInDays { days }) => {
            t!("quota.label.expires_in_days", days = days).to_string()
        }
        None => String::new(),
    }
}

/// 将 domain quota 转为 UI 展示 ViewState，并按生效规则预计算状态。
pub fn quota_display_view_state(quota: &QuotaInfo, rules: &QuotaRules) -> QuotaDisplayViewState {
    QuotaDisplayViewState {
        quota: quota.clone(),
        label: format_quota_label(quota),
        detail: format_quota_detail(quota),
        status_level: quota.status_level(rules),
        hideable: quota.label_spec == QuotaLabelSpec::ExtraUsage
            && quota
                .remaining_balance
                .is_some_and(|balance| balance <= 0.0),
    }
}

#[allow(dead_code)]
pub fn format_quota_remaining_text(quota: &QuotaInfo) -> String {
    let Some(measurement) = quota.threshold_measurement() else {
        return String::new();
    };
    let remaining = measurement.remaining;
    match measurement.unit {
        QuotaThresholdUnit::Currency => {
            if remaining >= 0.0 {
                format!("${remaining:.2}")
            } else {
                format!("-${:.2}", -remaining)
            }
        }
        QuotaThresholdUnit::Amount => format!("{remaining:.2}"),
        QuotaThresholdUnit::Percentage => format!("{:.0}%", remaining.max(0.0)),
    }
}

/// 使用详情文本（用于 UI 详细展示）
///
/// 从 `QuotaInfo` 的实例方法提取到 selector 层，
/// 消除数据模型对 i18n 的依赖（DIP 原则）。
///
/// - 余额模式: "Used: $X.XX" 或 空
/// - Credit 类型: "$X.XX / $Y.YY"
/// - Points 类型: "X.XX / Y.YY"
/// - 其他类型: "X used / Y total" 或 "X% used"
#[allow(dead_code)] // 仅 app feature 下的 ui/widgets/display/quota_bar.rs 调用
pub fn quota_usage_detail_text(quota: &QuotaInfo) -> String {
    if quota.remaining_balance.is_some() {
        // 余额模式：显示已用额度
        if quota.used > 0.0 {
            if matches!(quota.quota_type, QuotaType::Credit) {
                t!("quota.used_credit", amount = format!("{:.2}", quota.used)).to_string()
            } else {
                t!("quota.used_amount", amount = format!("{:.2}", quota.used)).to_string()
            }
        } else {
            String::new()
        }
    } else {
        match quota.quota_type {
            QuotaType::Credit => t!(
                "quota.credit_detail",
                used = format!("{:.2}", quota.used),
                limit = format!("{:.2}", quota.limit)
            )
            .to_string(),
            QuotaType::Points => t!(
                "quota.count_detail",
                used = format!("{:.2}", quota.used),
                total = format!("{:.2}", quota.limit)
            )
            .to_string(),
            _ => {
                if quota.is_percentage_mode() {
                    t!("quota.pct_used", pct = format!("{:.0}", quota.used)).to_string()
                } else {
                    t!(
                        "quota.count_detail",
                        used = format!("{:.0}", quota.used),
                        total = format!("{:.0}", quota.limit)
                    )
                    .to_string()
                }
            }
        }
    }
}

fn format_compact_amount(value: f64) -> String {
    let text = format!("{value:.2}");
    match text.strip_suffix(".00") {
        Some(whole) => whole.to_string(),
        None => text,
    }
}

/// 设置页 quota 卡片的主显示文本。
#[allow(dead_code)] // 仅 app feature 下的 ui/widgets/display/quota_bar.rs 调用
pub fn format_quota_card_display_text(quota: &QuotaInfo, display_mode: QuotaDisplayMode) -> String {
    if quota.is_balance_only() {
        let balance = quota.remaining_balance.unwrap_or(0.0);
        return match quota.quota_type {
            QuotaType::Credit => format!("${:.2}", balance),
            QuotaType::Count => format!("{:.0}", balance),
            _ => format_compact_amount(balance),
        };
    }

    let remaining_pct = quota.percent_remaining();
    match (&quota.quota_type, display_mode) {
        (QuotaType::Credit, QuotaDisplayMode::Remaining) => quota.format_remaining_signed("$"),
        (QuotaType::Credit, QuotaDisplayMode::Used) => format!("${:.2}", quota.used),
        (QuotaType::Points, QuotaDisplayMode::Remaining) => {
            format_compact_amount(quota.limit - quota.used)
        }
        (QuotaType::Points, QuotaDisplayMode::Used) => format_compact_amount(quota.used),
        (_, QuotaDisplayMode::Remaining) => format!("{:.0}", remaining_pct.max(0.0)),
        (_, QuotaDisplayMode::Used) => format!("{:.0}", quota.percentage().clamp(0.0, 100.0)),
    }
}

/// 设置页 quota 卡片的模式标签。
#[allow(dead_code)] // 仅 app feature 下的 ui/widgets/display/quota_bar.rs 调用
pub fn format_quota_card_mode_label(quota: &QuotaInfo, display_mode: QuotaDisplayMode) -> String {
    if quota.quota_type == QuotaType::Count {
        return t!("quota.mode.available").to_string();
    }
    if quota.is_balance_only() {
        return t!("quota.mode.balance").to_string();
    }

    match display_mode {
        QuotaDisplayMode::Remaining => t!("quota.mode.remaining").to_string(),
        QuotaDisplayMode::Used => t!("quota.mode.used").to_string(),
    }
}

/// 圆环弧长，和卡片主数字用同一套剩余 / 已用语义。
///
/// 纯余额没有总量，返回 `None`，调用方画满环。有总量时把比例夹到 0..=1。
#[allow(dead_code)] // 仅 app feature 下的额度圆环调用
pub fn quota_ring_fill_ratio(quota: &QuotaInfo, display_mode: QuotaDisplayMode) -> Option<f32> {
    if quota.is_balance_only() {
        return None;
    }
    let pct = match display_mode {
        QuotaDisplayMode::Remaining => quota.percent_remaining(),
        QuotaDisplayMode::Used => quota.percentage(),
    };
    Some((pct.clamp(0.0, 100.0) / 100.0) as f32)
}

/// 设置页 quota 卡片是否需要额外的百分号单位。
#[allow(dead_code)] // 仅 app feature 下的 ui/widgets/display/quota_bar.rs 调用
pub fn format_quota_card_has_unit(quota: &QuotaInfo) -> bool {
    !quota.is_balance_only()
        && !matches!(
            quota.quota_type,
            QuotaType::Credit | QuotaType::Points | QuotaType::Count
        )
}

/// 设置页 quota 卡片的第四行详情文本。
#[allow(dead_code)] // 仅 app feature 下的 ui/widgets/display/quota_bar.rs 调用
pub fn format_quota_card_detail_text(quota_view: &QuotaDisplayViewState) -> String {
    let quota = &quota_view.quota;
    if !quota.is_balance_only() {
        return quota_view.detail.clone();
    }

    let used_text = quota_usage_detail_text(quota);
    if used_text.is_empty() {
        quota_view.detail.clone()
    } else if quota_view.detail.is_empty() {
        used_text
    } else {
        format!("{} · {}", used_text, quota_view.detail)
    }
}

/// 把限流重置快照变成重置卡文案。没有可展示内容时返回 None。
pub(crate) fn rate_limit_reset_section(
    snapshot: &RateLimitResetSnapshot,
) -> Option<super::RateLimitResetSectionView> {
    let presentation = snapshot.presentation()?;
    let rows = presentation
        .resets
        .iter()
        .map(rate_limit_reset_row)
        .collect();
    let summary = (presentation.undisclosed > 0).then(|| {
        if presentation.resets.is_empty() {
            t!("codex.reset.summary_only", n = presentation.undisclosed).to_string()
        } else {
            t!(
                "codex.reset.more_without_details",
                n = presentation.undisclosed
            )
            .to_string()
        }
    });
    Some(super::RateLimitResetSectionView { rows, summary })
}

fn rate_limit_reset_row(reset: &RateLimitReset) -> super::RateLimitResetRowView {
    let now = now_epoch_secs();
    let expires_full = format_reset_timestamp(reset.expires_at_secs);
    let expires_on = format_reset_compact_timestamp(reset.expires_at_secs, now);
    let expires_in = reset
        .expires_at_secs
        .and_then(|epoch| days_until_epoch(epoch, now))
        .map(|days| t!("codex.reset.remaining_days", n = days).to_string());
    let expires_at = match &expires_in {
        Some(remaining) => format!("{expires_full} ({remaining})"),
        None => expires_full,
    };
    super::RateLimitResetRowView {
        reset_type: display_reset_type(reset),
        granted_at: format_reset_timestamp(reset.granted_at_secs),
        expires_at,
        expires_on,
        expires_in,
        expiry_urgency: reset_expiry_urgency_at(reset.expires_at_secs, now),
    }
}

fn reset_expiry_urgency_at(epoch_secs: Option<i64>, now_secs: i64) -> super::ResetExpiryUrgency {
    const THREE_DAYS: i64 = 3 * 24 * 60 * 60;
    const FIVE_DAYS: i64 = 5 * 24 * 60 * 60;

    let Some(epoch_secs) = epoch_secs else {
        return super::ResetExpiryUrgency::Unknown;
    };
    let remaining = epoch_secs.saturating_sub(now_secs);
    if remaining <= THREE_DAYS {
        super::ResetExpiryUrgency::Critical
    } else if remaining <= FIVE_DAYS {
        super::ResetExpiryUrgency::Warning
    } else {
        super::ResetExpiryUrgency::Safe
    }
}

fn display_reset_type(reset: &RateLimitReset) -> String {
    if let Some(title) = reset
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        let lower = title.to_ascii_lowercase();
        if reset.reset_type == "codex_rate_limits"
            && (lower == "full reset" || (lower.contains("weekly") && lower.contains("5 hr")))
        {
            return t!("codex.reset.type.full").to_string();
        }
        return title.to_string();
    }
    match reset.reset_type.as_str() {
        "codex_rate_limits" => t!("codex.reset.type.codex_rate_limits").to_string(),
        "" => t!("codex.reset.type.unknown").to_string(),
        other => other.to_string(),
    }
}

fn format_reset_timestamp(epoch_secs: Option<i64>) -> String {
    epoch_secs
        .and_then(format_local_minute)
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| t!("codex.reset.time_unknown").to_string())
}

fn format_reset_compact_timestamp(epoch_secs: Option<i64>, now_secs: i64) -> String {
    epoch_secs
        .and_then(|secs| format_local_minute_compact(secs, now_secs))
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| t!("codex.reset.time_unknown").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::ResetExpiryUrgency;
    use crate::models::test_helpers::{
        make_test_provider as make_provider, setup_test_locale as setup_locale,
    };
    use crate::models::{
        ConnectionStatus, FailureAdvice, FailureReason, ProviderFailure, ProviderKind,
        QuotaDetailSpec, QuotaDisplayMode, QuotaInfo, QuotaLabelSpec, QuotaType, RateLimitReset,
        RateLimitResetSnapshot, StatusLevel, UpdateStatus,
    };

    // ── display_source_label ─────────────────────────────────

    #[test]
    fn provider_source_label_delegates_to_display_mapping() {
        let _locale_guard = setup_locale();
        let mut p = make_provider(ProviderKind::Copilot, ConnectionStatus::Connected);
        p.runtime_source_label = Some("github api".to_string());
        assert_eq!(provider_source_label(&p), "GitHub");
    }

    #[test]
    fn display_source_label_maps_known_labels() {
        let _locale_guard = setup_locale();
        assert_eq!(display_source_label("github api"), "GitHub");
        assert_eq!(display_source_label("seat api"), "Devin Cloud");
        assert_eq!(
            display_source_label("seat api + local cache"),
            "Devin Cloud + Local cache"
        );
        assert_eq!(
            display_source_label("antigravity cloud"),
            "Antigravity Cloud"
        );
        assert_eq!(display_source_label("local api"), "Local language server");
        assert_eq!(display_source_label("cline api"), "Cline API");
        assert_eq!(display_source_label("grok api"), "Grok");
        assert_eq!(display_source_label("zcode api"), "ZCode");
        assert_eq!(display_source_label("script"), "Custom script");
    }

    #[test]
    fn display_source_label_falls_back_for_unknown() {
        let _locale_guard = setup_locale();
        assert_eq!(display_source_label("my-script"), "Custom");
        assert_eq!(display_source_label("foo cli"), "Local CLI");
        assert_eq!(display_source_label(""), "Automatic");
    }

    // ── format_relative_refresh_age / format_refresh_status ──

    #[test]
    fn split_stale_age_uses_the_shared_minute_hour_boundary() {
        assert_eq!(split_stale_age(3_599), (59, StaleAgeUnit::Minutes));
        assert_eq!(split_stale_age(3_600), (1, StaleAgeUnit::Hours));
    }

    #[test]
    fn format_relative_refresh_age_formats_compact_time() {
        let _locale_guard = setup_locale();
        assert_eq!(format_relative_refresh_age(0), "just now");
        assert_eq!(format_relative_refresh_age(120), "2 min ago");
        assert_eq!(format_relative_refresh_age(3600), "1 hr ago");
    }

    #[test]
    fn format_refresh_status_reflects_connection() {
        let _locale_guard = setup_locale();
        let connected = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        assert_eq!(format_refresh_status(&connected), "Waiting for data");

        let refreshing = make_provider(ProviderKind::Claude, ConnectionStatus::Refreshing);
        assert_eq!(format_refresh_status(&refreshing), "Refreshing…");

        let error = make_provider(ProviderKind::Claude, ConnectionStatus::Error);
        assert_eq!(format_refresh_status(&error), "Needs attention");

        let disconnected = make_provider(ProviderKind::Claude, ConnectionStatus::Disconnected);
        assert_eq!(format_refresh_status(&disconnected), "Not connected");
    }

    #[test]
    fn format_refresh_status_reports_update_failed() {
        let _locale_guard = setup_locale();
        let mut p = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        p.update_status = Some(UpdateStatus::Failed);
        assert_eq!(format_refresh_status(&p), "Update failed");
    }

    #[test]
    fn format_provider_updated_at_uses_not_fetched_without_instant() {
        let _locale_guard = setup_locale();
        let p = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        assert_eq!(format_provider_updated_at(&p), "Not fetched yet");
    }

    #[test]
    fn format_provider_updated_at_uses_relative_time_with_instant() {
        let _locale_guard = setup_locale();
        let mut p = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        p.last_refreshed_instant = Some(std::time::Instant::now());
        assert_eq!(format_provider_updated_at(&p), "just now");
    }

    #[test]
    fn format_provider_updated_at_marks_failure_with_stale_age() {
        let _locale_guard = setup_locale();
        let mut p = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        p.last_refreshed_instant = Some(std::time::Instant::now());
        p.update_status = Some(UpdateStatus::Failed);
        // 陈旧旧值不能冒充正常数据：明示失败 + 数据年龄
        assert_eq!(
            format_provider_updated_at(&p),
            "Update failed · data just now"
        );
    }

    #[test]
    fn format_provider_updated_at_marks_failure_without_instant() {
        let _locale_guard = setup_locale();
        let mut p = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        p.update_status = Some(UpdateStatus::Failed);
        assert_eq!(format_provider_updated_at(&p), "Update failed");
    }

    // ── format_user_failure_message ──────────────────────────────

    #[test]
    fn failure_message_uses_advice() {
        let _locale_guard = setup_locale();
        let failure = ProviderFailure {
            reason: FailureReason::AuthRequired,
            advice: Some(FailureAdvice::LoginCli {
                cli: "claude".to_string(),
            }),
            raw_detail: None,
        };
        assert_eq!(
            format_user_failure_message(&failure),
            "Please run `claude` to login"
        );
    }

    /// Copilot / OpenCode 的权限类失败曾经硬编码英文长句送进界面，
    /// 这里钉住它们必须走 i18n，中文用户不能再看到英文。
    #[test]
    fn permission_failures_are_localized_not_hardcoded_english() {
        let _locale_guard = crate::i18n::test_locale_guard("zh-CN");
        let rendered: Vec<(FailureAdvice, String)> = [
            FailureAdvice::CopilotTokenNoPermission,
            FailureAdvice::CopilotNotEnabled,
            FailureAdvice::OpenCodeGoRequired,
        ]
        .into_iter()
        .map(|advice| {
            let message = format_failure_advice(&advice);
            (advice, message)
        })
        .collect();
        rust_i18n::set_locale("en");

        for (advice, message) in rendered {
            assert!(
                message
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "{advice:?} 应输出中文文案，实际: {message}"
            );
        }
    }

    #[test]
    fn user_failure_messages_do_not_expose_raw_detail() {
        let _locale_guard = setup_locale();
        let cases = [
            (
                FailureReason::Unavailable,
                "Provider is unavailable; please try again",
            ),
            (
                FailureReason::ParseFailed,
                "Failed to parse quota data; please try again",
            ),
            (
                FailureReason::FetchFailed,
                "Failed to fetch quota data; please try again",
            ),
            (
                FailureReason::NetworkFailed,
                "Network error; please check your connection",
            ),
        ];

        for (reason, expected) in cases {
            let failure = ProviderFailure {
                reason,
                advice: None,
                raw_detail: Some("upstream secret detail".to_string()),
            };
            let message = format_user_failure_message(&failure);
            assert_eq!(message, expected);
            assert!(!message.contains("upstream secret detail"));
        }
    }

    #[test]
    fn api_error_advice_exposes_only_the_stable_code() {
        let _locale_guard = setup_locale();
        let failure = ProviderFailure {
            reason: FailureReason::FetchFailed,
            advice: Some(FailureAdvice::ApiError { code: 1001 }),
            raw_detail: None,
        };

        assert_eq!(
            format_user_failure_message(&failure),
            "API request failed (code 1001)"
        );
    }

    #[test]
    fn failure_diagnostic_keeps_sanitized_detail_without_advice() {
        let _locale_guard = setup_locale();
        let failure = ProviderFailure {
            reason: FailureReason::FetchFailed,
            advice: None,
            raw_detail: Some("HTTP 502".to_string()),
        };

        assert_eq!(format_failure_diagnostic(&failure), "HTTP 502");
    }

    // ── quota label/detail ─────────────────────────────────

    #[test]
    fn quota_status_labels_describe_usage_severity_not_connectivity() {
        let _locale_guard = setup_locale();
        assert_eq!(format_quota_status_label(StatusLevel::Green), "OK");
        assert_eq!(format_quota_status_label(StatusLevel::Yellow), "WARN");
        assert_eq!(format_quota_status_label(StatusLevel::Red), "LOW");
    }

    #[test]
    fn quota_status_labels_are_localized() {
        let _locale_guard = crate::i18n::test_locale_guard("zh-CN");
        assert_eq!(format_quota_status_label(StatusLevel::Green), "充足");
        assert_eq!(format_quota_status_label(StatusLevel::Yellow), "注意");
        assert_eq!(format_quota_status_label(StatusLevel::Red), "偏低");
    }

    #[test]
    fn format_quota_label_weekly_tier() {
        let _locale_guard = setup_locale();
        let quota = QuotaInfo::with_details(
            QuotaLabelSpec::WeeklyTier {
                tier: "Moderato".to_string(),
            },
            25.0,
            100.0,
            QuotaType::Weekly,
            None,
        );
        assert_eq!(format_quota_label(&quota), "Weekly (Moderato)");
    }

    #[test]
    fn format_quota_label_rolling_hours() {
        let _locale_guard = setup_locale();
        let quota = QuotaInfo::with_details(
            QuotaLabelSpec::RollingHours { hours: 10 },
            25.0,
            100.0,
            QuotaType::Session,
            None,
        );
        assert_eq!(format_quota_label(&quota), "10h rolling");
        assert_eq!(
            QuotaLabelSpec::RollingHours { hours: 10 }.stable_key(&QuotaType::Session),
            "rolling-10h"
        );
    }

    #[test]
    fn format_quota_label_daily() {
        let _locale_guard = setup_locale();
        let quota =
            QuotaInfo::with_details(QuotaLabelSpec::Daily, 25.0, 100.0, QuotaType::General, None);
        assert_eq!(format_quota_label(&quota), "Daily");
    }

    #[test]
    fn format_quota_label_monthly_is_localized() {
        let _locale_guard = setup_locale();
        let quota = QuotaInfo::with_details(
            QuotaLabelSpec::Monthly,
            42.0,
            100.0,
            QuotaType::Monthly,
            None,
        );

        assert_eq!(format_quota_label(&quota), "Monthly");
        rust_i18n::set_locale("zh-CN");
        assert_eq!(format_quota_label(&quota), "月配额");
        rust_i18n::set_locale("en");
    }

    #[test]
    fn format_quota_label_monthly_credits() {
        let _locale_guard = setup_locale();
        let quota = QuotaInfo::with_details(
            QuotaLabelSpec::MonthlyCredits,
            5.0,
            20.0,
            QuotaType::Credit,
            None,
        );
        assert_eq!(format_quota_label(&quota), "Monthly Credits");
    }

    #[test]
    fn format_quota_label_cursor_subscription_pools() {
        let _locale_guard = setup_locale();
        let auto = QuotaInfo::from_used_percent(
            QuotaLabelSpec::SubscriptionUsage {
                plan: "PRO".into(),
                pool: "auto".into(),
            },
            12.5,
            QuotaType::General,
            None,
        );
        let api = QuotaInfo::from_used_percent(
            QuotaLabelSpec::SubscriptionUsage {
                plan: "PRO".into(),
                pool: "api".into(),
            },
            80.0,
            QuotaType::General,
            None,
        );
        assert_eq!(format_quota_label(&auto), "PRO · Auto");
        assert_eq!(format_quota_label(&api), "PRO · API");

        rust_i18n::set_locale("zh-CN");
        assert_eq!(format_quota_label(&auto), "PRO · 自有模型");
        assert_eq!(format_quota_label(&api), "PRO · 三方模型");
        rust_i18n::set_locale("en");
    }

    #[test]
    fn format_overview_quota_label_strips_redundant_plan_and_tier() {
        let _locale_guard = setup_locale();
        let cursor_auto = QuotaInfo::from_used_percent(
            QuotaLabelSpec::SubscriptionUsage {
                plan: "ULTRA".into(),
                pool: "auto".into(),
            },
            5.0,
            QuotaType::General,
            None,
        );
        let weekly_tier = QuotaInfo::with_details(
            QuotaLabelSpec::WeeklyTier {
                tier: "Moderato".into(),
            },
            25.0,
            100.0,
            QuotaType::Weekly,
            None,
        );
        let monthly_tier = QuotaInfo::with_details(
            QuotaLabelSpec::MonthlyTier { tier: "PRO".into() },
            25.0,
            100.0,
            QuotaType::Monthly,
            None,
        );
        let premium = QuotaInfo::with_details(
            QuotaLabelSpec::PremiumRequests { plan: "Pro".into() },
            10.0,
            100.0,
            QuotaType::General,
            None,
        );
        let chat = QuotaInfo::with_details(
            QuotaLabelSpec::ChatCompletions {
                plan: "Free".into(),
            },
            10.0,
            100.0,
            QuotaType::General,
            None,
        );

        assert_eq!(format_overview_quota_label(&cursor_auto), "Auto");
        assert_eq!(format_overview_quota_label(&weekly_tier), "Weekly");
        assert_eq!(format_overview_quota_label(&monthly_tier), "Monthly");
        assert_eq!(format_overview_quota_label(&premium), "Premium Requests");
        assert_eq!(format_overview_quota_label(&chat), "Chat & Completions");

        rust_i18n::set_locale("zh-CN");
        assert_eq!(format_overview_quota_label(&cursor_auto), "自有模型");
        assert_eq!(format_overview_quota_label(&weekly_tier), "周配额");
        assert_eq!(format_overview_quota_label(&monthly_tier), "月配额");
        assert_eq!(format_overview_quota_label(&premium), "高级请求");
        assert_eq!(format_overview_quota_label(&chat), "对话与补全");
        rust_i18n::set_locale("en");
    }

    #[test]
    fn format_quota_detail_reset_at() {
        let _locale_guard = setup_locale();
        let future = crate::utils::time_utils::now_epoch_secs() + 3600;
        let quota = QuotaInfo::with_details(
            QuotaLabelSpec::Session,
            10.0,
            100.0,
            QuotaType::Session,
            Some(QuotaDetailSpec::ResetAt { epoch_secs: future }),
        );
        assert!(format_quota_detail(&quota).contains("Resets in 1h"));
    }

    // ── quota_usage_detail_text ──────────────────────────────

    #[test]
    fn usage_detail_text_percentage() {
        let _locale_guard = setup_locale();
        let q = QuotaInfo::new("test", 30.0, 100.0);
        assert_eq!(quota_usage_detail_text(&q), "30% used");

        let q_full = QuotaInfo::new("full", 100.0, 100.0);
        assert_eq!(quota_usage_detail_text(&q_full), "100% used");

        // 非 percentage mode（limit != 100）
        let q_real = QuotaInfo::new("real", 30.0, 50.0);
        assert_eq!(quota_usage_detail_text(&q_real), "30 used / 50 total");
    }

    #[test]
    fn usage_detail_text_credit() {
        let _locale_guard = setup_locale();
        let q = QuotaInfo::with_details("Credit", 5.0, 20.0, QuotaType::Credit, None);
        assert_eq!(quota_usage_detail_text(&q), "$5.00 / $20.00");

        let q_zero = QuotaInfo::with_details("Credit", 0.0, 100.0, QuotaType::Credit, None);
        assert_eq!(quota_usage_detail_text(&q_zero), "$0.00 / $100.00");
    }

    #[test]
    fn usage_detail_text_balance_with_used() {
        let _locale_guard = setup_locale();
        let q = QuotaInfo::balance_only("B", 10.0, Some(3.50), QuotaType::Credit, None);
        assert_eq!(quota_usage_detail_text(&q), "Used: $3.50");
    }

    #[test]
    fn usage_detail_text_balance_zero_used() {
        let _locale_guard = setup_locale();
        let q = QuotaInfo::balance_only("B", 10.0, None, QuotaType::Credit, None);
        assert_eq!(quota_usage_detail_text(&q), "");
    }

    #[test]
    fn quota_card_display_text_balance_mode() {
        let _locale_guard = setup_locale();
        let q = QuotaInfo::balance_only("Balance", 10.0, Some(3.0), QuotaType::Credit, None);
        assert_eq!(
            format_quota_card_display_text(&q, QuotaDisplayMode::Remaining),
            "$10.00"
        );

        let points_int = QuotaInfo::balance_only(
            QuotaLabelSpec::Credits,
            62500.0,
            None,
            QuotaType::Points,
            None,
        );
        assert_eq!(
            format_quota_card_display_text(&points_int, QuotaDisplayMode::Remaining),
            "62500"
        );

        let points_frac = QuotaInfo::balance_only(
            QuotaLabelSpec::Credits,
            62500.25,
            None,
            QuotaType::Points,
            None,
        );
        assert_eq!(
            format_quota_card_display_text(&points_frac, QuotaDisplayMode::Remaining),
            "62500.25"
        );
    }

    #[test]
    fn quota_card_display_text_used_mode_for_percentage_quota() {
        let _locale_guard = setup_locale();
        let q = QuotaInfo::new("test", 25.0, 100.0);
        assert_eq!(
            format_quota_card_display_text(&q, QuotaDisplayMode::Used),
            "25"
        );
    }

    #[test]
    fn quota_card_mode_label_uses_balance_variant() {
        let _locale_guard = setup_locale();
        let q = QuotaInfo::balance_only("Balance", 10.0, None, QuotaType::Credit, None);
        assert_eq!(
            format_quota_card_mode_label(&q, QuotaDisplayMode::Remaining),
            "Balance"
        );
    }

    #[test]
    fn quota_card_count_shows_integer_balance_and_available_label() {
        let _locale_guard = crate::i18n::test_locale_guard("en");
        let q = QuotaInfo::balance_only(
            QuotaLabelSpec::LimitResetCredits,
            2.0,
            None,
            QuotaType::Count,
            None,
        );
        assert_eq!(
            format_quota_card_display_text(&q, QuotaDisplayMode::Remaining),
            "2"
        );
        assert_eq!(
            format_quota_card_mode_label(&q, QuotaDisplayMode::Remaining),
            "Available"
        );
        assert!(!format_quota_card_has_unit(&q));
    }

    #[test]
    fn quota_card_has_unit_skips_credit_and_points() {
        let _locale_guard = setup_locale();
        assert!(!format_quota_card_has_unit(&QuotaInfo::with_details(
            "Credit",
            5.0,
            20.0,
            QuotaType::Credit,
            None,
        )));
        assert!(format_quota_card_has_unit(&QuotaInfo::new(
            "General", 25.0, 100.0
        )));
    }

    #[test]
    fn ring_fill_follows_remaining_or_used_and_skips_balance() {
        let quota = QuotaInfo::new("Session", 25.0, 100.0);
        let remaining = quota_ring_fill_ratio(&quota, QuotaDisplayMode::Remaining).unwrap();
        let used = quota_ring_fill_ratio(&quota, QuotaDisplayMode::Used).unwrap();
        assert!((remaining - 0.75).abs() < 1e-5);
        assert!((used - 0.25).abs() < 1e-5);

        let over = QuotaInfo::new("Session", 140.0, 100.0);
        assert_eq!(
            quota_ring_fill_ratio(&over, QuotaDisplayMode::Used),
            Some(1.0)
        );
        assert_eq!(
            quota_ring_fill_ratio(&over, QuotaDisplayMode::Remaining),
            Some(0.0)
        );

        let balance = QuotaInfo::balance_only("Balance", 12.0, Some(1.0), QuotaType::Credit, None);
        assert_eq!(
            quota_ring_fill_ratio(&balance, QuotaDisplayMode::Remaining),
            None
        );
    }

    #[test]
    fn quota_card_detail_merges_usage_when_balance_mode_has_existing_detail() {
        let _locale_guard = setup_locale();
        let quota = QuotaInfo::balance_only("Balance", 10.0, Some(3.5), QuotaType::Credit, None);
        let view = QuotaDisplayViewState {
            status_level: quota.status_level(&QuotaRules::default()),
            quota,
            label: "Balance".to_string(),
            detail: "Resets tomorrow".to_string(),
            hideable: false,
        };
        assert_eq!(
            format_quota_card_detail_text(&view),
            "Used: $3.50 · Resets tomorrow"
        );
    }

    #[test]
    fn format_quota_remaining_text_is_unit_aware() {
        let _locale_guard = setup_locale();

        let pct = QuotaInfo::new("Session", 70.0, 100.0);
        assert_eq!(format_quota_remaining_text(&pct), "30%");

        let credit = QuotaInfo::with_details("Credits", 5.0, 20.0, QuotaType::Credit, None);
        assert_eq!(format_quota_remaining_text(&credit), "$15.00");

        let over = QuotaInfo::with_details("Credits", 25.0, 20.0, QuotaType::Credit, None);
        assert_eq!(format_quota_remaining_text(&over), "-$5.00");

        let points = QuotaInfo::with_details("Points", 10.0, 50.0, QuotaType::Points, None);
        assert_eq!(format_quota_remaining_text(&points), "40.00");

        let balance = QuotaInfo::balance_only("B", 2.5, None, QuotaType::Credit, None);
        assert_eq!(format_quota_remaining_text(&balance), "$2.50");

        let no_measurement = QuotaInfo::new("Zero", 1.0, 0.0);
        assert_eq!(format_quota_remaining_text(&no_measurement), "");
    }

    #[test]
    fn rate_limit_reset_section_prefers_title_and_keeps_unknown_expiry() {
        let _locale_guard = setup_locale();
        let snapshot = RateLimitResetSnapshot {
            available_count: Some(1),
            details_known: true,
            resets: vec![RateLimitReset {
                reset_type: "codex_rate_limits".into(),
                title: Some("Full reset (Weekly + 5 hr)".into()),
                granted_at_secs: Some(1_735_689_600),
                expires_at_secs: None,
            }],
        };

        let section = rate_limit_reset_section(&snapshot).unwrap();
        assert!(section.summary.is_none());
        assert_eq!(section.rows.len(), 1);
        assert_eq!(section.rows[0].reset_type, "Full reset");
        assert_ne!(section.rows[0].granted_at, "—");
        assert_eq!(section.rows[0].expires_at, "—");

        let short_title = RateLimitResetSnapshot {
            available_count: Some(1),
            details_known: true,
            resets: vec![RateLimitReset {
                reset_type: "codex_rate_limits".into(),
                title: Some("Full reset".into()),
                granted_at_secs: Some(1_735_689_600),
                expires_at_secs: None,
            }],
        };
        rust_i18n::set_locale("zh-CN");
        let zh_section = rate_limit_reset_section(&short_title).unwrap();
        assert_eq!(zh_section.rows[0].reset_type, "完整重置");
        rust_i18n::set_locale("en");
    }

    #[test]
    fn rate_limit_reset_section_uses_type_name_and_count_only_summary() {
        let _locale_guard = setup_locale();
        let detailed = RateLimitResetSnapshot {
            available_count: Some(1),
            details_known: true,
            resets: vec![RateLimitReset {
                reset_type: "codex_rate_limits".into(),
                title: None,
                granted_at_secs: None,
                expires_at_secs: None,
            }],
        };
        let section = rate_limit_reset_section(&detailed).unwrap();
        assert_eq!(section.rows[0].reset_type, "Rate limit reset");
        assert_eq!(section.rows[0].granted_at, "—");

        let summary_only = RateLimitResetSnapshot {
            available_count: Some(2),
            details_known: false,
            resets: Vec::new(),
        };
        let summary = rate_limit_reset_section(&summary_only).unwrap();
        assert!(summary.rows.is_empty());
        assert_eq!(
            summary.summary.as_deref(),
            Some("2 available, details unavailable")
        );
    }

    #[test]
    fn rate_limit_reset_row_appends_remaining_days_to_expiry_only() {
        let _locale_guard = setup_locale();
        let now = now_epoch_secs();
        for (remaining_secs, days) in [(3600, 1), (86400 + 3600, 2), (20 * 86400 - 3600, 20)] {
            let expires_at = now + remaining_secs;
            let reset = RateLimitReset {
                reset_type: "codex_rate_limits".into(),
                title: None,
                granted_at_secs: Some(now),
                expires_at_secs: Some(expires_at),
            };
            let row = rate_limit_reset_row(&reset);
            let date_full = format_local_minute(expires_at).unwrap();
            let date_compact = format_local_minute_compact(expires_at, now).unwrap();
            assert_eq!(row.expires_on, date_compact);
            assert_eq!(
                row.expires_in.as_deref(),
                Some(format!("{days} Days").as_str())
            );
            assert_eq!(row.expires_at, format!("{date_full} ({days} Days)"));
            assert_eq!(row.granted_at, format_local_minute(now).unwrap());

            rust_i18n::set_locale("zh-CN");
            let zh = rate_limit_reset_row(&reset);
            assert_eq!(zh.expires_on, date_compact);
            assert_eq!(
                zh.expires_in.as_deref(),
                Some(format!("{days} 天").as_str())
            );
            assert_eq!(zh.expires_at, format!("{date_full} ({days} 天)"));
            rust_i18n::set_locale("en");
        }
    }

    #[test]
    fn reset_expiry_urgency_uses_three_and_five_day_boundaries() {
        let now = 1_800_000_000;
        assert_eq!(
            reset_expiry_urgency_at(Some(now + 3 * 24 * 60 * 60), now),
            ResetExpiryUrgency::Critical
        );
        assert_eq!(
            reset_expiry_urgency_at(Some(now + 4 * 24 * 60 * 60), now),
            ResetExpiryUrgency::Warning
        );
        assert_eq!(
            reset_expiry_urgency_at(Some(now + 5 * 24 * 60 * 60), now),
            ResetExpiryUrgency::Warning
        );
        assert_eq!(
            reset_expiry_urgency_at(Some(now + 6 * 24 * 60 * 60), now),
            ResetExpiryUrgency::Safe
        );
        assert_eq!(
            reset_expiry_urgency_at(None, now),
            ResetExpiryUrgency::Unknown
        );
    }
}
