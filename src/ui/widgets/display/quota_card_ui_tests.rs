//! GPUI mock-window 回归：配额卡内嵌折线放大前后的实测高度差与 `PopupLayout` 模型一致。
//! 跑法：`just test-popup-ui`（需要 `ui-tests` feature）。

use super::{
    render_compact_quota_card, render_cozy_quota_card, render_mini_quota_card, render_quota_card,
    render_twoline_quota_card, CompactQuotaRow, QuotaCardHistory,
};
use crate::application::{
    HistoryChartAxisView, HistoryChartView, HistoryLineView, HistoryPointView, HistorySegmentView,
    QuotaDisplayViewState,
};
use crate::history::HistoryUnit;
use crate::i18n::test_locale_guard;
use crate::models::{
    PopupLayout, QuotaCardStyle, QuotaDetailSpec, QuotaDisplayMode, QuotaInfo, QuotaLabelSpec,
    QuotaType, StatusLevel,
};
use crate::theme::Theme;
use gpui::{
    div, point, px, Context, Entity, InteractiveElement, IntoElement, Modifiers, ParentElement,
    Render, Styled, TestAppContext, VisualTestContext, Window,
};
use std::cell::Cell;
use std::rc::Rc;

/// 卡片渲染外层固定宽度，对齐弹窗内容区。
const CARD_TEST_WIDTH: f32 = 348.0;

struct CardHarness {
    style: QuotaCardStyle,
    quota_view: QuotaDisplayViewState,
    chart: Option<HistoryChartView>,
    expanded: bool,
    toggles: Option<Rc<Cell<usize>>>,
    hides: Option<Rc<Cell<usize>>>,
}

fn counter_handler(counter: Rc<Cell<usize>>) -> super::QuotaChartToggleHandler {
    Box::new(
        move |_: &gpui::MouseDownEvent, _: &mut Window, _: &mut gpui::App| {
            counter.set(counter.get() + 1);
        },
    )
}

fn counter_hide_handler(counter: Rc<Cell<usize>>) -> super::QuotaHideHandler {
    Box::new(
        move |_: &gpui::MouseDownEvent, _: &mut Window, _: &mut gpui::App| {
            counter.set(counter.get() + 1);
        },
    )
}

impl Render for CardHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let history = self.chart.as_ref().map(|chart| QuotaCardHistory {
            chart,
            expanded: self.expanded,
            on_toggle: self.toggles.clone().map(counter_handler),
        });
        let on_hide = self.hides.clone().map(counter_hide_handler);
        div().size_full().child(
            div()
                .w(px(CARD_TEST_WIDTH))
                .debug_selector(|| "quota-card-under-test".to_string())
                .child(render_quota_card(
                    &self.quota_view,
                    &theme,
                    0,
                    QuotaDisplayMode::Remaining,
                    self.style,
                    history,
                    on_hide,
                )),
        )
    }
}

fn quota_view() -> QuotaDisplayViewState {
    QuotaDisplayViewState {
        quota: QuotaInfo::with_details(
            QuotaLabelSpec::Session,
            50.0,
            100.0,
            QuotaType::Session,
            Some(QuotaDetailSpec::ResetAt {
                epoch_secs: 1_800_000_000,
            }),
        ),
        label: "Session".to_string(),
        detail: "Resets in 2 days".to_string(),
        status_level: StatusLevel::Green,
        hideable: false,
    }
}

fn chart_view() -> HistoryChartView {
    HistoryChartView {
        quota_key: "session".to_string(),
        title: "Session".to_string(),
        lines: vec![HistoryLineView {
            quota_key: "session".to_string(),
            title: "Session".to_string(),
            color_index: 0,
            segments: vec![HistorySegmentView {
                unit: HistoryUnit::Percentage,
                points: vec![
                    HistoryPointView {
                        at_ms: 0,
                        y: 40.0,
                        x_ratio: 0.0,
                        y_ratio: 0.4,
                        gap_before: false,
                    },
                    HistoryPointView {
                        at_ms: 1,
                        y: 60.0,
                        x_ratio: 1.0,
                        y_ratio: 0.6,
                        gap_before: false,
                    },
                ],
            }],
        }],
        axis: HistoryChartAxisView {
            y_label: "%".to_string(),
            y_max: "100%".to_string(),
            y_min: "0%".to_string(),
            x_start: "00:00".to_string(),
            x_end: "23:59".to_string(),
            x_start_ms: 0,
            x_end_ms: 1,
        },
        period: None,
    }
}

fn measured_card_height(
    cx: &mut TestAppContext,
    style: QuotaCardStyle,
    chart: Option<&HistoryChartView>,
    expanded: bool,
) -> f32 {
    let chart = chart.cloned();
    let (_harness, cx): (Entity<CardHarness>, &mut VisualTestContext) =
        cx.add_window_view(move |_, _| CardHarness {
            style,
            quota_view: quota_view(),
            chart,
            expanded,
            toggles: None,
            hides: None,
        });
    cx.update(|window, cx| window.draw(cx).clear());
    let bounds = cx
        .debug_bounds("quota-card-under-test")
        .expect("missing debug bounds for quota-card-under-test");
    f32::from(bounds.size.height)
}

/// 线条样式：平时折线在卡片底部多加 `CARD_HISTORY_EXTRA`；
/// 放大只替换底部折线那块，再多出 `expanded_history_extra(false)`。
#[gpui::test]
fn quota_card_bar_height_matches_popup_layout(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let chart = chart_view();
    let no_chart = measured_card_height(cx, QuotaCardStyle::Bar, None, false);
    let collapsed = measured_card_height(cx, QuotaCardStyle::Bar, Some(&chart), false);
    let expanded = measured_card_height(cx, QuotaCardStyle::Bar, Some(&chart), true);

    let chart_extra = collapsed - no_chart;
    let expand_extra = expanded - collapsed;
    assert!(
        (chart_extra - PopupLayout::CARD_HISTORY_EXTRA).abs() <= 0.5,
        "bar collapsed extra {chart_extra}, expect {}",
        PopupLayout::CARD_HISTORY_EXTRA
    );
    assert!(
        (expand_extra - PopupLayout::expanded_history_extra(false)).abs() <= 0.5,
        "bar expand extra {expand_extra}, expect {}",
        PopupLayout::expanded_history_extra(false)
    );
}

/// 圆圈样式：平时折线在圆环右侧不占新高度；放大把圆环那行换成一张卡高的折线，
/// 多出 `expanded_history_extra(true)`。
#[gpui::test]
fn quota_card_ring_height_matches_popup_layout(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let chart = chart_view();
    let no_chart = measured_card_height(cx, QuotaCardStyle::Ring, None, false);
    let collapsed = measured_card_height(cx, QuotaCardStyle::Ring, Some(&chart), false);
    let expanded = measured_card_height(cx, QuotaCardStyle::Ring, Some(&chart), true);

    let chart_extra = collapsed - no_chart;
    let expand_extra = expanded - collapsed;
    assert!(
        chart_extra.abs() <= 0.5,
        "ring collapsed extra {chart_extra}, expect 0"
    );
    assert!(
        (expand_extra - PopupLayout::expanded_history_extra(true)).abs() <= 0.5,
        "ring expand extra {expand_extra}, expect {}",
        PopupLayout::expanded_history_extra(true)
    );
}

struct CompactHarness {
    style: QuotaCardStyle,
    quota_views: Vec<QuotaDisplayViewState>,
    width: f32,
    chart: Option<HistoryChartView>,
    expanded: bool,
    toggles: Option<Rc<Cell<usize>>>,
    hides: Option<Rc<Cell<usize>>>,
    /// `false` 时即使有 chart 也不挂 `on_toggle`（设置页预览场景）。
    clickable: bool,
}

impl Render for CompactHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let rows: Vec<_> = self
            .quota_views
            .iter()
            .map(|quota_view| {
                let history = self
                    .chart
                    .as_ref()
                    .filter(|chart| chart.quota_key == quota_view.quota.stable_key)
                    .map(|chart| QuotaCardHistory {
                        chart,
                        expanded: self.expanded,
                        on_toggle: self
                            .toggles
                            .clone()
                            .filter(|_| self.clickable)
                            .map(counter_handler),
                    });
                CompactQuotaRow {
                    quota_view,
                    on_hide: quota_view.hideable.then(|| {
                        self.hides.clone().map_or_else(
                            || {
                                Box::new(
                                    |_: &gpui::MouseDownEvent,
                                     _: &mut Window,
                                     _: &mut gpui::App| {},
                                ) as super::QuotaHideHandler
                            },
                            counter_hide_handler,
                        )
                    }),
                    history,
                }
            })
            .collect();
        // 迷你卡逐条渲染并加卡间 spacer，其余合并卡样式一张卡装全部行。
        let content = match self.style {
            QuotaCardStyle::Mini => {
                let mut cards = div().flex_col();
                for (i, row) in rows.into_iter().enumerate() {
                    if i > 0 {
                        cards = cards.child(div().h(px(PopupLayout::CARD_SPACER)));
                    }
                    cards = cards.child(render_mini_quota_card(
                        row,
                        &theme,
                        QuotaDisplayMode::Remaining,
                    ));
                }
                cards.into_any_element()
            }
            QuotaCardStyle::Cozy => {
                render_cozy_quota_card(rows, &theme, QuotaDisplayMode::Remaining)
            }
            QuotaCardStyle::TwoLine => {
                render_twoline_quota_card(rows, &theme, QuotaDisplayMode::Remaining)
            }
            QuotaCardStyle::Compact => {
                render_compact_quota_card(rows, &theme, QuotaDisplayMode::Remaining)
            }
            QuotaCardStyle::Bar | QuotaCardStyle::Ring => {
                unreachable!("CompactHarness only exercises compact/mini card family")
            }
        };
        div().size_full().child(
            div()
                .w(px(self.width))
                .debug_selector(|| "quota-card-under-test".to_string())
                .child(content),
        )
    }
}

fn measured_compact_height(cx: &mut TestAppContext, style: QuotaCardStyle, rows: usize) -> f32 {
    let quota_views = (0..rows)
        .map(|i| QuotaDisplayViewState {
            quota: QuotaInfo::with_details(
                format!("quota-{i}"),
                50.0,
                100.0,
                QuotaType::Session,
                Some(QuotaDetailSpec::ResetAt {
                    epoch_secs: 1_800_000_000,
                }),
            ),
            label: format!("Quota {i}"),
            detail: "Resets in 2 days".to_string(),
            status_level: StatusLevel::Green,
            hideable: false,
        })
        .collect();
    let (_harness, cx): (Entity<CompactHarness>, &mut VisualTestContext) =
        cx.add_window_view(move |_, _| CompactHarness {
            style,
            quota_views,
            width: CARD_TEST_WIDTH,
            chart: None,
            expanded: false,
            toggles: None,
            hides: None,
            clickable: true,
        });
    cx.update(|window, cx| window.draw(cx).clear());
    let bounds = cx
        .debug_bounds("quota-card-under-test")
        .expect("missing debug bounds for quota-card-under-test");
    f32::from(bounds.size.height)
}

/// 紧凑样式：一张卡装 n 行配额，实测高度与 `compact_card_height(n)` 一致。
#[gpui::test]
fn quota_card_compact_height_matches_popup_layout(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for rows in [1usize, 3, 5] {
        let measured = measured_compact_height(cx, QuotaCardStyle::Compact, rows);
        let expected = PopupLayout::compact_card_height(rows);
        assert!(
            (measured - expected).abs() <= 0.5,
            "compact card {rows} rows: measured {measured}, expect {expected}"
        );
    }
}

/// 宽松样式：实测高度与 `cozy_card_height(n)` 一致。
#[gpui::test]
fn quota_card_cozy_height_matches_popup_layout(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for rows in [1usize, 3, 5] {
        let measured = measured_compact_height(cx, QuotaCardStyle::Cozy, rows);
        let expected = PopupLayout::cozy_card_height(rows);
        assert!(
            (measured - expected).abs() <= 0.5,
            "cozy card {rows} rows: measured {measured}, expect {expected}"
        );
    }
}

/// 双行样式：实测高度与 `twoline_card_height(n)` 一致。
#[gpui::test]
fn quota_card_twoline_height_matches_popup_layout(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for rows in [1usize, 3, 5] {
        let measured = measured_compact_height(cx, QuotaCardStyle::TwoLine, rows);
        let expected = PopupLayout::twoline_card_height(rows);
        assert!(
            (measured - expected).abs() <= 0.5,
            "twoline card {rows} groups: measured {measured}, expect {expected}"
        );
    }
}

/// 迷你卡：n 张小卡 + (n-1) spacer，实测高度与模型一致。
#[gpui::test]
fn quota_card_mini_height_matches_popup_layout(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for rows in [1usize, 3, 5] {
        let measured = measured_compact_height(cx, QuotaCardStyle::Mini, rows);
        let n = rows as f32;
        let expected = n * PopupLayout::MINI_CARD_HEIGHT + (n - 1.0) * PopupLayout::CARD_SPACER;
        assert!(
            (measured - expected).abs() <= 0.5,
            "mini {rows} cards: measured {measured}, expect {expected}"
        );
    }
}

/// 单条配额（stable_key = "session"）带可选折线的实测高度。
fn measured_compact_history_height(
    cx: &mut TestAppContext,
    style: QuotaCardStyle,
    chart: Option<&HistoryChartView>,
    expanded: bool,
) -> f32 {
    let chart = chart.cloned();
    let (_harness, cx): (Entity<CompactHarness>, &mut VisualTestContext) =
        cx.add_window_view(move |_, _| CompactHarness {
            style,
            quota_views: vec![quota_view()],
            width: CARD_TEST_WIDTH,
            chart,
            expanded,
            toggles: None,
            hides: None,
            clickable: true,
        });
    cx.update(|window, cx| window.draw(cx).clear());
    let bounds = cx
        .debug_bounds("quota-card-under-test")
        .expect("missing debug bounds for quota-card-under-test");
    f32::from(bounds.size.height)
}

/// 省空间样式：有折线未展开与无折线高度一致；展开后在该配额下方追加折线，
/// 增量恰为 `CARD_HISTORY_EXTRA`。
#[gpui::test]
fn quota_card_compact_family_history_expands_in_place(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let chart = chart_view();
    for style in [
        QuotaCardStyle::Compact,
        QuotaCardStyle::Cozy,
        QuotaCardStyle::TwoLine,
        QuotaCardStyle::Mini,
    ] {
        let no_chart = measured_compact_history_height(cx, style, None, false);
        let collapsed = measured_compact_history_height(cx, style, Some(&chart), false);
        let expanded = measured_compact_history_height(cx, style, Some(&chart), true);
        assert!(
            (collapsed - no_chart).abs() <= 0.5,
            "[{style:?}] collapsed extra {} != 0",
            collapsed - no_chart
        );
        assert!(
            (expanded - collapsed - PopupLayout::CARD_HISTORY_EXTRA).abs() <= 0.5,
            "[{style:?}] expand extra {} != {}",
            expanded - collapsed,
            PopupLayout::CARD_HISTORY_EXTRA
        );
    }
}

fn long_quota_views(hideable_first: bool) -> Vec<QuotaDisplayViewState> {
    vec![
        QuotaDisplayViewState {
            quota: QuotaInfo::with_details(
                "quota-0",
                50.0,
                100.0,
                QuotaType::Weekly,
                Some(QuotaDetailSpec::ResetAt {
                    epoch_secs: 1_800_000_000,
                }),
            ),
            label: "周配额 (Claude/GPT)".to_string(),
            detail: "⏱ 4 小时 35 分钟后重置".to_string(),
            status_level: StatusLevel::Green,
            hideable: hideable_first,
        },
        QuotaDisplayViewState {
            quota: QuotaInfo::with_details(
                "quota-1",
                50.0,
                100.0,
                QuotaType::Weekly,
                Some(QuotaDetailSpec::ResetAt {
                    epoch_secs: 1_800_000_000,
                }),
            ),
            label: "Weekly (Claude/GPT)".to_string(),
            detail: "$12.34 / $100.00 remaining".to_string(),
            status_level: StatusLevel::Yellow,
            hideable: false,
        },
    ]
}

/// 长标签 + 长详情（含重置文案与余额明细）+ 可隐藏按钮：
/// 1) 弹窗宽度 (348px) 下标签保留可读宽度、进度条与隐藏按钮不缩扁且不溢出卡片；
/// 2) 设置窗最小宽度右侧详情区 (251px) 下进度条仍不溢出卡片右边界。
#[gpui::test]
fn quota_card_merged_styles_handle_long_labels_and_details_without_overflow(
    cx: &mut TestAppContext,
) {
    let _locale_guard = test_locale_guard("en");
    let styles = [
        QuotaCardStyle::Compact,
        QuotaCardStyle::Cozy,
        QuotaCardStyle::TwoLine,
        QuotaCardStyle::Mini,
    ];

    for style in styles {
        // 1. 弹窗宽度 (348px)，带隐藏按钮
        let quota_views = long_quota_views(true);
        let (_harness, test_cx): (Entity<CompactHarness>, &mut VisualTestContext) = cx
            .add_window_view(move |_, _| CompactHarness {
                style,
                quota_views,
                width: CARD_TEST_WIDTH,
                chart: None,
                expanded: false,
                toggles: None,
                hides: None,
                clickable: true,
            });
        test_cx.update(|window, cx| window.draw(cx).clear());

        let card = test_cx
            .debug_bounds("quota-card-under-test")
            .expect("missing card bounds");
        let expected_h = match style {
            QuotaCardStyle::Compact => PopupLayout::compact_card_height(2),
            QuotaCardStyle::Cozy => PopupLayout::cozy_card_height(2),
            QuotaCardStyle::TwoLine => PopupLayout::twoline_card_height(2),
            QuotaCardStyle::Mini => 2.0 * PopupLayout::MINI_CARD_HEIGHT + PopupLayout::CARD_SPACER,
            QuotaCardStyle::Bar | QuotaCardStyle::Ring => unreachable!(),
        };
        assert!(
            (f32::from(card.size.height) - expected_h).abs() <= 0.5,
            "[{style:?}/popup] height {} != {expected_h}",
            f32::from(card.size.height)
        );

        let hide = test_cx
            .debug_bounds("quota-row-hide-quota-0")
            .expect("missing hide button bounds");
        assert!(
            f32::from(hide.size.width) >= 15.5,
            "[{style:?}/popup] hide button shrunk to {:?}",
            hide.size
        );
        assert!(
            hide.right() <= card.right() - px(16.0) + px(0.5),
            "[{style:?}/popup] hide button overflowed card: hide={hide:?} card={card:?}"
        );

        for (key, label_sel, bar_sel) in [
            (
                "quota-0",
                "quota-row-label-quota-0",
                "quota-row-bar-quota-0",
            ),
            (
                "quota-1",
                "quota-row-label-quota-1",
                "quota-row-bar-quota-1",
            ),
        ] {
            let label = test_cx
                .debug_bounds(label_sel)
                .expect("missing label bounds");
            let bar = test_cx.debug_bounds(bar_sel).expect("missing bar bounds");
            assert!(
                f32::from(label.size.width) >= 45.0,
                "[{style:?}/popup/{key}] label starved: {:?}",
                label.size
            );
            assert!(
                bar.right() <= card.right() - px(16.0) + px(0.5),
                "[{style:?}/popup/{key}] bar overflowed card: bar={bar:?} card={card:?}"
            );
        }

        // 2. 设置页最小宽度右侧详情区 (460 - 160 - 1 - 48 = 251px)，无隐藏按钮
        let narrow_views = long_quota_views(false);
        let (_harness, narrow_cx): (Entity<CompactHarness>, &mut VisualTestContext) = cx
            .add_window_view(move |_, _| CompactHarness {
                style,
                quota_views: narrow_views,
                width: 251.0,
                chart: None,
                expanded: false,
                toggles: None,
                hides: None,
                clickable: true,
            });
        narrow_cx.update(|window, cx| window.draw(cx).clear());
        let narrow_card = narrow_cx
            .debug_bounds("quota-card-under-test")
            .expect("missing narrow card bounds");
        assert!(
            (f32::from(narrow_card.size.height) - expected_h).abs() <= 0.5,
            "[{style:?}/narrow] height {} != {expected_h}",
            f32::from(narrow_card.size.height)
        );
        for (key, bar_sel) in [
            ("quota-0", "quota-row-bar-quota-0"),
            ("quota-1", "quota-row-bar-quota-1"),
        ] {
            let bar = narrow_cx
                .debug_bounds(bar_sel)
                .expect("missing narrow bar bounds");
            assert!(
                bar.right() <= narrow_card.right() - px(16.0) + px(0.5),
                "[{style:?}/narrow/{key}] bar overflowed narrow card: bar={bar:?} card={narrow_card:?}"
            );
        }
    }
}

fn draw_once(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear());
}

/// 省空间四种样式：点条目 / 迷你卡触发展开 toggle；点「隐藏」只触发 hide，不冒泡到 toggle。
/// 合并卡三样式顺带校验条目容器左右各外扩 6px 且仍在卡片内。
#[gpui::test]
fn quota_card_compact_family_click_toggles_and_hide_stops_propagation(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for style in [
        QuotaCardStyle::Compact,
        QuotaCardStyle::Cozy,
        QuotaCardStyle::TwoLine,
        QuotaCardStyle::Mini,
    ] {
        let toggles = Rc::new(Cell::new(0usize));
        let hides = Rc::new(Cell::new(0usize));
        let mut qv = quota_view();
        qv.hideable = true;
        let (_harness, cx): (Entity<CompactHarness>, &mut VisualTestContext) = {
            let toggles = toggles.clone();
            let hides = hides.clone();
            cx.add_window_view(move |_, _| CompactHarness {
                style,
                quota_views: vec![qv],
                width: CARD_TEST_WIDTH,
                chart: Some(chart_view()),
                expanded: false,
                toggles: Some(toggles),
                hides: Some(hides),
                clickable: true,
            })
        };
        draw_once(cx);

        if style != QuotaCardStyle::Mini {
            // 行内容原位于 card 内边距 16px + 边框 1px = +17；条目负 margin 外扩 6px
            // → item 应在 card ±11，且行内容位置不变（item 内补 6px 抵消）。
            let item = cx
                .debug_bounds("quota-row-item-session")
                .expect("missing item bounds");
            let card = cx
                .debug_bounds("quota-card-under-test")
                .expect("missing card bounds");
            assert!(
                (f32::from(item.left()) - f32::from(card.left()) - 11.0).abs() <= 0.5,
                "[{style:?}] item 未左扩到 card+11: item={item:?} card={card:?}"
            );
            assert!(
                (f32::from(card.right()) - f32::from(item.right()) - 11.0).abs() <= 0.5,
                "[{style:?}] item 未右扩到 card-11: item={item:?} card={card:?}"
            );
        }

        let label = cx
            .debug_bounds("quota-row-label-session")
            .expect("missing label bounds");
        cx.simulate_click(label.center(), Modifiers::none());
        draw_once(cx);
        assert_eq!(toggles.get(), 1, "[{style:?}] 点条目未触发 toggle");
        assert_eq!(hides.get(), 0, "[{style:?}] 点条目误触 hide");

        let hide = cx
            .debug_bounds("quota-row-hide-session")
            .expect("missing hide button bounds");
        cx.simulate_click(hide.center(), Modifiers::none());
        draw_once(cx);
        assert_eq!(hides.get(), 1, "[{style:?}] 点「隐藏」未触发 hide");
        assert_eq!(toggles.get(), 1, "[{style:?}] 点「隐藏」冒泡到 toggle");
    }
}

/// 线条 / 圆圈：整张卡可点放大折线；点卡头「隐藏」只触发 hide。
#[gpui::test]
fn quota_card_bar_ring_whole_card_click_and_hide_stops_propagation(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for style in [QuotaCardStyle::Bar, QuotaCardStyle::Ring] {
        let toggles = Rc::new(Cell::new(0usize));
        let hides = Rc::new(Cell::new(0usize));
        let (_harness, cx): (Entity<CardHarness>, &mut VisualTestContext) = {
            let toggles = toggles.clone();
            let hides = hides.clone();
            cx.add_window_view(move |_, _| CardHarness {
                style,
                quota_view: quota_view(),
                chart: Some(chart_view()),
                expanded: false,
                toggles: Some(toggles),
                hides: Some(hides),
            })
        };
        draw_once(cx);

        let card = cx
            .debug_bounds("quota-card-under-test")
            .expect("missing card bounds");
        cx.simulate_click(
            point(card.left() + px(24.0), card.bottom() - px(24.0)),
            Modifiers::none(),
        );
        draw_once(cx);
        assert_eq!(toggles.get(), 1, "[{style:?}] 点卡片未触发 toggle");
        assert_eq!(hides.get(), 0, "[{style:?}] 点卡片误触 hide");

        let hide = cx
            .debug_bounds("quota-card-hide-session")
            .expect("missing hide button bounds");
        cx.simulate_click(hide.center(), Modifiers::none());
        draw_once(cx);
        assert_eq!(hides.get(), 1, "[{style:?}] 点「隐藏」未触发 hide");
        assert_eq!(toggles.get(), 1, "[{style:?}] 点「隐藏」冒泡到 toggle");
    }
}

/// 设置页场景：`on_toggle` 为 None 时条目不可点，点击无效果也不 panic。
#[gpui::test]
fn quota_card_compact_without_toggle_is_not_clickable(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let toggles = Rc::new(Cell::new(0usize));
    let (_harness, cx): (Entity<CompactHarness>, &mut VisualTestContext) = {
        let toggles = toggles.clone();
        cx.add_window_view(move |_, _| CompactHarness {
            style: QuotaCardStyle::Compact,
            quota_views: vec![quota_view()],
            width: CARD_TEST_WIDTH,
            chart: Some(chart_view()),
            expanded: false,
            toggles: Some(toggles),
            hides: None,
            clickable: false,
        })
    };
    draw_once(cx);

    let label = cx
        .debug_bounds("quota-row-label-session")
        .expect("missing label bounds");
    cx.simulate_click(label.center(), Modifiers::none());
    draw_once(cx);
    assert_eq!(toggles.get(), 0);
}
