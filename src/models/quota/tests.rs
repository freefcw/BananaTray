use super::*;
use crate::models::test_helpers::{make_test_metadata, make_test_provider};
use crate::models::{ProviderId, ProviderKind};

// ========================================================================
// QuotaType::stable_key
// ========================================================================

#[test]
fn quota_type_stable_key_is_language_independent() {
    assert_eq!(QuotaType::Session.stable_key(), "session");
    assert_eq!(QuotaType::Weekly.stable_key(), "weekly");
    assert_eq!(
        QuotaType::ModelSpecific("Opus".into()).stable_key(),
        "model:Opus"
    );
    assert_eq!(QuotaType::Credit.stable_key(), "credit");
    assert_eq!(QuotaType::Points.stable_key(), "points");
    assert_eq!(QuotaType::Count.stable_key(), "count");
    assert_eq!(QuotaType::General.stable_key(), "general");
}

#[test]
fn monthly_quota_has_stable_domain_identity() {
    assert_eq!(QuotaType::Monthly.stable_key(), "monthly");
    assert_eq!(
        QuotaLabelSpec::Monthly.stable_key(&QuotaType::Monthly),
        "monthly"
    );

    let quota =
        QuotaInfo::from_used_percent(QuotaLabelSpec::Monthly, 42.0, QuotaType::Monthly, None);
    assert_eq!(quota.stable_key, "monthly");
}

// 兼容性：Kiro 历史上 Regular Credits 用 (Credits + General)，stable_key = "general"。
// 后续修正为 (Credits + Points)，必须保留 "general" 以避免老用户的 hidden_quotas 失效。
#[test]
fn label_credits_with_points_keeps_legacy_stable_key() {
    use super::label::QuotaLabelSpec;
    assert_eq!(
        QuotaLabelSpec::Credits.stable_key(&QuotaType::Points),
        "general"
    );
    assert_eq!(
        QuotaLabelSpec::Credits.stable_key(&QuotaType::Credit),
        "credit"
    );
}

#[test]
fn format_remaining_signed_handles_positive_negative_and_prefix() {
    let q = QuotaInfo::with_details("c", 12.0, 50.0, QuotaType::Points, None);
    assert_eq!(q.format_remaining_signed(""), "38.00");
    assert_eq!(q.format_remaining_signed("$"), "$38.00");

    let over = QuotaInfo::with_details("c", 60.0, 50.0, QuotaType::Credit, None);
    assert_eq!(over.format_remaining_signed("$"), "-$10.00");
    assert_eq!(over.format_remaining_signed(""), "-10.00");
}

// ========================================================================
// 基础计算测试
// ========================================================================

#[test]
fn test_quota_percentage() {
    let q1 = QuotaInfo::new("test", 50.0, 100.0);
    assert_eq!(q1.percentage(), 50.0);

    let q2 = QuotaInfo::new("test", 150.0, 100.0); // 溢出
    assert_eq!(q2.percentage(), 150.0); // 不 clamp，返回实际值

    let q3 = QuotaInfo::new("test", 0.0, 0.0); // 除零
    assert_eq!(q3.percentage(), 0.0);
}

#[test]
fn test_quota_percent_remaining() {
    let q1 = QuotaInfo::new("test", 30.0, 100.0);
    assert_eq!(q1.percent_remaining(), 70.0);

    let q2 = QuotaInfo::new("test", 100.0, 100.0); // 已用完
    assert_eq!(q2.percent_remaining(), 0.0);

    let q3 = QuotaInfo::new("test", 150.0, 100.0); // 超出
    assert_eq!(q3.percent_remaining(), -50.0); // 返回负数

    let q4 = QuotaInfo::new("test", 0.0, 0.0); // 除零
    assert_eq!(q4.percent_remaining(), 0.0);
}

#[test]
fn test_quota_percent_remaining_precision() {
    // 测试浮点精度
    let q = QuotaInfo::new("test", 33.333, 100.0);
    assert!((q.percent_remaining() - 66.667).abs() < 0.01);
}

#[test]
fn quota_from_used_percent_sets_percentage_limit() {
    let quota =
        QuotaInfo::from_used_percent(QuotaLabelSpec::Session, 42.0, QuotaType::Session, None);

    assert_eq!(quota.used, 42.0);
    assert_eq!(quota.limit, 100.0);
    assert!((quota.percent_remaining() - 58.0).abs() < 0.01);
    assert_eq!(quota.stable_key, "session");
}

#[test]
fn quota_from_remaining_percent_converts_to_used_percent() {
    let quota =
        QuotaInfo::from_remaining_percent(QuotaLabelSpec::Weekly, 25.0, QuotaType::Weekly, None);

    assert_eq!(quota.used, 75.0);
    assert_eq!(quota.limit, 100.0);
    assert_eq!(quota.percent_remaining(), 25.0);
}

#[test]
fn quota_from_remaining_fraction_converts_to_used_percent() {
    let quota = QuotaInfo::from_remaining_fraction(
        "Pro",
        0.25,
        QuotaType::ModelSpecific("Pro".to_string()),
        None,
    );

    assert_eq!(quota.used, 75.0);
    assert_eq!(quota.limit, 100.0);
    assert_eq!(quota.percent_remaining(), 25.0);
}

#[test]
fn quota_with_key_from_remaining_percent_preserves_explicit_key() {
    let quota = QuotaInfo::with_key_from_remaining_percent(
        "weekly-quota",
        QuotaLabelSpec::Weekly,
        0.0,
        QuotaType::Weekly,
        None,
    );

    assert_eq!(quota.used, 100.0);
    assert_eq!(quota.limit, 100.0);
    assert_eq!(quota.stable_key, "weekly-quota");
}

#[test]
fn quota_with_key_from_remaining_fraction_preserves_key_and_converts_to_used_percent() {
    let quota = QuotaInfo::with_key_from_remaining_fraction(
        "session-quota",
        QuotaLabelSpec::Session,
        0.25,
        QuotaType::Session,
        None,
    );

    assert_eq!(quota.used, 75.0);
    assert_eq!(quota.limit, 100.0);
    assert_eq!(quota.percent_remaining(), 25.0);
    assert_eq!(quota.stable_key, "session-quota");
}

#[test]
fn quota_from_full_remaining_sets_zero_used_percent() {
    let quota = QuotaInfo::from_full_remaining(QuotaLabelSpec::Daily, QuotaType::General, None);

    assert_eq!(quota.used, 0.0);
    assert_eq!(quota.limit, 100.0);
    assert_eq!(quota.percent_remaining(), 100.0);
}

#[test]
fn quota_with_key_from_full_remaining_preserves_explicit_key() {
    let quota = QuotaInfo::with_key_from_full_remaining(
        "daily-quota",
        QuotaLabelSpec::Daily,
        QuotaType::General,
        None,
    );

    assert_eq!(quota.used, 0.0);
    assert_eq!(quota.limit, 100.0);
    assert_eq!(quota.stable_key, "daily-quota");
}

// ========================================================================
// 状态判断测试（基于 status_level 单一真理来源）
// ========================================================================

#[test]
fn test_status_level_green() {
    let q = QuotaInfo::new("green", 40.0, 100.0);
    assert_eq!(q.status_level(&QuotaRules::default()), StatusLevel::Green);
    assert!(q.is_healthy(&QuotaRules::default()));
    assert!(!q.is_warning(&QuotaRules::default()));
    assert!(!q.is_critical(&QuotaRules::default()));
    assert!(!q.is_depleted());
}

#[test]
fn test_status_level_green_boundary() {
    // 正好 50% 剩余 = Yellow（因为 > 50 才是 Green）
    let q_50_remaining = QuotaInfo::new("boundary", 50.0, 100.0);
    assert_eq!(
        q_50_remaining.status_level(&QuotaRules::default()),
        StatusLevel::Yellow
    );

    // 49.9% 剩余 = Yellow
    let q_49_9 = QuotaInfo::new("almost_green", 50.1, 100.0);
    assert_eq!(
        q_49_9.status_level(&QuotaRules::default()),
        StatusLevel::Yellow
    );

    // 50.1% 剩余 = Green
    let q_50_1 = QuotaInfo::new("just_green", 49.9, 100.0);
    assert_eq!(
        q_50_1.status_level(&QuotaRules::default()),
        StatusLevel::Green
    );
}

#[test]
fn test_status_level_yellow() {
    // 50% 使用 = 50% 剩余 -> Yellow 边界
    let q_50 = QuotaInfo::new("yellow", 50.0, 100.0);
    assert_eq!(
        q_50.status_level(&QuotaRules::default()),
        StatusLevel::Yellow
    );
    assert!(!q_50.is_healthy(&QuotaRules::default()));
    assert!(q_50.is_warning(&QuotaRules::default()));
    assert!(!q_50.is_critical(&QuotaRules::default()));

    // 79% 使用 = 21% 剩余 -> Yellow（20% 已属于 Red 边界）
    let q_79 = QuotaInfo::new("yellow_edge", 79.0, 100.0);
    assert_eq!(
        q_79.status_level(&QuotaRules::default()),
        StatusLevel::Yellow
    );
    assert!(!q_79.is_critical(&QuotaRules::default())); // 21% 是 Yellow，不是 critical
}

#[test]
fn test_status_level_red() {
    // 81% 使用 = 19% 剩余 -> Red
    let q = QuotaInfo::new("red", 81.0, 100.0);
    assert_eq!(q.status_level(&QuotaRules::default()), StatusLevel::Red);
    assert!(!q.is_healthy(&QuotaRules::default()));
    assert!(!q.is_warning(&QuotaRules::default()));
    assert!(q.is_critical(&QuotaRules::default())); // Red 但未耗尽
    assert!(!q.is_depleted());
}

#[test]
fn test_status_level_red_boundary() {
    // 正好 20% 剩余 = Red（统一 <= 边界：remaining <= critical 即 Red）
    let q_20 = QuotaInfo::new("boundary", 80.0, 100.0);
    assert_eq!(q_20.status_level(&QuotaRules::default()), StatusLevel::Red);

    // 20.1% 剩余 = Yellow
    let q_20_1 = QuotaInfo::new("just_yellow", 79.9, 100.0);
    assert_eq!(
        q_20_1.status_level(&QuotaRules::default()),
        StatusLevel::Yellow
    );
}

#[test]
fn test_depletion() {
    let q_normal = QuotaInfo::new("normal", 50.0, 100.0);
    assert!(!q_normal.is_depleted());

    let q_exact = QuotaInfo::new("exact", 100.0, 100.0);
    assert!(q_exact.is_depleted());

    let q_exceeded = QuotaInfo::new("exceeded", 150.0, 100.0);
    assert!(q_exceeded.is_depleted());

    // 耗尽时 critical 为 false（因为耗尽不是"接近耗尽"）
    assert!(!q_exact.is_critical(&QuotaRules::default()));
    assert!(!q_exceeded.is_critical(&QuotaRules::default()));
}

#[test]
fn test_critical_vs_depleted() {
    // critical 是 Red 且未耗尽
    let q_critical = QuotaInfo::new("critical", 85.0, 100.0);
    assert!(q_critical.is_critical(&QuotaRules::default()));
    assert!(!q_critical.is_depleted());

    // 耗尽不是 critical
    let q_depleted = QuotaInfo::new("depleted", 100.0, 100.0);
    assert!(!q_depleted.is_critical(&QuotaRules::default()));
    assert!(q_depleted.is_depleted());
}

#[test]
fn test_status_level_ordering() {
    assert!(StatusLevel::Green < StatusLevel::Yellow);
    assert!(StatusLevel::Yellow < StatusLevel::Red);
    assert_eq!(
        [StatusLevel::Red, StatusLevel::Green, StatusLevel::Yellow]
            .iter()
            .max(),
        Some(&StatusLevel::Red)
    );
}

// ========================================================================
// 类型判断测试
// ========================================================================

#[test]
fn test_quota_type_checks() {
    let q_session = QuotaInfo::with_details("Session", 50.0, 100.0, QuotaType::Session, None);
    assert!(q_session.is_session());
    assert!(!q_session.is_weekly());
    assert!(!q_session.is_credit());

    let q_weekly = QuotaInfo::with_details("Weekly", 50.0, 100.0, QuotaType::Weekly, None);
    assert!(q_weekly.is_weekly());

    let q_credit = QuotaInfo::with_details("Credit", 5.0, 20.0, QuotaType::Credit, None);
    assert!(q_credit.is_credit());

    let q_model = QuotaInfo::with_details(
        "Opus",
        50.0,
        100.0,
        QuotaType::ModelSpecific("Opus".into()),
        None,
    );
    assert!(!q_model.is_session());
    assert!(!q_model.is_weekly());
    assert!(!q_model.is_credit());
}

// ========================================================================
// 余额模式测试
// ========================================================================

#[test]
fn test_balance_only_construction() {
    let q = QuotaInfo::balance_only("Balance", 10.0, Some(3.0), QuotaType::Credit, None);
    assert!(q.is_balance_only());
    assert!((q.remaining_balance.unwrap() - 10.0).abs() < f64::EPSILON);
    assert!((q.used - 3.0).abs() < f64::EPSILON);
    assert!((q.limit - 0.0).abs() < f64::EPSILON);
}

#[test]
fn test_balance_only_without_used() {
    let q = QuotaInfo::balance_only("Balance", 5.0, None, QuotaType::Credit, None);
    assert!(q.is_balance_only());
    assert!((q.used - 0.0).abs() < f64::EPSILON);
}

#[test]
fn test_balance_only_is_not_set_for_normal() {
    let q = QuotaInfo::new("Normal", 30.0, 100.0);
    assert!(!q.is_balance_only());
    assert!(q.remaining_balance.is_none());
}

#[test]
fn test_balance_only_status_level() {
    let rules = QuotaRules::default();
    // Credit 余额按货币阈值（默认 warning=10 / critical=2）判定
    let q_green = QuotaInfo::balance_only("B", 10.01, None, QuotaType::Credit, None);
    assert_eq!(q_green.status_level(&rules), StatusLevel::Green);

    // <= $10 → Yellow（边界含 10）
    let q_yellow_boundary = QuotaInfo::balance_only("B", 10.0, None, QuotaType::Credit, None);
    assert_eq!(q_yellow_boundary.status_level(&rules), StatusLevel::Yellow);

    let q_yellow = QuotaInfo::balance_only("B", 3.0, None, QuotaType::Credit, None);
    assert_eq!(q_yellow.status_level(&rules), StatusLevel::Yellow);

    // <= $2 → Red（边界含 2）
    let q_red_boundary = QuotaInfo::balance_only("B", 2.0, None, QuotaType::Credit, None);
    assert_eq!(q_red_boundary.status_level(&rules), StatusLevel::Red);

    let q_red = QuotaInfo::balance_only("B", 0.5, None, QuotaType::Credit, None);
    assert_eq!(q_red.status_level(&rules), StatusLevel::Red);

    let q_red_zero = QuotaInfo::balance_only("B", 0.0, None, QuotaType::Credit, None);
    assert_eq!(q_red_zero.status_level(&rules), StatusLevel::Red);
}

#[test]
fn test_threshold_measurement_units() {
    let credit = QuotaInfo::with_details("c", 98.0, 100.0, QuotaType::Credit, None);
    assert_eq!(
        credit.threshold_measurement(),
        Some(QuotaMeasurement {
            unit: QuotaThresholdUnit::Currency,
            remaining: 2.0,
            comparison_scale: 100.0,
        })
    );
    assert_eq!(
        credit.status_level(&QuotaRules::default()),
        StatusLevel::Red
    );

    let points = QuotaInfo::with_details("p", 80.0, 100.0, QuotaType::Points, None);
    assert_eq!(
        points.threshold_measurement(),
        Some(QuotaMeasurement {
            unit: QuotaThresholdUnit::Amount,
            remaining: 20.0,
            comparison_scale: 100.0,
        })
    );
    assert_eq!(
        points.status_level(&QuotaRules::default()),
        StatusLevel::Red
    );

    let points_full = QuotaInfo::with_details("p", 0.0, 100.0, QuotaType::Points, None);
    assert_eq!(
        points_full.status_level(&QuotaRules::default()),
        StatusLevel::Yellow
    );

    let balance = QuotaInfo::balance_only("B", 5.0, None, QuotaType::Points, None);
    assert_eq!(
        balance.threshold_measurement(),
        Some(QuotaMeasurement {
            unit: QuotaThresholdUnit::Amount,
            remaining: 5.0,
            comparison_scale: 5.0,
        })
    );
    assert_eq!(
        balance.status_level(&QuotaRules::default()),
        StatusLevel::Red
    );

    let invalid = QuotaInfo::with_details("g", 10.0, 0.0, QuotaType::General, None);
    assert!(invalid.threshold_measurement().is_none());
    assert_eq!(
        invalid.status_level(&QuotaRules::default()),
        StatusLevel::Green
    );
}

#[test]
fn count_quota_is_informational_only() {
    // 纯信息型数量：不参与阈值 / 状态 / 耗尽判定
    let q = QuotaInfo::balance_only(
        QuotaLabelSpec::LimitResetCredits,
        2.0,
        None,
        QuotaType::Count,
        None,
    );
    assert_eq!(q.stable_key, "limit-reset-credits");
    assert!(q.threshold_measurement().is_none());
    assert_eq!(q.status_level(&QuotaRules::default()), StatusLevel::Green);
    assert!(!q.is_depleted());
}

#[test]
fn test_measurement_comparison_scale_matches_unit() {
    let q = QuotaInfo::new("q", 999.9, 1000.0);
    let m = q.threshold_measurement().unwrap();
    assert_eq!(m.unit, QuotaThresholdUnit::Percentage);
    assert!((m.remaining - 0.01).abs() < 1e-9);
    assert!((m.comparison_scale - 100.0).abs() < 1e-9);

    let big = QuotaInfo::new("q", 999900.0, 1000000.0);
    let m_big = big.threshold_measurement().unwrap();
    assert_eq!(m_big.unit, QuotaThresholdUnit::Percentage);
    assert!((m_big.remaining - 0.01).abs() < 1e-9);
    assert!((m_big.comparison_scale - 100.0).abs() < 1e-9);

    let rules = QuotaRules {
        percentage: QuotaThresholds {
            warning: 1.0,
            critical: 0.01,
            notify: 0.01,
        },
        ..QuotaRules::default()
    };
    for (name, quota) in [("q", &q), ("big", &big)] {
        let m = quota.threshold_measurement().unwrap();
        let thresholds = rules.thresholds(m.unit);
        assert_eq!(thresholds.status_level(m), StatusLevel::Red, "{name}");
        assert!(thresholds.notify_threshold_reached(m), "{name}");
    }

    let points = QuotaInfo::with_details("p", 999.9, 1000.0, QuotaType::Points, None);
    let points_big = QuotaInfo::with_details("p", 999900.0, 1000000.0, QuotaType::Points, None);
    assert_eq!(
        points.threshold_measurement().unwrap().comparison_scale,
        1000.0
    );
    assert_eq!(
        points_big.threshold_measurement().unwrap().comparison_scale,
        1000000.0
    );
}

#[test]
fn test_balance_measurement_scale_ignores_used() {
    let q = QuotaInfo::balance_only("c", 3e-12, Some(1e9), QuotaType::Credit, None);
    let m = q.threshold_measurement().unwrap();
    assert_eq!(m.unit, QuotaThresholdUnit::Currency);
    assert!((m.comparison_scale - 3e-12).abs() < f64::EPSILON);

    let rules = QuotaRules {
        currency: QuotaThresholds {
            warning: 5e-12,
            critical: 2e-12,
            notify: 1e-12,
        },
        ..QuotaRules::default()
    };
    assert_eq!(q.status_level(&rules), StatusLevel::Yellow);
    assert!(!rules.currency.notify_threshold_reached(m));
}

#[test]
fn test_custom_rules_change_status_level() {
    let mut rules = QuotaRules::default();
    rules.set(
        QuotaThresholdUnit::Percentage,
        QuotaThresholds {
            warning: 90.0,
            critical: 60.0,
            notify: 40.0,
        },
    );
    let q = QuotaInfo::new("custom", 30.0, 100.0);
    assert_eq!(q.status_level(&rules), StatusLevel::Yellow);
}

// ========================================================================
// 边界条件测试
// ========================================================================

#[test]
fn test_edge_cases() {
    // limit 为 0
    let q_zero_limit = QuotaInfo::new("zero", 10.0, 0.0);
    assert_eq!(q_zero_limit.percentage(), 0.0);
    assert_eq!(q_zero_limit.percent_remaining(), 0.0);
    assert!(!q_zero_limit.is_depleted()); // limit 为 0 时不算耗尽

    // used 和 limit 都为 0
    let q_both_zero = QuotaInfo::new("both_zero", 0.0, 0.0);
    assert_eq!(q_both_zero.percentage(), 0.0);
    assert!(!q_both_zero.is_depleted());

    // 负数 used（理论上不应该出现，但测试健壮性）
    // percent_remaining 会返回 > 100（因为剩余量是负的负数）
    let q_negative = QuotaInfo::new("negative", -10.0, 100.0);
    assert_eq!(q_negative.percentage(), -10.0); // 返回负数百分比
                                                // 浮点数精度：使用 approx_eq
    assert!((q_negative.percent_remaining() - 110.0).abs() < 0.01); // 剩余 110%
}

#[test]
fn test_percentage_mode() {
    let q_pct = QuotaInfo::new("percentage", 50.0, 100.0);
    assert!(q_pct.is_percentage_mode());

    let q_real = QuotaInfo::new("real", 5.0, 10.0);
    assert!(!q_real.is_percentage_mode());
}

// ========================================================================
// ProviderStatus 构造测试
// ========================================================================

#[test]
fn provider_status_new_supports_builtin_provider_ids() {
    let metadata = make_test_metadata(ProviderKind::Claude);
    let status = ProviderStatus::new(ProviderId::BuiltIn(ProviderKind::Claude), metadata);

    assert_eq!(
        status.provider_id,
        ProviderId::BuiltIn(ProviderKind::Claude)
    );
    assert_eq!(status.kind(), ProviderKind::Claude);
    assert_eq!(status.metadata.kind, ProviderKind::Claude);
    assert_eq!(status.connection, ConnectionStatus::Disconnected);
}

#[test]
fn provider_status_new_supports_custom_provider_ids() {
    let provider_id = ProviderId::Custom("demo:cli".to_string());
    let metadata = make_test_metadata(ProviderKind::Custom);
    let status = ProviderStatus::new(provider_id.clone(), metadata);

    assert_eq!(status.provider_id, provider_id);
    assert_eq!(status.kind(), ProviderKind::Custom);
    assert_eq!(status.metadata.kind, ProviderKind::Custom);
    assert_eq!(status.connection, ConnectionStatus::Disconnected);
}

// ========================================================================
// mark_refresh_failed 状态转换测试
// ========================================================================

fn make_provider(connection: ConnectionStatus) -> ProviderStatus {
    make_test_provider(ProviderKind::Claude, connection)
}

#[test]
fn mark_refresh_failed_sets_update_status() {
    let mut p = make_provider(ConnectionStatus::Connected);
    let failure = ProviderFailure {
        reason: FailureReason::Timeout,
        advice: None,
        raw_detail: None,
    };
    p.mark_refresh_failed(failure.clone(), ErrorKind::NetworkError);
    assert_eq!(p.update_status, Some(UpdateStatus::Failed));
    assert_eq!(p.last_failure, Some(failure));
    assert_eq!(p.connection, ConnectionStatus::Error);
    assert_eq!(p.error_kind, ErrorKind::NetworkError);
}

#[test]
fn mark_refresh_failed_with_existing_quotas_stays_connected() {
    let mut p = make_provider(ConnectionStatus::Connected);
    p.quotas = vec![QuotaInfo::new("test", 50.0, 100.0)];
    p.mark_refresh_failed(
        ProviderFailure {
            reason: FailureReason::Timeout,
            advice: None,
            raw_detail: None,
        },
        ErrorKind::NetworkError,
    );
    // 有旧配额数据时应保持 Connected（展示陈旧数据）
    assert_eq!(p.connection, ConnectionStatus::Connected);
    assert_eq!(p.update_status, Some(UpdateStatus::Failed));
}

#[test]
fn provider_status_prefers_runtime_source_label_after_success() {
    let mut p = make_provider(ConnectionStatus::Disconnected);
    let data = RefreshData::quotas_only(vec![QuotaInfo::new("test", 1.0, 100.0)])
        .with_source_label("seat api");

    p.mark_refresh_succeeded(data, std::time::Instant::now());

    assert_eq!(p.source_label(), "seat api");
}

// ========================================================================
// mark_skipped 状态转换测试
// ========================================================================

#[test]
fn mark_skipped_with_existing_quotas_converges_to_connected() {
    let mut p = make_provider(ConnectionStatus::Refreshing);
    p.quotas = vec![QuotaInfo::new("test", 50.0, 100.0)];

    assert!(p.mark_skipped());
    // 有旧配额数据 → 收敛回 Connected（展示陈旧数据），不停留在 Refreshing
    assert_eq!(p.connection, ConnectionStatus::Connected);
}

#[test]
fn mark_skipped_without_quotas_converges_to_disconnected() {
    let mut p = make_provider(ConnectionStatus::Refreshing);

    assert!(p.mark_skipped());
    assert_eq!(p.connection, ConnectionStatus::Disconnected);
}

#[test]
fn mark_skipped_on_non_refreshing_is_noop() {
    for initial in [
        ConnectionStatus::Connected,
        ConnectionStatus::Disconnected,
        ConnectionStatus::Error,
    ] {
        let mut p = make_provider(initial);
        assert!(!p.mark_skipped(), "initial {:?} 不应变化", initial);
        assert_eq!(p.connection, initial);
    }
}

#[test]
fn mark_skipped_preserves_historical_failure_info() {
    let mut p = make_provider(ConnectionStatus::Refreshing);
    p.quotas = vec![QuotaInfo::new("test", 50.0, 100.0)];
    let failure = ProviderFailure {
        reason: FailureReason::Timeout,
        advice: None,
        raw_detail: None,
    };
    p.last_failure = Some(failure.clone());
    p.update_status = Some(UpdateStatus::Failed);
    p.error_kind = ErrorKind::NetworkError;

    assert!(p.mark_skipped());

    // 跳过不是一次失败，不应清空历史失败信息；仅收敛连接状态
    assert_eq!(p.connection, ConnectionStatus::Connected);
    assert_eq!(p.last_failure, Some(failure));
    assert_eq!(p.update_status, Some(UpdateStatus::Failed));
    assert_eq!(p.error_kind, ErrorKind::NetworkError);
}

// ========================================================================
// 身份守卫：bound_identity / identity_switched
// ========================================================================

fn refresh_data_with_email(email: &str) -> RefreshData {
    RefreshData {
        quotas: vec![QuotaInfo::new("session", 50.0, 100.0)],
        account_email: Some(email.to_string()),
        account_tier: None,
        source_label: None,
        rate_limit_resets: Default::default(),
    }
}

#[test]
fn first_observed_identity_binds_baseline() {
    let mut p = make_provider(ConnectionStatus::Disconnected);
    // 基线未绑定前，任何身份都不算切换
    assert!(!p.identity_would_switch(&refresh_data_with_email("b@x.com")));
    p.mark_refresh_succeeded(
        refresh_data_with_email("a@x.com"),
        std::time::Instant::now(),
    );
    assert_eq!(p.bound_identity.as_deref(), Some("a@x.com"));
    assert!(!p.identity_switched);
}

#[test]
fn different_observed_identity_flags_switch() {
    let mut p = make_provider(ConnectionStatus::Disconnected);
    p.mark_refresh_succeeded(
        refresh_data_with_email("a@x.com"),
        std::time::Instant::now(),
    );
    assert!(p.identity_would_switch(&refresh_data_with_email("b@x.com")));
    p.mark_refresh_succeeded(
        refresh_data_with_email("b@x.com"),
        std::time::Instant::now(),
    );
    assert!(p.identity_switched);
    // 基线不被覆盖
    assert_eq!(p.bound_identity.as_deref(), Some("a@x.com"));
}

#[test]
fn identity_guard_self_heals_when_login_returns() {
    let mut p = make_provider(ConnectionStatus::Disconnected);
    p.mark_refresh_succeeded(
        refresh_data_with_email("a@x.com"),
        std::time::Instant::now(),
    );
    p.mark_refresh_succeeded(
        refresh_data_with_email("b@x.com"),
        std::time::Instant::now(),
    );
    assert!(p.identity_switched);
    p.mark_refresh_succeeded(
        refresh_data_with_email("a@x.com"),
        std::time::Instant::now(),
    );
    assert!(!p.identity_switched);
}

#[test]
fn missing_identity_never_triggers_guard() {
    let mut p = make_provider(ConnectionStatus::Disconnected);
    let no_email = RefreshData::quotas_only(vec![QuotaInfo::new("session", 50.0, 100.0)]);
    p.mark_refresh_succeeded(no_email.clone(), std::time::Instant::now());
    p.mark_refresh_succeeded(no_email, std::time::Instant::now());
    assert!(p.bound_identity.is_none());
    assert!(!p.identity_switched);
}
