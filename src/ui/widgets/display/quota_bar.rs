use std::time::Duration;

use crate::application::{
    format_quota_card_detail_text, format_quota_card_display_text, format_quota_card_has_unit,
    format_quota_card_mode_label, format_quota_status_label, HistoryChartView,
    QuotaDisplayViewState,
};
use crate::models::{PopupLayout, QuotaCardStyle, QuotaDisplayMode, QuotaInfo, StatusLevel};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, ease_out_quint, linear_color_stop, multi_stop_linear_gradient, px, relative, Animation,
    AnimationExt, App, Div, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Stateful, StyleRefinement, Styled, Window,
};
use rust_i18n::t;

pub(in crate::ui::widgets::display) fn render_quota_card_frame(
    quota: &QuotaInfo,
    theme: &Theme,
    hover_bg: Hsla,
) -> gpui::Stateful<Div> {
    div()
        .id(ElementId::Name(
            format!("quota-card-{}", quota.stable_key).into(),
        ))
        .w_full()
        .flex_col()
        .px(px(16.0))
        .py(px(14.0))
        .rounded(px(12.0))
        .bg(theme.bg.card_inner)
        .border_1()
        .border_color(theme.border.strong)
        .hover(move |style: StyleRefinement| style.bg(hover_bg))
}

/// 卡片“隐藏”按钮的点击回调。
pub(crate) type QuotaHideHandler = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// 配额卡内嵌折线。`on_toggle` 为 `None` 时不能点开放大（设置页）。
pub(crate) struct QuotaCardHistory<'a> {
    pub chart: &'a HistoryChartView,
    pub expanded: bool,
    pub on_toggle: Option<QuotaChartToggleHandler>,
}

/// 折线点开放大 / 收起的点击回调。
pub(crate) type QuotaChartToggleHandler = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// 内嵌折线的外层：只带稳定 id，点击放大 / 收起由卡片统一处理，
/// 避免点折线时冒泡再触发一次 toggle。
pub(in crate::ui::widgets::display) fn render_history_chart_wrap(quota_key: &str) -> Stateful<Div> {
    div().id(ElementId::Name(format!("quota-history-{quota_key}").into()))
}

pub(in crate::ui::widgets::display) fn render_quota_header_row(
    quota_view: &QuotaDisplayViewState,
    badge_color: Hsla,
    badge_label: String,
    header_detail: Option<&str>,
    theme: &Theme,
    on_hide: Option<QuotaHideHandler>,
) -> Div {
    let badge = div()
        .flex_shrink_0()
        .text_size(px(10.0))
        .font_weight(FontWeight::BOLD)
        .text_color(badge_color)
        .px(px(8.0))
        .py(px(2.0))
        .rounded_full()
        .bg(badge_color.opacity(0.12))
        .border_1()
        .border_color(badge_color.opacity(0.32))
        .child(badge_label);
    let mut trailing = div().flex().items_center().gap(px(4.0)).child(badge);
    if let Some(on_hide) = on_hide {
        // 16px 与状态徽标同高，不改变卡片高度，弹窗高度计算不受影响。
        let hover_bg = theme.bg.card_inner_hovered;
        let hide_key = quota_view.quota.stable_key.clone();
        let button = div()
            .w(px(16.0))
            .h(px(16.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.0))
            .cursor_pointer()
            .debug_selector(move || format!("quota-card-hide-{hide_key}"))
            .hover(move |style| style.bg(hover_bg))
            .child(crate::ui::widgets::render_svg_icon(
                "src/icons/close.svg",
                px(10.0),
                theme.text.muted,
            ))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                // 卡片整体可点开放大折线，拦截冒泡防止点「隐藏」触发展开。
                cx.stop_propagation();
                on_hide(event, window, cx);
            });
        trailing = trailing.child(crate::ui::widgets::with_tooltip(
            ElementId::Name(format!("quota-hide-{}", quota_view.quota.stable_key).into()),
            &t!("tooltip.hide_quota"),
            theme,
            button,
        ));
    }
    let mut leading = div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex_shrink_0()
                .w(px(7.0))
                .h(px(7.0))
                .rounded_full()
                .bg(badge_color),
        )
        .child(
            div()
                .flex_shrink_0()
                .overflow_hidden()
                .text_size(px(11.0))
                .line_height(relative(1.3))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text.secondary)
                .whitespace_nowrap()
                .child(quota_view.label.to_uppercase()),
        );
    if let Some(detail) = header_detail.filter(|text| !text.is_empty()) {
        leading = leading
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.0))
                    .line_height(relative(1.3))
                    .text_color(theme.text.muted)
                    .child("·"),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(11.0))
                    .line_height(relative(1.3))
                    .text_color(theme.text.muted)
                    .child(detail.to_string()),
            );
    }
    div()
        .w_full()
        .flex()
        .justify_between()
        .items_center()
        .gap(px(8.0))
        .child(leading)
        .child(trailing)
}

fn render_quota_value_row(
    display_text: &str,
    mode_label: &str,
    has_unit: bool,
    theme: &Theme,
) -> Div {
    div()
        .w_full()
        .flex()
        .justify_between()
        .items_end()
        .child(
            div()
                .flex()
                .items_end()
                .flex_shrink_0()
                .child(
                    div()
                        .text_size(px(36.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text.primary)
                        .line_height(relative(1.0))
                        .whitespace_nowrap()
                        .child(display_text.to_string()),
                )
                .children(if has_unit {
                    Some(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text.secondary)
                            .line_height(relative(1.0))
                            .ml(px(2.0))
                            .mb(px(6.0))
                            .child("%"),
                    )
                } else {
                    None
                }),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text.secondary)
                .line_height(relative(1.0))
                .mb(px(1.0))
                .child(mode_label.to_string()),
        )
}

fn render_quota_progress_row(
    quota: &QuotaInfo,
    fill_color: Hsla,
    generation: u64,
    theme: &Theme,
) -> Div {
    let remaining_pct = quota.percent_remaining();
    let target_ratio = if remaining_pct < 0.0 {
        0.0_f32
    } else {
        remaining_pct as f32 / 100.0
    };
    let anim_id = ElementId::Name(format!("quota-bar-{}-{}", quota.stable_key, generation).into());
    let gradient_start = theme.status.bar_gradient_start;
    let gradient_mid = theme.status.bar_gradient_mid;

    div()
        .w_full()
        .h(px(5.0))
        .mt(px(6.0))
        .mb(px(6.0))
        .bg(theme.status.progress_track)
        .rounded_full()
        .overflow_hidden()
        .child(
            div()
                .id("quota-bar-fill")
                .h_full()
                .rounded_full()
                .bg(multi_stop_linear_gradient(
                    90.,
                    &[
                        linear_color_stop(gradient_start, 0.),
                        linear_color_stop(gradient_mid, 0.5),
                        linear_color_stop(fill_color, 1.),
                    ],
                ))
                .with_animation(
                    anim_id,
                    Animation::new(Duration::from_millis(1000)).with_easing(ease_out_quint()),
                    move |el: Stateful<Div>, delta| el.w(relative(delta * target_ratio)),
                ),
        )
}

fn render_quota_detail_row(detail_text: &str, theme: &Theme) -> Div {
    div().flex().items_center().gap(px(4.0)).mt(px(12.0)).child(
        div()
            .text_size(px(11.0))
            .text_color(theme.text.muted)
            .child(detail_text.to_string()),
    )
}

/// 按「额度样式」画一张配额卡。线条走进度条，圆圈把数字放进圆环、折线放在右侧。
pub(crate) fn render_quota_card(
    quota_view: &QuotaDisplayViewState,
    theme: &Theme,
    generation: u64,
    display_mode: QuotaDisplayMode,
    style: QuotaCardStyle,
    history: Option<QuotaCardHistory<'_>>,
    on_hide: Option<QuotaHideHandler>,
) -> gpui::AnyElement {
    match style {
        QuotaCardStyle::Bar => render_quota_bar(
            quota_view,
            theme,
            generation,
            display_mode,
            history,
            on_hide,
        )
        .into_any_element(),
        QuotaCardStyle::Ring => {
            super::quota_ring::render_quota_ring(quota_view, theme, display_mode, history, on_hide)
                .into_any_element()
        }
        // 合并卡样式在面板层把所有配额合成一张卡；单卡调用退化为单行 / 单组卡。
        QuotaCardStyle::Compact => super::quota_compact::render_compact_quota_card(
            vec![super::quota_compact::CompactQuotaRow {
                quota_view,
                on_hide,
                history,
            }],
            theme,
            display_mode,
        ),
        QuotaCardStyle::Cozy => super::quota_compact::render_cozy_quota_card(
            vec![super::quota_compact::CompactQuotaRow {
                quota_view,
                on_hide,
                history,
            }],
            theme,
            display_mode,
        ),
        QuotaCardStyle::TwoLine => super::quota_compact::render_twoline_quota_card(
            vec![super::quota_compact::CompactQuotaRow {
                quota_view,
                on_hide,
                history,
            }],
            theme,
            display_mode,
        ),
        QuotaCardStyle::Mini => super::quota_compact::render_mini_quota_card(
            super::quota_compact::CompactQuotaRow {
                quota_view,
                on_hide,
                history,
            },
            theme,
            display_mode,
        ),
    }
}

/// Lumina Bar 风格的 quota 卡片。
///
/// `history` 有值时把折线画在卡片底部，不再另起标题。
/// 整张卡可点放大 / 收起（`on_toggle` 有值时）：放大后折线变成一张卡的高度，
/// 其余行不变；高度增量见 `PopupLayout::CARD_HISTORY_EXTRA` /
/// `PopupLayout::expanded_history_extra`。
fn render_quota_bar(
    quota_view: &QuotaDisplayViewState,
    theme: &Theme,
    generation: u64,
    display_mode: QuotaDisplayMode,
    history: Option<QuotaCardHistory<'_>>,
    on_hide: Option<QuotaHideHandler>,
) -> impl IntoElement {
    let q = &quota_view.quota;
    let status = quota_view.status_level;
    let badge_color = theme.status_badge_color(status);
    let badge_label = format_quota_status_label(status);
    let fill_color = theme.status_bar_color(status);
    let is_balance = q.is_balance_only();
    let display_text = format_quota_card_display_text(q, display_mode);
    let mode_label = format_quota_card_mode_label(q, display_mode);
    let has_unit = format_quota_card_has_unit(q);
    let detail_text = format_quota_card_detail_text(quota_view);
    let hover_bg = theme.bg.card_inner_hovered;
    let mut history = history;
    let on_toggle = history.as_mut().and_then(|h| h.on_toggle.take());
    let mut card = render_quota_card_frame(q, theme, hover_bg)
        .child(render_quota_header_row(
            quota_view,
            badge_color,
            badge_label,
            None,
            theme,
            on_hide,
        ))
        .child(render_quota_value_row(
            &display_text,
            &mode_label,
            has_unit,
            theme,
        ))
        .when(!is_balance, |card: Stateful<Div>| {
            card.child(render_quota_progress_row(q, fill_color, generation, theme))
        })
        .child(render_quota_detail_row(&detail_text, theme));

    if let Some(on_toggle) = on_toggle {
        card = card
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, on_toggle);
    }

    if let Some(history) = history {
        let plot_height = if history.expanded {
            PopupLayout::CARD_HISTORY_EXPANDED_PLOT_HEIGHT
        } else {
            PopupLayout::CARD_HISTORY_PLOT_HEIGHT
        };
        let chart_wrap = render_history_chart_wrap(&q.stable_key).mt(px(6.0));
        let primary_line_color = match status {
            StatusLevel::Green => None,
            StatusLevel::Yellow | StatusLevel::Red => Some(fill_color),
        };
        card = card.child(chart_wrap.child(
            crate::ui::widgets::render_history_line_chart_with_options(
                history.chart,
                plot_height,
                crate::ui::widgets::HistoryChartOptions {
                    primary_line_color,
                    suppress_flat_y_tick: false,
                },
                theme,
            ),
        ));
    }
    card
}
