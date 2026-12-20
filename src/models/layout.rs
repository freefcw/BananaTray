// ============================================================================
// 弹出窗口布局常量与计算
// ============================================================================

/// 弹出窗口布局相关常量，集中管理避免 magic numbers
///
/// 每个常量对应弹出窗口中一个具体的 UI 区域，可独立审计。
///
/// ## 重要：GPUI 空字符串渲染行为
///
/// 当 quota 第4行详情为空时，第4行仍会渲染 `String::new()` 作为 text child，
/// GPUI 仍然会为 `text_size(11)` 的 div 分配行高空间。
/// 因此卡片高度与详情文案是否存在 **无关**，始终使用统一的 CARD_HEIGHT。
pub struct PopupLayout;

impl PopupLayout {
    /// 弹出窗口固定宽度（px）
    pub const WIDTH: f32 = 380.0;

    // ── 固定区域高度 ──

    /// Header: py(12)×2 + h(36) icon + 1px border-b
    pub const HEADER_HEIGHT: f32 = 61.0;
    /// Nav bar: py(4)×2 + pill_inner(py(6)×2 + 15 line_h) + 1px border-b
    pub const NAV_HEIGHT: f32 = 40.0;
    /// 内容区垂直 padding: pt(10) + pb(8)
    pub const CONTENT_PADDING: f32 = 18.0;
    /// Footer: py(10)×2 + h(38) btn + 1px border-t
    pub const FOOTER_HEIGHT: f32 = 59.0;

    /// GPUI 布局引擎隐式偏移（经验拟合值）
    pub const GPUI_IMPLICIT_OFFSET: f32 = 13.0;

    /// 固定区域总高度 (各组件之和 + GPUI 隐式偏移)
    pub const FIXED_HEIGHT: f32 = Self::HEADER_HEIGHT
        + Self::NAV_HEIGHT
        + Self::CONTENT_PADDING
        + Self::FOOTER_HEIGHT
        + Self::GPUI_IMPLICIT_OFFSET;

    // ── Quota 卡片高度 ──

    /// 单个 quota 卡片高度（GPUI 拟合解析结果）
    ///
    /// 经过极限逼近：W(1)∈(360,376)->368，W(2)∈(502,508)->505，W(3)∈(640,644)->642。
    /// 精确得出：卡片高度斜率 CARD_HEIGHT = 129.0。
    /// 这个高度不含内嵌折线。有折线的卡片另加 `CARD_HISTORY_EXTRA`。
    pub const CARD_HEIGHT: f32 = 129.0;

    /// 配额卡内嵌折线的绘图区高度，不含坐标文字。
    pub const CARD_HISTORY_PLOT_HEIGHT: f32 = 44.0;
    /// 横轴时间行，以及它和绘图区之间的间距。纵轴不单独占一行。
    pub const CARD_HISTORY_AXIS_TIME: f32 = 16.0;
    pub const CARD_HISTORY_AXIS_GAP: f32 = 4.0;
    /// 绘图框内左侧留给纵轴数字的宽度。折线从这列右边起笔，横轴起点和折线对齐。
    /// 绘图框本身不再为这列往右退。
    pub const CARD_HISTORY_Y_GUTTER: f32 = 44.0;
    pub const CARD_HISTORY_AXIS_CHROME: f32 =
        Self::CARD_HISTORY_AXIS_TIME + Self::CARD_HISTORY_AXIS_GAP;
    /// 绘图区 + 坐标文字。设置页只复用坐标尺寸，绘图区更高。
    pub const CARD_HISTORY_CHART_HEIGHT: f32 =
        Self::CARD_HISTORY_PLOT_HEIGHT + Self::CARD_HISTORY_AXIS_CHROME;

    /// 一张有折线的配额卡比 `CARD_HEIGHT` 多出来的高度。
    ///
    /// 线条样式把折线放在卡片底部：卡片是 `flex_col` + `gap(6)`，多一个图表子节点就多一段
    /// 6px 间距，再加上图表自身高度。圆圈样式平时把折线放在圆环右侧，详情在顶栏，不再加这段；
    /// 点开放大另加 `expanded_history_extra`。紧凑 / 宽松 / 双行 / 迷你平时不画折线，
    /// 点开才在该配额条目下追加折线（`mt(6)` + 图表高度），增量同样是这段。
    pub const CARD_HISTORY_EXTRA: f32 = 6.0 + Self::CARD_HISTORY_CHART_HEIGHT;

    /// 圆圈样式的圆环直径，也是圆环那一行的高度。
    pub const CARD_RING_SIZE: f32 = 80.0;
    /// 点开放大后的绘图区高度：加上坐标文字，整张折线正好是一张配额卡的高度。
    pub const CARD_HISTORY_EXPANDED_PLOT_HEIGHT: f32 =
        Self::CARD_HEIGHT - Self::CARD_HISTORY_AXIS_CHROME;

    /// 点开放大比平时多出的高度。放大只换掉折线所在的那一块（线条样式是底部折线，
    /// 圆圈样式是整行圆环），其余行不动，所以差值只看被换掉那块的固定高度。
    pub const fn expanded_history_extra(ring: bool) -> f32 {
        let replaced = if ring {
            Self::CARD_RING_SIZE
        } else {
            Self::CARD_HISTORY_CHART_HEIGHT
        };
        Self::CARD_HEIGHT - replaced
    }

    /// 卡片之间的间距: h(8.0) spacer
    pub const CARD_SPACER: f32 = 8.0;

    // ── 紧凑样式（单卡多行）──

    /// 紧凑样式单行高度：h(22)，行内容（11/12px 文字、5px 进度条）居中。
    pub const COMPACT_ROW_HEIGHT: f32 = 22.0;
    /// 紧凑样式行间 gap。
    pub const COMPACT_ROW_GAP: f32 = 4.0;
    /// 紧凑卡上下内边距：py(10)×2。
    pub const COMPACT_CARD_PAD_Y: f32 = 20.0;
    /// 紧凑卡 1px 边框上下合计。
    pub const COMPACT_CARD_BORDER: f32 = 2.0;
    /// 紧凑行右侧小进度条宽度（略窄于 Overview 的 72px，给标签留位）。
    pub const COMPACT_BAR_W: f32 = 64.0;
    /// 紧凑行小进度条高度。
    pub const COMPACT_BAR_H: f32 = 5.0;

    // ── 宽松样式（单卡单行，比紧凑宽一档）──

    /// 宽松样式单行高度：h(30)，12.5px 文字、6px 进度条居中。
    pub const COZY_ROW_HEIGHT: f32 = 30.0;
    /// 宽松样式行间 gap。
    pub const COZY_ROW_GAP: f32 = 8.0;
    /// 宽松卡上下内边距：py(12)×2。
    pub const COZY_CARD_PAD_Y: f32 = 24.0;
    /// 宽松卡 1px 边框上下合计。
    pub const COZY_CARD_BORDER: f32 = 2.0;
    /// 宽松行右侧进度条宽度。
    pub const COZY_BAR_W: f32 = 96.0;
    /// 宽松行进度条高度。
    pub const COZY_BAR_H: f32 = 6.0;
    /// 宽松行行首状态点直径。
    pub const COZY_DOT_SIZE: f32 = 6.0;

    // ── 双行样式（单卡两行一组，全宽进度条）──

    /// 双行样式每组两行的高度：label 行(18) + 行内间距(4) + 进度条行(16)。
    pub const TWOLINE_GROUP_HEIGHT: f32 = 38.0;
    /// 双行样式组间 gap。
    pub const TWOLINE_GROUP_GAP: f32 = 10.0;
    /// 双行卡上下内边距：py(12)×2。
    pub const TWOLINE_CARD_PAD_Y: f32 = 24.0;
    /// 双行卡 1px 边框上下合计。
    pub const TWOLINE_CARD_BORDER: f32 = 2.0;
    /// 双行组第一行高度：状态点 + label + 详情。
    pub const TWOLINE_LINE1_HEIGHT: f32 = 18.0;
    /// 双行组第二行高度：全宽进度条 + 数值。
    pub const TWOLINE_LINE2_HEIGHT: f32 = 16.0;
    /// 双行组两行之间的间距。
    pub const TWOLINE_INNER_GAP: f32 = 4.0;
    /// 双行行首状态点直径。
    pub const TWOLINE_DOT_SIZE: f32 = 6.0;
    /// 双行 / 迷你卡共用：第二行全宽进度条高度。
    pub const MERGED_BAR_H: f32 = 6.0;

    // ── 迷你卡样式（每配额一张半高小卡）──

    /// 迷你卡高度：py(8)×2 + 双行内容(38) + border(2)。
    pub const MINI_CARD_HEIGHT: f32 = 56.0;
    /// 迷你卡上下内边距：py(8)×2。
    pub const MINI_CARD_PAD_Y: f32 = 16.0;
    /// 迷你卡 1px 边框上下合计。
    pub const MINI_CARD_BORDER: f32 = 2.0;

    /// 限流重置卡上内边距。
    pub const RESET_CARD_PAD_TOP: f32 = 12.0;
    /// 限流重置卡下内边距，与上内边距对称。
    pub const RESET_CARD_PAD_BOTTOM: f32 = 12.0;
    /// 上下内边距合计，高度计算用这一份。
    pub const RESET_CARD_PAD_Y: f32 = Self::RESET_CARD_PAD_TOP + Self::RESET_CARD_PAD_BOTTOM;
    /// 重置卡 1px 边框的上下合计。
    pub const RESET_CARD_BORDER: f32 = 2.0;
    /// 重置卡标题、类型/时间行、数量说明行的固定行高。
    pub const RESET_LINE_HEIGHT: f32 = 20.0;
    /// 标题、每一条重置、数量说明之间的间距。
    pub const RESET_CARD_GAP: f32 = 8.0;
    /// 一条重置的紧凑单行高度。
    pub const RESET_ITEM_HEIGHT: f32 = Self::RESET_LINE_HEIGHT;

    /// Dashboard 链接行高度: mt(8) + py(10)×2 + icon(16)
    pub const DASHBOARD_ROW_HEIGHT: f32 = 44.0;

    /// 账户信息卡片高度: py(12)×2 + avatar(44) + border(2) + 底部 spacer(8)
    pub const ACCOUNT_INFO_HEIGHT: f32 = 78.0;

    // ── Overview 紧凑卡片元素尺寸 ──

    /// Overview 状态点宽度
    pub const OVERVIEW_DOT_SIZE: f32 = 6.0;
    /// Overview 元素间距（dot-icon、icon-name 等）
    pub const OVERVIEW_GAP: f32 = 8.0;
    /// Overview Provider 图标尺寸
    pub const OVERVIEW_ICON_SIZE: f32 = 16.0;
    /// Overview 展开态配额行左侧 padding：对齐到 Provider 图标左边缘（dot(6) + gap(8) = 14）
    pub const OVERVIEW_QUOTA_ROW_PL: f32 = Self::OVERVIEW_DOT_SIZE + Self::OVERVIEW_GAP;

    // ── Overview 卡片高度 ──

    /// Overview 单行卡片高度（折叠态 / 1 配额）: py(8)×2 + content(24) + border(2)
    pub const OVERVIEW_ITEM_HEIGHT: f32 = 42.0;
    /// Overview 卡片间距
    pub const OVERVIEW_ITEM_SPACER: f32 = 8.0;

    // ── Overview 共用组件尺寸 ──

    /// 进度条固定宽度（所有布局统一）
    pub const OVERVIEW_BAR_W: f32 = 72.0;
    /// 折叠态/单行进度条高度
    pub const OVERVIEW_BAR_H: f32 = 4.0;
    /// 展开态进度条高度（比折叠态更粗，增强可读性）
    pub const OVERVIEW_EXPANDED_BAR_H: f32 = 6.0;
    /// 展开/折叠按钮方形点击区域（不可展开时用等宽空白占位保持对齐）
    pub const OVERVIEW_EXPAND_W: f32 = 24.0;

    // ── Overview 展开态行尺寸 ──

    /// 展开态配额行高
    pub const OVERVIEW_QUOTA_LINE_HEIGHT: f32 = 20.0;
    /// 展开态配额行间 gap
    pub const OVERVIEW_QUOTA_LINE_GAP: f32 = 6.0;
    /// 展开态卡片基础高度（不含配额行）: py(8)×2 + header(24) + gap(6) + border(2)
    pub const OVERVIEW_EXPANDED_BASE_HEIGHT: f32 = 48.0;

    /// 紧凑样式一张卡的高度：底框 + n 行 + (n-1) 行距。
    ///
    /// 全部配额合进一张卡，行数即可见配额数；n=0 按 1 行算（空状态占位）。
    pub const fn compact_card_height(quota_rows: usize) -> f32 {
        let rows = if quota_rows == 0 { 1 } else { quota_rows } as f32;
        Self::COMPACT_CARD_PAD_Y
            + rows * Self::COMPACT_ROW_HEIGHT
            + (rows - 1.0) * Self::COMPACT_ROW_GAP
            + Self::COMPACT_CARD_BORDER
    }

    /// 宽松样式一张卡的高度：底框 + n 行 + (n-1) 行距。
    pub const fn cozy_card_height(quota_rows: usize) -> f32 {
        let rows = if quota_rows == 0 { 1 } else { quota_rows } as f32;
        Self::COZY_CARD_PAD_Y
            + rows * Self::COZY_ROW_HEIGHT
            + (rows - 1.0) * Self::COZY_ROW_GAP
            + Self::COZY_CARD_BORDER
    }

    /// 双行样式一张卡的高度：底框 + n 组 + (n-1) 组距。
    pub const fn twoline_card_height(quota_groups: usize) -> f32 {
        let groups = if quota_groups == 0 { 1 } else { quota_groups } as f32;
        Self::TWOLINE_CARD_PAD_Y
            + groups * Self::TWOLINE_GROUP_HEIGHT
            + (groups - 1.0) * Self::TWOLINE_GROUP_GAP
            + Self::TWOLINE_CARD_BORDER
    }

    /// 最小窗口高度：1张卡片（不含 dashboard）
    pub const MIN_HEIGHT: f32 = Self::FIXED_HEIGHT + Self::CARD_HEIGHT;
    /// 紧凑样式的最小窗口高度：1 张紧凑卡。
    pub const MIN_COMPACT_HEIGHT: f32 = Self::FIXED_HEIGHT
        + Self::COMPACT_CARD_PAD_Y
        + Self::COMPACT_ROW_HEIGHT
        + Self::COMPACT_CARD_BORDER;

    /// 指定样式和可见配额数占用的卡片区高度（含卡间间距）。
    ///
    /// `quota_count == 0` 对应空态页（全部隐藏 / 无配额 / provider 缺失 / 矮卡刷新），
    /// 所有样式都预留一张 `CARD_HEIGHT` 位。
    pub const fn quota_cards_height(
        quota_count: usize,
        card_style: crate::models::QuotaCardStyle,
    ) -> f32 {
        use crate::models::QuotaCardStyle as S;
        if quota_count == 0 {
            return Self::CARD_HEIGHT;
        }
        let count = quota_count as f32;
        match card_style {
            S::Compact => Self::compact_card_height(quota_count),
            S::Cozy => Self::cozy_card_height(quota_count),
            S::TwoLine => Self::twoline_card_height(quota_count),
            S::Mini => count * Self::MINI_CARD_HEIGHT + (count - 1.0) * Self::CARD_SPACER,
            S::Bar | S::Ring => count * Self::CARD_HEIGHT + (count - 1.0) * Self::CARD_SPACER,
        }
    }

    /// 配额卡样式对应的最小窗口高度。合并卡 / 迷你卡比一张详情卡矮得多，
    /// 套用 `MIN_HEIGHT` 会让少配额页面底部留出死空白。
    pub const fn min_height_for_style(style: crate::models::QuotaCardStyle) -> f32 {
        use crate::models::QuotaCardStyle as S;
        match style {
            S::Compact => Self::MIN_COMPACT_HEIGHT,
            S::Cozy => {
                Self::FIXED_HEIGHT
                    + Self::COZY_CARD_PAD_Y
                    + Self::COZY_ROW_HEIGHT
                    + Self::COZY_CARD_BORDER
            }
            S::TwoLine => {
                Self::FIXED_HEIGHT
                    + Self::TWOLINE_CARD_PAD_Y
                    + Self::TWOLINE_GROUP_HEIGHT
                    + Self::TWOLINE_CARD_BORDER
            }
            S::Mini => Self::FIXED_HEIGHT + Self::MINI_CARD_HEIGHT,
            S::Bar | S::Ring => Self::MIN_HEIGHT,
        }
    }
    /// Overview 面板的最小窗口高度：固定区域 + 1 张紧凑卡片。
    ///
    /// 不复用 `MIN_HEIGHT`（含一张 129px 详情大卡）：单 Provider 的 Overview
    /// 内容只有一张 42px 紧凑卡，套用 `MIN_HEIGHT` 会产生 ~87px 死空白。
    pub const MIN_OVERVIEW_HEIGHT: f32 = Self::FIXED_HEIGHT + Self::OVERVIEW_ITEM_HEIGHT;
    /// 最大窗口高度
    pub const MAX_HEIGHT: f32 = 720.0;
}

/// 限流重置卡高度。没有明细也没有数量说明时为 0。
///
/// 行高和 `ui/widgets/display/reset_card.rs` 使用同一组常量，避免弹窗裁切。
pub fn reset_card_height(detail_rows: usize, summary_line: bool) -> f32 {
    if detail_rows == 0 && !summary_line {
        return 0.0;
    }

    let mut pieces = 1.0;
    let mut content = PopupLayout::RESET_LINE_HEIGHT;
    if detail_rows > 0 {
        pieces += detail_rows as f32;
        content += detail_rows as f32 * PopupLayout::RESET_ITEM_HEIGHT;
    }
    if summary_line {
        pieces += 1.0;
        content += PopupLayout::RESET_LINE_HEIGHT;
    }
    let gaps = (pieces - 1.0) * PopupLayout::RESET_CARD_GAP;
    PopupLayout::RESET_CARD_PAD_Y + PopupLayout::RESET_CARD_BORDER + content + gaps
}

/// 重置卡加上它和上方内容之间的 8px 间距。
pub fn reset_popup_extra(detail_rows: usize, summary_line: bool) -> f32 {
    let card = reset_card_height(detail_rows, summary_line);
    if card <= 0.0 {
        0.0
    } else {
        PopupLayout::CARD_SPACER + card
    }
}

/// 根据 quota 数量和是否有 dashboard 行，计算弹出窗口高度
pub fn compute_popup_height_for_quotas(quota_count: usize) -> f32 {
    compute_popup_height_detailed(quota_count, true, false, crate::models::QuotaCardStyle::Bar)
}

/// 根据每个已启用 Provider 的 Overview 卡片行数计算弹出窗口高度
///
/// `card_rows` 按 Provider 顺序给出各卡片的配额行数：`1` 为折叠/单配额的单行卡片，
/// `>1` 为展开态多行卡片。超过 `MAX_HEIGHT` 的部分仍靠内容区 scroll 处理。
pub fn compute_popup_height_for_overview(card_rows: &[usize]) -> f32 {
    if card_rows.is_empty() {
        return PopupLayout::MIN_OVERVIEW_HEIGHT;
    }
    let cards: f32 = card_rows
        .iter()
        .map(|rows| {
            if *rows > 1 {
                PopupLayout::overview_multi_item_height(*rows)
            } else {
                PopupLayout::OVERVIEW_ITEM_HEIGHT
            }
        })
        .sum();
    let spacers = card_rows.len().saturating_sub(1) as f32 * PopupLayout::OVERVIEW_ITEM_SPACER;
    let raw = PopupLayout::FIXED_HEIGHT + cards + spacers;
    raw.clamp(PopupLayout::MIN_OVERVIEW_HEIGHT, PopupLayout::MAX_HEIGHT)
}

impl PopupLayout {
    /// 计算展开态多行布局的卡片高度
    pub fn overview_multi_item_height(quota_rows: usize) -> f32 {
        let rows = quota_rows.max(1);
        let lines_height = rows as f32 * Self::OVERVIEW_QUOTA_LINE_HEIGHT;
        let lines_gap = if rows > 1 {
            (rows - 1) as f32 * Self::OVERVIEW_QUOTA_LINE_GAP
        } else {
            0.0
        };
        Self::OVERVIEW_EXPANDED_BASE_HEIGHT + lines_height + lines_gap
    }
}

/// 计算弹出窗口高度（统一所有可选区域的高度因素）
pub fn compute_popup_height_detailed(
    quota_count: usize,
    has_dashboard: bool,
    has_account_info: bool,
    card_style: crate::models::QuotaCardStyle,
) -> f32 {
    let cards_height = PopupLayout::quota_cards_height(quota_count, card_style);
    let dashboard_height = if has_dashboard {
        PopupLayout::DASHBOARD_ROW_HEIGHT
    } else {
        0.0
    };
    let account_height = if has_account_info {
        PopupLayout::ACCOUNT_INFO_HEIGHT
    } else {
        0.0
    };

    let raw_height = PopupLayout::FIXED_HEIGHT + cards_height + dashboard_height + account_height;

    raw_height.clamp(
        PopupLayout::min_height_for_style(card_style),
        PopupLayout::MAX_HEIGHT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FIXED_HEIGHT 应等于各组件之和 + GPUI 隐式偏移
    #[test]
    fn test_fixed_height_consistency() {
        let sum = PopupLayout::HEADER_HEIGHT
            + PopupLayout::NAV_HEIGHT
            + PopupLayout::CONTENT_PADDING
            + PopupLayout::FOOTER_HEIGHT
            + PopupLayout::GPUI_IMPLICIT_OFFSET;
        assert!(
            (sum - PopupLayout::FIXED_HEIGHT).abs() < f32::EPSILON,
            "FIXED_HEIGHT ({}) should equal sum of parts ({})",
            PopupLayout::FIXED_HEIGHT,
            sum
        );
    }

    #[test]
    fn test_popup_height_single_quota() {
        let h = compute_popup_height_for_quotas(1);
        let expected = PopupLayout::FIXED_HEIGHT
            + PopupLayout::CARD_HEIGHT
            + PopupLayout::DASHBOARD_ROW_HEIGHT;
        assert_eq!(h, expected);
    }

    #[test]
    fn test_popup_height_two_quotas() {
        let h = compute_popup_height_for_quotas(2);
        let expected = PopupLayout::FIXED_HEIGHT
            + 2.0 * PopupLayout::CARD_HEIGHT
            + 1.0 * PopupLayout::CARD_SPACER
            + PopupLayout::DASHBOARD_ROW_HEIGHT;
        assert!((h - expected).abs() < f32::EPSILON);
    }

    #[test]
    fn test_popup_height_three_quotas() {
        let h = compute_popup_height_for_quotas(3);
        let expected = PopupLayout::FIXED_HEIGHT
            + 3.0 * PopupLayout::CARD_HEIGHT
            + 2.0 * PopupLayout::CARD_SPACER
            + PopupLayout::DASHBOARD_ROW_HEIGHT;
        assert!((h - expected).abs() < f32::EPSILON);
        assert!(h <= PopupLayout::MAX_HEIGHT);
    }

    #[test]
    fn test_popup_height_clamps_to_maximum() {
        assert_eq!(compute_popup_height_for_quotas(20), PopupLayout::MAX_HEIGHT);
    }

    #[test]
    fn expanded_history_grows_by_replaced_block() {
        assert!(
            (PopupLayout::CARD_HISTORY_EXPANDED_PLOT_HEIGHT
                + PopupLayout::CARD_HISTORY_AXIS_CHROME
                - PopupLayout::CARD_HEIGHT)
                .abs()
                < f32::EPSILON
        );
        assert_eq!(PopupLayout::expanded_history_extra(false), 65.0);
        assert_eq!(PopupLayout::expanded_history_extra(true), 49.0);
    }

    #[test]
    fn test_popup_height_monotonically_increases() {
        let mut prev = compute_popup_height_for_quotas(1);
        for n in 2..=8 {
            let h = compute_popup_height_for_quotas(n);
            assert!(h >= prev, "height should be non-decreasing");
            prev = h;
        }
    }

    #[test]
    fn test_popup_height_without_dashboard() {
        use crate::models::QuotaCardStyle;

        let with = compute_popup_height_detailed(2, true, false, QuotaCardStyle::Bar);
        let without = compute_popup_height_detailed(2, false, false, QuotaCardStyle::Bar);
        assert!(with > without);
        assert!((with - without - PopupLayout::DASHBOARD_ROW_HEIGHT).abs() < f32::EPSILON);
    }

    #[test]
    fn test_popup_height_with_account_info() {
        use crate::models::QuotaCardStyle;

        let without = compute_popup_height_detailed(2, true, false, QuotaCardStyle::Bar);
        let with = compute_popup_height_detailed(2, true, true, QuotaCardStyle::Bar);
        assert!(with > without);
        assert!((with - without - PopupLayout::ACCOUNT_INFO_HEIGHT).abs() < f32::EPSILON);
    }

    // ── 紧凑样式高度 ──────────────────────────────────

    /// 紧凑卡 = 底框 + n 行 + (n-1) 行距；n=0 按 1 行占位。
    #[test]
    fn compact_card_height_formula() {
        // 1 行: 20 + 22 + 0 + 2 = 44
        assert!((PopupLayout::compact_card_height(1) - 44.0).abs() < f32::EPSILON);
        // 5 行: 20 + 5*22 + 4*4 + 2 = 148
        assert!((PopupLayout::compact_card_height(5) - 148.0).abs() < f32::EPSILON);
        assert_eq!(
            PopupLayout::compact_card_height(0),
            PopupLayout::compact_card_height(1)
        );
    }

    /// 紧凑样式 5 条配额只占一张合并卡的高度，显著矮于逐卡布局且没有卡间 spacer。
    #[test]
    fn compact_popup_height_uses_single_card() {
        use crate::models::QuotaCardStyle;

        let h = compute_popup_height_detailed(5, true, false, QuotaCardStyle::Compact);
        let expected = PopupLayout::FIXED_HEIGHT
            + PopupLayout::compact_card_height(5)
            + PopupLayout::DASHBOARD_ROW_HEIGHT;
        assert!((h - expected).abs() < f32::EPSILON);

        let bar_h = compute_popup_height_detailed(5, true, false, QuotaCardStyle::Bar);
        assert!(h < bar_h);
    }

    /// quota_count == 0 是空态页（全部隐藏 / 无配额 / provider 缺失），
    /// 渲染的是 ~100px 空态卡而非配额卡，所有样式都预留一张大卡位。
    #[test]
    fn popup_height_zero_quotas_reserves_empty_state_slot() {
        use crate::models::QuotaCardStyle;

        let expected = PopupLayout::FIXED_HEIGHT + PopupLayout::CARD_HEIGHT;
        for style in [
            QuotaCardStyle::Bar,
            QuotaCardStyle::Ring,
            QuotaCardStyle::Mini,
            QuotaCardStyle::TwoLine,
            QuotaCardStyle::Cozy,
            QuotaCardStyle::Compact,
        ] {
            let h = compute_popup_height_detailed(0, false, false, style);
            assert_eq!(h, expected, "style {style:?}");
        }
    }

    /// 紧凑样式的最小窗口高度按一张紧凑卡算，单配额时不留死空白。
    #[test]
    fn compact_min_height_is_style_aware() {
        use crate::models::QuotaCardStyle;

        const {
            assert!(PopupLayout::MIN_COMPACT_HEIGHT < PopupLayout::MIN_HEIGHT);
        }
        assert_eq!(
            PopupLayout::min_height_for_style(QuotaCardStyle::Compact),
            PopupLayout::MIN_COMPACT_HEIGHT
        );
        assert_eq!(
            PopupLayout::min_height_for_style(QuotaCardStyle::Bar),
            PopupLayout::MIN_HEIGHT
        );
        let h = compute_popup_height_detailed(1, false, false, QuotaCardStyle::Compact);
        assert_eq!(h, PopupLayout::MIN_COMPACT_HEIGHT);
    }

    // ── 宽松 / 双行 / 迷你卡高度 ──────────────────────────

    /// 宽松卡 = 底框 + n 行 + (n-1) 行距；双行卡 = 底框 + n 组 + (n-1) 组距。
    #[test]
    fn cozy_and_twoline_card_height_formulas() {
        // 宽松 5 行: 24 + 5*30 + 4*8 + 2 = 208
        assert!((PopupLayout::cozy_card_height(5) - 208.0).abs() < f32::EPSILON);
        // 双行 5 组: 24 + 5*38 + 4*10 + 2 = 256
        assert!((PopupLayout::twoline_card_height(5) - 256.0).abs() < f32::EPSILON);
        assert_eq!(
            PopupLayout::cozy_card_height(0),
            PopupLayout::cozy_card_height(1)
        );
        assert_eq!(
            PopupLayout::twoline_card_height(0),
            PopupLayout::twoline_card_height(1)
        );
    }

    /// 四种省空间样式 5 条配额都应显著矮于逐卡布局；高度序 双行 > 宽松 > 紧凑。
    #[test]
    fn merged_styles_use_single_card() {
        use crate::models::QuotaCardStyle;

        let bar_h = compute_popup_height_detailed(5, true, false, QuotaCardStyle::Bar);
        let cozy = compute_popup_height_detailed(5, true, false, QuotaCardStyle::Cozy);
        let twoline = compute_popup_height_detailed(5, true, false, QuotaCardStyle::TwoLine);
        let compact = compute_popup_height_detailed(5, true, false, QuotaCardStyle::Compact);
        let mini = compute_popup_height_detailed(5, true, false, QuotaCardStyle::Mini);

        assert!(cozy < bar_h && twoline < bar_h && mini < bar_h);
        assert!(compact < cozy && cozy < twoline);
        // 迷你卡逐条小卡：n*56 + (n-1)*8
        let expected_mini = PopupLayout::FIXED_HEIGHT
            + 5.0 * PopupLayout::MINI_CARD_HEIGHT
            + 4.0 * PopupLayout::CARD_SPACER
            + PopupLayout::DASHBOARD_ROW_HEIGHT;
        assert!((mini - expected_mini).abs() < f32::EPSILON);
    }

    /// 每种样式的最小窗口高度都按自己的单卡算。
    #[test]
    fn min_height_is_style_aware_for_all_styles() {
        use crate::models::QuotaCardStyle;

        assert!(PopupLayout::min_height_for_style(QuotaCardStyle::Cozy) < PopupLayout::MIN_HEIGHT);
        assert!(
            PopupLayout::min_height_for_style(QuotaCardStyle::TwoLine) < PopupLayout::MIN_HEIGHT
        );
        assert_eq!(
            PopupLayout::min_height_for_style(QuotaCardStyle::Mini),
            PopupLayout::FIXED_HEIGHT + PopupLayout::MINI_CARD_HEIGHT
        );
        let h = compute_popup_height_detailed(1, false, false, QuotaCardStyle::Mini);
        assert_eq!(h, PopupLayout::FIXED_HEIGHT + PopupLayout::MINI_CARD_HEIGHT);
    }

    #[test]
    fn reset_card_height_counts_type_and_both_timestamps() {
        assert_eq!(reset_card_height(0, false), 0.0);
        let one = reset_card_height(1, false);
        let expected = PopupLayout::RESET_CARD_PAD_Y
            + PopupLayout::RESET_CARD_BORDER
            + PopupLayout::RESET_LINE_HEIGHT
            + PopupLayout::RESET_CARD_GAP
            + PopupLayout::RESET_ITEM_HEIGHT;
        assert!((one - expected).abs() < f32::EPSILON);
        assert!(
            (reset_popup_extra(1, false) - (PopupLayout::CARD_SPACER + one)).abs() < f32::EPSILON
        );
        assert!(reset_card_height(1, true) > one);
    }

    // ── Overview 高度计算 ──────────────────────────────────

    #[test]
    fn overview_height_empty_has_minimum() {
        let h = compute_popup_height_for_overview(&[]);
        let expected = PopupLayout::FIXED_HEIGHT + PopupLayout::OVERVIEW_ITEM_HEIGHT;
        assert!((h - expected).abs() < f32::EPSILON);
    }

    #[test]
    fn overview_height_single_provider() {
        let h = compute_popup_height_for_overview(&[1]);
        let raw = PopupLayout::FIXED_HEIGHT + PopupLayout::OVERVIEW_ITEM_HEIGHT;
        let expected = raw.clamp(PopupLayout::MIN_OVERVIEW_HEIGHT, PopupLayout::MAX_HEIGHT);
        assert!((h - expected).abs() < f32::EPSILON);
        // 单 Provider 时窗口紧贴内容，不应多出死空白
        assert!((h - raw).abs() < f32::EPSILON);
    }

    #[test]
    fn overview_height_multiple_providers() {
        let h = compute_popup_height_for_overview(&[1, 1, 1]);
        let expected = PopupLayout::FIXED_HEIGHT
            + 3.0 * PopupLayout::OVERVIEW_ITEM_HEIGHT
            + 2.0 * PopupLayout::OVERVIEW_ITEM_SPACER;
        assert!((h - expected).abs() < f32::EPSILON);
    }

    #[test]
    fn overview_height_clamps_to_max() {
        let h = compute_popup_height_for_overview(&[1; 100]);
        assert_eq!(h, PopupLayout::MAX_HEIGHT);
    }

    /// 展开态卡片按多行高度计算，窗口跟着长高（否则重开弹窗会立刻溢出滚动）
    #[test]
    fn overview_height_expanded_card_is_taller() {
        let collapsed = compute_popup_height_for_overview(&[1, 1]);
        let expanded = compute_popup_height_for_overview(&[3, 1]);
        let expected = PopupLayout::FIXED_HEIGHT
            + PopupLayout::overview_multi_item_height(3)
            + PopupLayout::OVERVIEW_ITEM_HEIGHT
            + PopupLayout::OVERVIEW_ITEM_SPACER;
        assert!((expanded - expected).abs() < f32::EPSILON);
        assert!(expanded > collapsed);
    }

    // ── 展开态多行高度 ──────────────────────────────────

    #[test]
    fn multi_item_height_increases_with_rows() {
        let h1 = PopupLayout::overview_multi_item_height(1);
        let h2 = PopupLayout::overview_multi_item_height(2);
        let h3 = PopupLayout::overview_multi_item_height(3);
        assert!(h2 > h1);
        assert!(h3 > h2);
    }

    #[test]
    fn multi_item_height_single_row_matches_formula() {
        // base(48) + 1×line(20) + 0×gap = 68
        let h = PopupLayout::overview_multi_item_height(1);
        assert!((h - 68.0).abs() < f32::EPSILON);
    }

    #[test]
    fn multi_item_height_two_rows_matches_formula() {
        // base(48) + 2×line(20) + 1×gap(6) = 94
        let h = PopupLayout::overview_multi_item_height(2);
        assert!((h - 94.0).abs() < f32::EPSILON);
    }
}
