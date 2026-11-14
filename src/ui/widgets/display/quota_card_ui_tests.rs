//! GPUI mock-window 回归：配额卡内嵌折线放大前后的实测高度差与 `PopupLayout` 模型一致。
//! 跑法：`just test-popup-ui`（需要 `ui-tests` feature）。

use super::{render_quota_card, QuotaCardHistory};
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
    div, px, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window,
};

/// 卡片渲染外层固定宽度，对齐弹窗内容区。
const CARD_TEST_WIDTH: f32 = 348.0;

struct CardHarness {
    style: QuotaCardStyle,
    quota_view: QuotaDisplayViewState,
    chart: Option<HistoryChartView>,
    expanded: bool,
}

impl Render for CardHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let history = self.chart.as_ref().map(|chart| QuotaCardHistory {
            chart,
            expanded: self.expanded,
            on_toggle: None,
        });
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
                    None,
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
