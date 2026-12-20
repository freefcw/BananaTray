//! 合并卡族配额卡：紧凑 / 宽松 / 双行 / 迷你四种省空间样式。
//! 平时不画折线保持行高；条目 / 迷你卡可点，在该配额下方展开一段用量历史折线，
//! 再点收起（高度增量 `PopupLayout::CARD_HISTORY_EXTRA`）。
//! 紧凑、宽松、双行把所有可见配额合进一张卡，迷你卡给每条配额一张半高小卡。
//! 高度模型见 `PopupLayout::{compact,cozy,twoline}_card_height` / `MINI_CARD_HEIGHT`，
//! 行高 / 间距改动必须与那里的常量保持同步（`quota_card_ui_tests` 会实测校验）。

use crate::application::{
    format_quota_card_detail_text, format_quota_card_display_text, format_quota_card_has_unit,
    quota_ring_fill_ratio, QuotaDisplayViewState,
};
use crate::models::{PopupLayout, QuotaDisplayMode, StatusLevel};
use crate::theme::Theme;
use gpui::{
    div, px, relative, Div, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Stateful, Styled,
};
use rust_i18n::t;

use super::quota_bar::{QuotaCardHistory, QuotaHideHandler};

/// 紧凑卡的一行：配额视图 + 该行可选的隐藏按钮回调（仅超额用量余额卡）
/// + 该配额可选的内嵌折线（点开才画）。
pub(crate) struct CompactQuotaRow<'a> {
    pub quota_view: &'a QuotaDisplayViewState,
    pub on_hide: Option<QuotaHideHandler>,
    pub history: Option<QuotaCardHistory<'a>>,
}

/// 给配额条目容器接折线交互：`on_toggle` 有值时整个容器可点，展开时
/// 在条目内容下方追加折线（增量恰为 `PopupLayout::CARD_HISTORY_EXTRA`）。
fn attach_history(
    container: Stateful<Div>,
    history: Option<QuotaCardHistory<'_>>,
    quota_view: &QuotaDisplayViewState,
    theme: &Theme,
) -> Stateful<Div> {
    let Some(history) = history else {
        return container;
    };
    let mut container = container;
    if let Some(on_toggle) = history.on_toggle {
        let hover_bg = theme.bg.card_inner_hovered;
        container = container
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, on_toggle);
    }
    if history.expanded {
        let fill = theme.status_bar_color(quota_view.status_level);
        let primary_line_color = match quota_view.status_level {
            StatusLevel::Green => None,
            StatusLevel::Yellow | StatusLevel::Red => Some(fill),
        };
        container = container.child(
            super::quota_bar::render_history_chart_wrap(&history.chart.quota_key)
                .mt(px(6.0))
                .child(super::render_history_line_chart_with_options(
                    history.chart,
                    PopupLayout::CARD_HISTORY_PLOT_HEIGHT,
                    super::HistoryChartOptions {
                        primary_line_color,
                        suppress_flat_y_tick: false,
                    },
                    theme,
                )),
        );
    }
    container
}

/// 一张卡装全部可见配额。
pub(crate) fn render_compact_quota_card(
    rows: Vec<CompactQuotaRow<'_>>,
    theme: &Theme,
    display_mode: QuotaDisplayMode,
) -> gpui::AnyElement {
    let mut card = div()
        .id(ElementId::Name("quota-card-compact".into()))
        .w_full()
        // div 默认是 block 布局，显式 flex 后行距 gap 才生效。
        .flex()
        .flex_col()
        .gap(px(PopupLayout::COMPACT_ROW_GAP))
        .px(px(16.0))
        .py(px(PopupLayout::COMPACT_CARD_PAD_Y / 2.0))
        .rounded(px(12.0))
        .bg(theme.bg.card_inner)
        .border_1()
        .border_color(theme.border.strong);

    for row in rows {
        card = card.child(render_compact_item(row, display_mode, theme));
    }
    card.into_any_element()
}

/// 条目容器：行 + 可选折线。点展开后折线也包在容器里，再点仍能收起；
/// 原行固定高度不变，卡 gap 只落在条目之间。容器左右各外扩 / 内缩 6px
/// （负 margin + padding 抵消，内容与高度不变），让可点时的悬停底色不贴着文字。
fn quota_item_container(id: String, item_key: String, row_element: Stateful<Div>) -> Stateful<Div> {
    div()
        .id(ElementId::Name(id.into()))
        .debug_selector(move || format!("quota-row-item-{item_key}"))
        .flex()
        .flex_col()
        .rounded(px(6.0))
        .mx(px(-6.0))
        .px(px(6.0))
        .child(row_element)
}

fn render_compact_item(
    row: CompactQuotaRow<'_>,
    display_mode: QuotaDisplayMode,
    theme: &Theme,
) -> Stateful<Div> {
    let CompactQuotaRow {
        quota_view,
        on_hide,
        history,
    } = row;
    let item = quota_item_container(
        format!("quota-compact-item-{}", quota_view.quota.stable_key),
        quota_view.quota.stable_key.clone(),
        render_compact_row(quota_view, on_hide, display_mode, theme),
    );
    attach_history(item, history, quota_view, theme)
}

/// 剩余 / 已用显示文本：百分比类配额带 `%`，纯余额 / 积分不带单位。
fn quota_value_text(quota: &crate::models::QuotaInfo, display_mode: QuotaDisplayMode) -> String {
    let display_text = format_quota_card_display_text(quota, display_mode);
    if format_quota_card_has_unit(quota) {
        format!("{display_text}%")
    } else {
        display_text
    }
}

/// 行首状态点。
fn status_dot(size: f32, fill: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .w(px(size))
        .h(px(size))
        .rounded_full()
        .bg(fill)
}

/// 单行详情文本占当前行宽的上限比例：保留给 `label` 足够的辨识宽度，
/// 避免长重置时间 / 余额说明把 `label` 压没。
const COMPACT_DETAIL_MAX_RATIO: f32 = 0.38;
const COZY_DETAIL_MAX_RATIO: f32 = 0.32;
const TWOLINE_DETAIL_MAX_RATIO: f32 = 0.50;

/// 单行配额：[label flex_grow] [detail 淡色限宽] [value 加粗] [小进度条] [可选隐藏按钮]。
/// 宽度吃紧时 label 与 detail 按自身长度比例共同收缩省略；value / 进度条 / 隐藏按钮不收缩且不溢出。
fn render_compact_row(
    quota_view: &QuotaDisplayViewState,
    on_hide: Option<QuotaHideHandler>,
    display_mode: QuotaDisplayMode,
    theme: &Theme,
) -> Stateful<Div> {
    let quota = &quota_view.quota;
    let fill = theme.status_bar_color(quota_view.status_level);
    let value_text = quota_value_text(quota, display_mode);
    let detail = format_quota_card_detail_text(quota_view);

    let label_key = quota.stable_key.clone();
    let bar_key = quota.stable_key.clone();
    let mut line = div()
        .id(ElementId::Name(
            format!("quota-compact-row-{}", quota.stable_key).into(),
        ))
        .w_full()
        .h(px(PopupLayout::COMPACT_ROW_HEIGHT))
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex_grow()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .debug_selector(move || format!("quota-row-label-{label_key}"))
                .text_size(px(11.0))
                .line_height(relative(1.3))
                .text_color(theme.text.secondary)
                .child(quota_view.label.clone()),
        );

    if !detail.is_empty() {
        line = line.child(
            div()
                .min_w_0()
                .max_w(relative(COMPACT_DETAIL_MAX_RATIO))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(11.0))
                .line_height(relative(1.3))
                .text_color(theme.text.muted)
                .child(detail),
        );
    }

    line = line.child(
        div()
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_size(px(12.0))
            .line_height(relative(1.3))
            .font_weight(FontWeight::BOLD)
            .text_color(theme.text.primary)
            .child(value_text),
    );
    line = line.child(
        render_compact_bar(quota, display_mode, fill, theme)
            .debug_selector(move || format!("quota-row-bar-{bar_key}")),
    );

    if let Some(on_hide) = on_hide {
        line = line.child(render_hide_button(quota_view, on_hide, theme));
    }
    line
}

/// 常规配额画实心比例条；纯余额 / 无上限画分段虚线轨道，不传达伪百分比。
/// `width` 为 `None` 时条体 `flex-1` 撑满剩余宽度（双行 / 迷你卡第二行）。
fn render_sized_bar(
    quota: &crate::models::QuotaInfo,
    display_mode: QuotaDisplayMode,
    width: Option<f32>,
    height: f32,
    fill: Hsla,
    theme: &Theme,
) -> Div {
    let mut track = div().h(px(height));
    track = match width {
        Some(w) => track.w(px(w)).flex_shrink_0(),
        // 数值列在右侧占位，条体保底宽度，极端窄下仍可读。
        None => track.flex_1().min_w(px(48.0)),
    };
    if quota.is_balance_only() {
        let dash_color = fill.opacity(0.35);
        let dashes = if width.is_some() { 5 } else { 12 };
        let mut track = track.flex().items_center().gap(px(4.0));
        for _ in 0..dashes {
            track = track.child(div().flex_1().h(px(2.0)).rounded_full().bg(dash_color));
        }
        return track;
    }

    let ratio = quota_ring_fill_ratio(quota, display_mode).unwrap_or(0.0);
    track
        .bg(theme.status.progress_track)
        .rounded_full()
        .overflow_hidden()
        .child(div().h_full().rounded_full().bg(fill).w(relative(ratio)))
}

fn render_compact_bar(
    quota: &crate::models::QuotaInfo,
    display_mode: QuotaDisplayMode,
    fill: Hsla,
    theme: &Theme,
) -> Div {
    render_sized_bar(
        quota,
        display_mode,
        Some(PopupLayout::COMPACT_BAR_W),
        PopupLayout::COMPACT_BAR_H,
        fill,
        theme,
    )
}

/// 行尾「隐藏」按钮：仅超额用量余额卡可点，与详情卡同一语义。
fn render_hide_button(
    quota_view: &QuotaDisplayViewState,
    on_hide: QuotaHideHandler,
    theme: &Theme,
) -> gpui::AnyElement {
    let hover_bg = theme.bg.card_inner_hovered;
    let hide_key = quota_view.quota.stable_key.clone();
    let button = div()
        .flex_shrink_0()
        .w(px(16.0))
        .h(px(16.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .cursor_pointer()
        .debug_selector(move || format!("quota-row-hide-{hide_key}"))
        .hover(move |style| style.bg(hover_bg))
        .child(crate::ui::widgets::render_svg_icon(
            "src/icons/close.svg",
            px(10.0),
            theme.text.muted,
        ))
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            // 条目可点开放大折线，拦截冒泡防止点「隐藏」触发展开。
            cx.stop_propagation();
            on_hide(event, window, cx);
        });

    crate::ui::widgets::with_tooltip(
        ElementId::Name(format!("quota-hide-{}", quota_view.quota.stable_key).into()),
        &t!("tooltip.hide_quota"),
        theme,
        button,
    )
    .into_any_element()
}

// ── 宽松样式 ─────────────────────────────────────────────

/// 宽松样式一张卡装全部可见配额：与紧凑同构，行高 / 字号 / 进度条都宽一档，行首多状态点。
pub(crate) fn render_cozy_quota_card(
    rows: Vec<CompactQuotaRow<'_>>,
    theme: &Theme,
    display_mode: QuotaDisplayMode,
) -> gpui::AnyElement {
    let mut card = div()
        .id(ElementId::Name("quota-card-cozy".into()))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(PopupLayout::COZY_ROW_GAP))
        .px(px(16.0))
        .py(px(PopupLayout::COZY_CARD_PAD_Y / 2.0))
        .rounded(px(12.0))
        .bg(theme.bg.card_inner)
        .border_1()
        .border_color(theme.border.strong);

    for row in rows {
        card = card.child(render_cozy_item(row, display_mode, theme));
    }
    card.into_any_element()
}

/// 宽松条目容器：行 + 可选折线，语义同 `render_compact_item`。
fn render_cozy_item(
    row: CompactQuotaRow<'_>,
    display_mode: QuotaDisplayMode,
    theme: &Theme,
) -> Stateful<Div> {
    let CompactQuotaRow {
        quota_view,
        on_hide,
        history,
    } = row;
    let item = quota_item_container(
        format!("quota-cozy-item-{}", quota_view.quota.stable_key),
        quota_view.quota.stable_key.clone(),
        render_cozy_row(quota_view, on_hide, display_mode, theme),
    );
    attach_history(item, history, quota_view, theme)
}

/// 宽松单行：[状态点] [label flex_grow] [detail 限宽] [value] [96px 条] [可选隐藏]。
fn render_cozy_row(
    quota_view: &QuotaDisplayViewState,
    on_hide: Option<QuotaHideHandler>,
    display_mode: QuotaDisplayMode,
    theme: &Theme,
) -> Stateful<Div> {
    let quota = &quota_view.quota;
    let fill = theme.status_bar_color(quota_view.status_level);
    let detail = format_quota_card_detail_text(quota_view);

    let label_key = quota.stable_key.clone();
    let bar_key = quota.stable_key.clone();
    let mut line = div()
        .id(ElementId::Name(
            format!("quota-cozy-row-{}", quota.stable_key).into(),
        ))
        .w_full()
        .h(px(PopupLayout::COZY_ROW_HEIGHT))
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(status_dot(PopupLayout::COZY_DOT_SIZE, fill))
        .child(
            div()
                .flex_grow()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .debug_selector(move || format!("quota-row-label-{label_key}"))
                .text_size(px(12.5))
                .line_height(relative(1.3))
                .text_color(theme.text.secondary)
                .child(quota_view.label.clone()),
        );

    if !detail.is_empty() {
        line = line.child(
            div()
                .min_w_0()
                .max_w(relative(COZY_DETAIL_MAX_RATIO))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(11.5))
                .line_height(relative(1.3))
                .text_color(theme.text.muted)
                .child(detail),
        );
    }

    line = line.child(
        div()
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_size(px(13.0))
            .line_height(relative(1.3))
            .font_weight(FontWeight::BOLD)
            .text_color(theme.text.primary)
            .child(quota_value_text(quota, display_mode)),
    );
    line = line.child(
        render_sized_bar(
            quota,
            display_mode,
            Some(PopupLayout::COZY_BAR_W),
            PopupLayout::COZY_BAR_H,
            fill,
            theme,
        )
        .debug_selector(move || format!("quota-row-bar-{bar_key}")),
    );

    if let Some(on_hide) = on_hide {
        line = line.child(render_hide_button(quota_view, on_hide, theme));
    }
    line
}

// ── 双行 / 迷你卡共用的两行配额组 ─────────────────────────

/// 两行配额组：上行 [状态点] [label flex_grow] [detail 限宽] [可选隐藏]，
/// 下行 [全宽进度条 flex-1] [value]。双行卡与迷你卡共用这组内容。
fn render_twoline_group(
    quota_view: &QuotaDisplayViewState,
    on_hide: Option<QuotaHideHandler>,
    display_mode: QuotaDisplayMode,
    theme: &Theme,
) -> Stateful<Div> {
    let quota = &quota_view.quota;
    let fill = theme.status_bar_color(quota_view.status_level);
    let detail = format_quota_card_detail_text(quota_view);

    let label_key = quota.stable_key.clone();
    let bar_key = quota.stable_key.clone();
    let mut line1 = div()
        .w_full()
        .h(px(PopupLayout::TWOLINE_LINE1_HEIGHT))
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(status_dot(PopupLayout::TWOLINE_DOT_SIZE, fill))
        .child(
            div()
                .flex_grow()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .debug_selector(move || format!("quota-row-label-{label_key}"))
                .text_size(px(12.5))
                .line_height(relative(1.3))
                .text_color(theme.text.secondary)
                .child(quota_view.label.clone()),
        );

    if !detail.is_empty() {
        line1 = line1.child(
            div()
                .min_w_0()
                .max_w(relative(TWOLINE_DETAIL_MAX_RATIO))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(11.0))
                .line_height(relative(1.3))
                .text_color(theme.text.muted)
                .child(detail),
        );
    }
    if let Some(on_hide) = on_hide {
        line1 = line1.child(render_hide_button(quota_view, on_hide, theme));
    }

    let line2 = div()
        .w_full()
        .h(px(PopupLayout::TWOLINE_LINE2_HEIGHT))
        .overflow_hidden()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            render_sized_bar(
                quota,
                display_mode,
                None,
                PopupLayout::MERGED_BAR_H,
                fill,
                theme,
            )
            .debug_selector(move || format!("quota-row-bar-{bar_key}")),
        )
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(13.0))
                .line_height(relative(1.3))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text.primary)
                .child(quota_value_text(quota, display_mode)),
        );

    div()
        .id(ElementId::Name(
            format!("quota-twoline-{}", quota.stable_key).into(),
        ))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(PopupLayout::TWOLINE_INNER_GAP))
        .child(line1)
        .child(line2)
}

// ── 双行样式 ─────────────────────────────────────────────

/// 双行样式一张卡装全部可见配额：每条配额两行（信息行 + 全宽进度条行）。
pub(crate) fn render_twoline_quota_card(
    rows: Vec<CompactQuotaRow<'_>>,
    theme: &Theme,
    display_mode: QuotaDisplayMode,
) -> gpui::AnyElement {
    let mut card = div()
        .id(ElementId::Name("quota-card-twoline".into()))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(PopupLayout::TWOLINE_GROUP_GAP))
        .px(px(16.0))
        .py(px(PopupLayout::TWOLINE_CARD_PAD_Y / 2.0))
        .rounded(px(12.0))
        .bg(theme.bg.card_inner)
        .border_1()
        .border_color(theme.border.strong);

    for row in rows {
        card = card.child(render_twoline_item(row, display_mode, theme));
    }
    card.into_any_element()
}

/// 双行条目容器：组 + 可选折线。折线包在组外，不挤进组内 4px gap。
fn render_twoline_item(
    row: CompactQuotaRow<'_>,
    display_mode: QuotaDisplayMode,
    theme: &Theme,
) -> Stateful<Div> {
    let CompactQuotaRow {
        quota_view,
        on_hide,
        history,
    } = row;
    let item = quota_item_container(
        format!("quota-twoline-item-{}", quota_view.quota.stable_key),
        quota_view.quota.stable_key.clone(),
        render_twoline_group(quota_view, on_hide, display_mode, theme),
    );
    attach_history(item, history, quota_view, theme)
}

// ── 迷你卡样式 ───────────────────────────────────────────

/// 迷你卡：单条配额的半高小卡，行内容与双行组相同。
/// 整卡可点开放大折线，折线追加在组下方。由调用方逐条渲染并用
/// spacer 分隔（与 Bar/Ring 的卡间节奏一致）。
pub(crate) fn render_mini_quota_card(
    row: CompactQuotaRow<'_>,
    theme: &Theme,
    display_mode: QuotaDisplayMode,
) -> gpui::AnyElement {
    let CompactQuotaRow {
        quota_view,
        on_hide,
        history,
    } = row;
    let card = div()
        .id(ElementId::Name(
            format!("quota-card-mini-{}", quota_view.quota.stable_key).into(),
        ))
        .w_full()
        .flex()
        .flex_col()
        .px(px(16.0))
        .py(px(PopupLayout::MINI_CARD_PAD_Y / 2.0))
        .rounded(px(12.0))
        .bg(theme.bg.card_inner)
        .border_1()
        .border_color(theme.border.strong)
        .child(render_twoline_group(
            quota_view,
            on_hide,
            display_mode,
            theme,
        ));
    attach_history(card, history, quota_view, theme).into_any_element()
}
