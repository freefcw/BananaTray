use super::super::*;
use super::common::*;
use crate::application::{overview_view_state, OverviewItemStatus};
use crate::history::{
    HistoryRange, HistoryReady, HistoryReadyState, HistorySegment, HistorySeries, HistoryUnit,
    HistoryYKind, SeriesPoint,
};
use crate::models::{
    FailureReason, NavTab, PopupLayout, ProviderCapability, ProviderFailure, ProviderKind,
    QuotaInfo, QuotaType, RateLimitReset, RateLimitResetSnapshot,
};

#[test]
fn popup_height_missing_provider_returns_min() {
    let store = make_store(&[]);
    let nav = make_nav(ProviderKind::Claude);
    let settings = AppSettings::default();

    let h = compute_popup_height(&nav, &store, &settings);
    assert_eq!(h, crate::models::PopupLayout::MIN_HEIGHT);
}

#[test]
fn popup_height_empty_quotas_with_dashboard() {
    // make_test_provider 有 dashboard_url，无 account_email → show_dashboard = true
    let store = make_store(&[ProviderKind::Claude]);
    let nav = make_nav(ProviderKind::Claude);
    let settings = AppSettings::default();

    let h = compute_popup_height(&nav, &store, &settings);
    let expected = crate::models::compute_popup_height_detailed(
        1,
        true,
        false,
        crate::models::QuotaCardStyle::Bar,
    );
    assert_eq!(h, expected);
}

#[test]
fn popup_height_adds_reset_card_without_changing_quota_slots() {
    let nav = make_nav(ProviderKind::Codex);
    let settings = AppSettings::default();
    let mut provider = make_provider(ProviderKind::Codex);
    provider.connection = crate::models::ConnectionStatus::Connected;
    provider.quotas = vec![QuotaInfo::new("session", 10.0, 100.0)];
    let store = ProviderStore {
        providers: vec![provider.clone()],
    };
    let without = compute_popup_height(&nav, &store, &settings);

    provider.rate_limit_resets = RateLimitResetSnapshot {
        available_count: Some(1),
        details_known: true,
        resets: vec![RateLimitReset {
            reset_type: "codex_rate_limits".into(),
            title: Some("Full reset".into()),
            granted_at_secs: Some(1_735_689_600),
            expires_at_secs: Some(crate::utils::time_utils::now_epoch_secs() + 86_400),
        }],
    };
    let mut store = ProviderStore {
        providers: vec![provider],
    };
    let with_reset = compute_popup_height(&nav, &store, &settings);
    let extra = crate::models::reset_popup_extra(1, false);
    assert!((with_reset - without - extra).abs() < f32::EPSILON);

    store.providers[0].rate_limit_resets.resets[0].expires_at_secs =
        Some(crate::utils::time_utils::now_epoch_secs() - 1);
    assert_eq!(compute_popup_height(&nav, &store, &settings), without);
}

#[test]
fn popup_height_uses_last_provider_on_overview_tab() {
    let store = make_store(&[ProviderKind::Claude]);
    let nav = NavigationState {
        active_tab: NavTab::Overview,
        last_provider_id: pid(ProviderKind::Claude),
        prev_active_tab: None,
        generation: 0,
    };
    let settings = AppSettings::default();

    let h = compute_popup_height(&nav, &store, &settings);
    let expected = crate::models::compute_popup_height_detailed(
        1,
        true,
        false,
        crate::models::QuotaCardStyle::Bar,
    );
    assert_eq!(h, expected);
}

#[test]
fn popup_height_with_visible_quotas() {
    let mut store = make_store(&[ProviderKind::Claude]);
    let p = store.find_by_id_mut(&pid(ProviderKind::Claude)).unwrap();
    p.quotas = vec![
        QuotaInfo::new("Session", 50.0, 100.0),
        QuotaInfo::new("Weekly", 20.0, 100.0),
    ];

    let nav = make_nav(ProviderKind::Claude);
    let settings = AppSettings::default();

    let h = compute_popup_height(&nav, &store, &settings);
    let expected = crate::models::compute_popup_height_detailed(
        2,
        true,
        false,
        crate::models::QuotaCardStyle::Bar,
    );
    assert_eq!(h, expected);
}

#[test]
fn popup_height_all_quotas_hidden_shows_one_card() {
    let mut store = make_store(&[ProviderKind::Claude]);
    let p = store.find_by_id_mut(&pid(ProviderKind::Claude)).unwrap();
    p.quotas = vec![QuotaInfo::with_details(
        "Session",
        50.0,
        100.0,
        QuotaType::Session,
        None,
    )];

    let nav = make_nav(ProviderKind::Claude);
    let mut settings = AppSettings::default();
    settings
        .provider
        .toggle_quota_visibility(&pid(ProviderKind::Claude), "session".to_string());

    let h = compute_popup_height(&nav, &store, &settings);
    // 全部隐藏时至少预留 1 个卡片高度，dashboard 仍可见
    let expected = crate::models::compute_popup_height_detailed(
        1,
        true,
        false,
        crate::models::QuotaCardStyle::Bar,
    );
    assert_eq!(h, expected);
}

#[test]
fn popup_height_account_info_hides_dashboard_row() {
    // 有 account_email 时 show_account_info=true，dashboard_row 互斥隐藏
    let mut store = make_store(&[ProviderKind::Claude]);
    let p = store.find_by_id_mut(&pid(ProviderKind::Claude)).unwrap();
    p.account_email = Some("user@example.com".to_string());

    let nav = make_nav(ProviderKind::Claude);
    let settings = AppSettings::default();

    let h = compute_popup_height(&nav, &store, &settings);
    // account_info 可见时 dashboard_row 被互斥隐藏
    let expected = crate::models::compute_popup_height_detailed(
        1,
        false,
        true,
        crate::models::QuotaCardStyle::Bar,
    );
    assert_eq!(h, expected);
}

// ── Overview 面板高度（走 AppSession::popup_height 的真实分支）──
// AppSession::new 在 show_overview 默认开启时就落在 Overview tab

#[test]
fn popup_height_overview_single_provider_has_no_dead_space() {
    let store = make_store(&[ProviderKind::Claude]);
    // Overview 分支只统计已启用 Provider
    let session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);
    assert_eq!(session.nav.active_tab, NavTab::Overview);

    let h = session.popup_height();

    assert_eq!(h, crate::models::PopupLayout::MIN_OVERVIEW_HEIGHT);
    assert_eq!(
        h,
        crate::models::PopupLayout::FIXED_HEIGHT + crate::models::PopupLayout::OVERVIEW_ITEM_HEIGHT
    );
}

/// 展开态要让窗口长高，否则展开的内容会被压在折叠高度里滚动
#[test]
fn popup_height_overview_grows_when_expanded() {
    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].connection = crate::models::ConnectionStatus::Connected;
    store.providers[0].quotas = vec![
        QuotaInfo::new("session", 10.0, 100.0),
        QuotaInfo::new("weekly", 20.0, 100.0),
        QuotaInfo::new("monthly", 30.0, 100.0),
    ];
    let mut session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);

    let collapsed = session.popup_height();

    session.toggle_overview_expanded(&pid(ProviderKind::Claude));
    let expanded = session.popup_height();

    assert_eq!(
        expanded,
        crate::models::PopupLayout::FIXED_HEIGHT
            + crate::models::PopupLayout::overview_multi_item_height(3)
    );
    assert!(expanded > collapsed);
}

/// 展开态只按可见配额算行数，隐藏的配额不占高度
#[test]
fn popup_height_overview_expansion_ignores_hidden_quotas() {
    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].connection = crate::models::ConnectionStatus::Connected;
    store.providers[0].quotas = vec![
        QuotaInfo::new("session", 10.0, 100.0),
        QuotaInfo::new("weekly", 20.0, 100.0),
    ];
    let mut settings = make_settings(&[ProviderKind::Claude]);
    settings
        .provider
        .toggle_quota_visibility(&pid(ProviderKind::Claude), "weekly".to_string());
    let mut session = AppSession::new(settings, store.providers);
    session.toggle_overview_expanded(&pid(ProviderKind::Claude));

    let h = session.popup_height();

    // 只剩 1 个可见配额 → 退回单行卡片高度
    assert_eq!(h, crate::models::PopupLayout::MIN_OVERVIEW_HEIGHT);
}

/// 刷新和断开状态只渲染一行提示，即使缓存配额和展开记忆仍然存在
#[test]
fn popup_height_overview_status_rows_ignore_cached_expansion() {
    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].connection = crate::models::ConnectionStatus::Connected;
    store.providers[0].quotas = vec![
        QuotaInfo::new("session", 10.0, 100.0),
        QuotaInfo::new("weekly", 20.0, 100.0),
        QuotaInfo::new("monthly", 30.0, 100.0),
    ];
    let provider_id = pid(ProviderKind::Claude);
    let mut session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);
    session.toggle_overview_expanded(&provider_id);

    session.provider_store.mark_refreshing_by_id(&provider_id);
    assert!(matches!(
        overview_view_state(&session).items[0].status,
        OverviewItemStatus::Refreshing
    ));
    assert_eq!(
        session.popup_height(),
        crate::models::PopupLayout::MIN_OVERVIEW_HEIGHT
    );

    session
        .provider_store
        .find_by_id_mut(&provider_id)
        .unwrap()
        .mark_unavailable(ProviderFailure {
            reason: FailureReason::Unavailable,
            advice: None,
            raw_detail: None,
        });
    assert!(matches!(
        overview_view_state(&session).items[0].status,
        OverviewItemStatus::Disconnected
    ));
    assert_eq!(
        session.popup_height(),
        crate::models::PopupLayout::MIN_OVERVIEW_HEIGHT
    );
}

/// 不参与监控的 Provider 始终渲染单行说明，不受缓存配额和展开记忆影响
#[test]
fn popup_height_overview_non_monitorable_card_stays_single_row() {
    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].connection = crate::models::ConnectionStatus::Connected;
    store.providers[0].provider_capability = ProviderCapability::Informational;
    store.providers[0].quotas = vec![
        QuotaInfo::new("session", 10.0, 100.0),
        QuotaInfo::new("weekly", 20.0, 100.0),
    ];
    let provider_id = pid(ProviderKind::Claude);
    let mut session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);
    session.toggle_overview_expanded(&provider_id);

    assert!(matches!(
        overview_view_state(&session).items[0].status,
        OverviewItemStatus::Error { .. }
    ));
    assert_eq!(
        session.popup_height(),
        crate::models::PopupLayout::MIN_OVERVIEW_HEIGHT
    );
}

fn line_series(key: &str, points: usize) -> HistorySeries {
    HistorySeries {
        quota_key: key.to_string(),
        label_spec_json: "{}".to_string(),
        segments: vec![HistorySegment {
            unit: HistoryUnit::Percentage,
            y_kind: HistoryYKind::MeteredUsed,
            points: (0..points)
                .map(|i| SeriesPoint {
                    bucket_start_ms: i as i64,
                    y: 40.0,
                    limit: None,
                    gap_before: false,
                })
                .collect(),
        }],
        period: None,
    }
}

fn ready_charts(series: Vec<HistorySeries>) -> HistoryReady {
    HistoryReady {
        range: HistoryRange::Last24Hours,
        axis_start_ms: 0,
        axis_end_ms: 1,
        state: HistoryReadyState::Charts(series),
    }
}

/// 只有当前 provider 页上、可见配额里、至少两个点的折线才把窗口加高。
#[test]
fn popup_height_grows_only_for_embedded_history_lines() {
    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].quotas = vec![
        QuotaInfo::new("Session", 50.0, 100.0),
        QuotaInfo::new("Weekly", 20.0, 100.0),
    ];
    let mut session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));
    let two_cards = session.popup_height();

    session.popup_history_ui.load = HistoryLoadState::Ready {
        provider_id: pid(ProviderKind::Claude),
        request_id: 1,
        ready: ready_charts(vec![
            line_series("session", 3),
            line_series("weekly", 1),
            line_series("other", 4),
        ]),
    };
    assert_eq!(
        session.popup_height(),
        two_cards + PopupLayout::CARD_HISTORY_EXTRA
    );

    session
        .settings
        .provider
        .toggle_quota_visibility(&pid(ProviderKind::Claude), "session".to_string());
    assert_eq!(
        session.popup_height(),
        crate::models::compute_popup_height_detailed(
            1,
            true,
            false,
            crate::models::QuotaCardStyle::Bar
        )
    );

    session
        .settings
        .provider
        .toggle_quota_visibility(&pid(ProviderKind::Claude), "session".to_string());
    session.provider_store.providers[0].connection = crate::models::ConnectionStatus::Refreshing;
    assert_eq!(session.popup_height(), two_cards);

    session.nav.active_tab = NavTab::Overview;
    session.provider_store.providers[0].connection = crate::models::ConnectionStatus::Connected;
    assert_eq!(
        session.popup_height(),
        crate::models::compute_popup_height_for_overview(&[1])
    );
}

/// 圆圈样式把折线放在圆环右侧，详情在顶栏，不再为折线加高窗口。
#[test]
fn popup_height_ring_style_keeps_history_inside_the_card() {
    use crate::models::{QuotaCardStyle, QuotaDetailSpec, QuotaLabelSpec};

    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].quotas = vec![
        QuotaInfo::with_details(
            QuotaLabelSpec::Session,
            50.0,
            100.0,
            QuotaType::Session,
            Some(QuotaDetailSpec::ResetAt {
                epoch_secs: 1_800_000_000,
            }),
        ),
        QuotaInfo::balance_only_with_key(
            "credit",
            QuotaLabelSpec::Credits,
            62500.0,
            None,
            QuotaType::Points,
            None,
        ),
    ];
    let mut session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));
    let bar_height = session.popup_height();
    session.settings.display.quota_card_style = QuotaCardStyle::Ring;
    assert_eq!(session.popup_height(), bar_height);

    session.popup_history_ui.load = HistoryLoadState::Ready {
        provider_id: pid(ProviderKind::Claude),
        request_id: 1,
        ready: ready_charts(vec![line_series("session", 3), line_series("credit", 3)]),
    };

    assert_eq!(session.popup_height(), bar_height);
}

/// 点开放大只替换折线那块，折线变成一张卡高，窗口按差值加高；没有折线的 key 不加高。
#[test]
fn popup_height_expanded_chart_grows_by_replaced_block() {
    use crate::models::QuotaCardStyle;

    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].quotas = vec![QuotaInfo::new("Session", 50.0, 100.0)];
    let id = pid(ProviderKind::Claude);
    let mut session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);
    session.nav.active_tab = NavTab::Provider(id.clone());
    session.popup_history_ui.load = HistoryLoadState::Ready {
        provider_id: id.clone(),
        request_id: 1,
        ready: ready_charts(vec![line_series("session", 3)]),
    };
    let collapsed = session.popup_height();

    session.toggle_history_chart_expanded(&id, "session");
    assert_eq!(session.popup_height(), collapsed + 65.0);

    // 放大标记指向一条当前没有折线的配额时不加高。
    session.toggle_history_chart_expanded(&id, "session");
    session.toggle_history_chart_expanded(&id, "no-chart");
    assert_eq!(session.popup_height(), collapsed);

    // 圆圈样式平时不因折线加高，点开后圆环那行换成一张卡高的折线。
    session.settings.display.quota_card_style = QuotaCardStyle::Ring;
    let ring_collapsed = session.popup_height();
    assert_eq!(ring_collapsed, collapsed - PopupLayout::CARD_HISTORY_EXTRA);
    session.toggle_history_chart_expanded(&id, "session");
    assert_eq!(session.popup_height(), ring_collapsed + 49.0);
}

/// 省空间样式平时不画折线、历史就绪不加高；点开某个有折线的 key 后该配额
/// 下方追加折线，窗口按 `CARD_HISTORY_EXTRA` 加高；标记指向无折线的 key 不加高。
#[test]
fn popup_height_compact_family_expands_history_in_place() {
    use crate::models::QuotaCardStyle;

    for style in [
        QuotaCardStyle::Compact,
        QuotaCardStyle::Cozy,
        QuotaCardStyle::TwoLine,
        QuotaCardStyle::Mini,
    ] {
        let mut store = make_store(&[ProviderKind::Claude]);
        store.providers[0].quotas = vec![
            QuotaInfo::new("Session", 50.0, 100.0),
            QuotaInfo::new("Weekly", 20.0, 100.0),
        ];
        let mut session = AppSession::new(make_settings(&[ProviderKind::Claude]), store.providers);
        session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));
        session.settings.display.quota_card_style = style;

        let id = pid(ProviderKind::Claude);
        let base = crate::models::compute_popup_height_detailed(2, true, false, style);
        assert_eq!(session.popup_height(), base, "{style:?}");

        // 折线就绪不加高：平时不画。
        session.popup_history_ui.load = HistoryLoadState::Ready {
            provider_id: id.clone(),
            request_id: 1,
            ready: ready_charts(vec![line_series("session", 3)]),
        };
        assert_eq!(session.popup_height(), base, "{style:?}");

        // 点开有折线的配额：按 CARD_HISTORY_EXTRA 加高。
        session.toggle_history_chart_expanded(&id, "session");
        assert_eq!(
            session.popup_height(),
            base + PopupLayout::CARD_HISTORY_EXTRA,
            "{style:?}"
        );

        // 放大标记指向无折线的配额时不加高。
        session.toggle_history_chart_expanded(&id, "session");
        session.toggle_history_chart_expanded(&id, "no-chart");
        assert_eq!(session.popup_height(), base, "{style:?}");
    }
}

/// 紧凑样式下空态页（全部配额被隐藏）渲染的是 ~100px 空态卡，
/// 高度仍按一张大卡位预留，不会被压成 44px 单行紧凑卡。
#[test]
fn popup_height_compact_empty_state_uses_card_slot() {
    use crate::models::QuotaCardStyle;

    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].quotas = vec![QuotaInfo::with_details(
        "Session",
        50.0,
        100.0,
        QuotaType::Session,
        None,
    )];
    let mut settings = make_settings(&[ProviderKind::Claude]);
    settings.display.quota_card_style = QuotaCardStyle::Compact;
    settings
        .provider
        .toggle_quota_visibility(&pid(ProviderKind::Claude), "session".to_string());
    let mut session = AppSession::new(settings, store.providers);
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));

    let expected =
        crate::models::compute_popup_height_detailed(0, true, false, QuotaCardStyle::Compact);
    assert_eq!(session.popup_height(), expected);
    assert!(expected >= PopupLayout::FIXED_HEIGHT + PopupLayout::CARD_HEIGHT);
}

/// 紧凑样式 + 刷新中：渲染的是 ~147px spinner 卡而非紧凑行卡，
/// 高度按大卡位预留（Bar/Ring 保持按配额数预留的既有语义）。
#[test]
fn popup_height_compact_refreshing_reserves_card_slot() {
    use crate::models::QuotaCardStyle;

    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].quotas = vec![
        QuotaInfo::new("Session", 50.0, 100.0),
        QuotaInfo::new("Weekly", 20.0, 100.0),
    ];
    store.providers[0].connection = crate::models::ConnectionStatus::Refreshing;
    let mut settings = make_settings(&[ProviderKind::Claude]);
    settings.display.quota_card_style = QuotaCardStyle::Compact;
    let mut session = AppSession::new(settings, store.providers);
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));

    let expected =
        crate::models::compute_popup_height_detailed(0, true, false, QuotaCardStyle::Compact);
    assert_eq!(session.popup_height(), expected);
    assert!(expected >= PopupLayout::FIXED_HEIGHT + PopupLayout::CARD_HEIGHT);
}

/// Provider 级样式覆盖影响 popup 高度：覆盖为紧凑时按合并卡算，
/// 全局样式仍作用于没有覆盖的 provider。
#[test]
fn popup_height_uses_provider_card_style_override() {
    use crate::models::QuotaCardStyle;

    let mut store = make_store(&[ProviderKind::Claude, ProviderKind::Gemini]);
    for provider in &mut store.providers {
        provider.quotas = vec![
            QuotaInfo::new("Session", 50.0, 100.0),
            QuotaInfo::new("Weekly", 20.0, 100.0),
        ];
    }
    // Gemini 多一条配额，让 Bar 原始高度越过 MIN_HEIGHT 钳位。
    store.providers[1]
        .quotas
        .push(QuotaInfo::new("Extra", 30.0, 100.0));
    let mut settings = make_settings(&[ProviderKind::Claude, ProviderKind::Gemini]);
    settings.display.quota_card_style = QuotaCardStyle::Bar;
    settings
        .provider
        .set_quota_card_style_override(&pid(ProviderKind::Claude), Some(QuotaCardStyle::Compact));
    let mut session = AppSession::new(settings, store.providers);

    // 覆盖为紧凑的 Claude：两行合并卡。
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));
    let expected_compact =
        crate::models::compute_popup_height_detailed(2, true, false, QuotaCardStyle::Compact);
    assert_eq!(session.popup_height(), expected_compact);

    // 无覆盖的 Gemini：仍按全局 Bar 三张大卡。
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Gemini));
    let expected_bar =
        crate::models::compute_popup_height_detailed(3, true, false, QuotaCardStyle::Bar);
    assert_eq!(session.popup_height(), expected_bar);
}

/// 当合并卡 / 迷你卡在非刷新态已达到或超过 `CARD_HEIGHT` 时，刷新中保持原有高度，
/// 不在刷新瞬间先缩回 `129px` 再弹回。
#[test]
fn popup_height_refreshing_does_not_shrink_tall_compact_or_mini_layouts() {
    use crate::models::QuotaCardStyle;

    for (style, count) in [
        (QuotaCardStyle::Compact, 5usize),
        (QuotaCardStyle::Cozy, 3usize),
        (QuotaCardStyle::TwoLine, 3usize),
        (QuotaCardStyle::Mini, 3usize),
    ] {
        let mut store = make_store(&[ProviderKind::Claude]);
        store.providers[0].quotas = (0..count)
            .map(|i| QuotaInfo::new(format!("Q{i}"), 50.0, 100.0))
            .collect();
        let mut settings = make_settings(&[ProviderKind::Claude]);
        settings.display.quota_card_style = style;
        let mut session = AppSession::new(settings, store.providers);
        session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));

        let steady = session.popup_height();
        session.provider_store.providers[0].connection =
            crate::models::ConnectionStatus::Refreshing;
        assert_eq!(
            session.popup_height(),
            steady,
            "{style:?} ({count} quotas) 刷新时不应缩窗"
        );
    }

    // 反例：Mini 仅 2 张小卡 (120px < 129px)，spinner 装不下，仍按大卡位预留。
    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].quotas = vec![
        QuotaInfo::new("Q0", 50.0, 100.0),
        QuotaInfo::new("Q1", 50.0, 100.0),
    ];
    store.providers[0].connection = crate::models::ConnectionStatus::Refreshing;
    let mut settings = make_settings(&[ProviderKind::Claude]);
    settings.display.quota_card_style = QuotaCardStyle::Mini;
    let mut session = AppSession::new(settings, store.providers);
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));
    let expected =
        crate::models::compute_popup_height_detailed(0, true, false, QuotaCardStyle::Mini);
    assert_eq!(session.popup_height(), expected);
}

/// 仅剩的 Provider 被禁用后 `active_tab` 仍停留其详情页，渲染启用引导卡而非配额卡，
/// 窗口高度应按 `MIN_HEIGHT` 兜底，不能被紧凑样式压扁到 `MIN_COMPACT_HEIGHT`。
#[test]
fn popup_height_disabled_provider_with_compact_style_keeps_min_height() {
    use crate::models::QuotaCardStyle;

    let mut store = make_store(&[ProviderKind::Claude]);
    store.providers[0].quotas = vec![QuotaInfo::new("Session", 50.0, 100.0)];
    let mut settings = AppSettings::default();
    settings.display.quota_card_style = QuotaCardStyle::Compact;
    let mut session = AppSession::new(settings, store.providers);
    session.nav.active_tab = NavTab::Provider(pid(ProviderKind::Claude));

    assert_eq!(session.popup_height(), PopupLayout::MIN_HEIGHT);
}
