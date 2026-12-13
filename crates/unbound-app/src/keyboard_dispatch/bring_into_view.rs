//! 布局后嵌套自动 `BringIntoView` 最小位移求解与 Step 4 滚区键盘翻页（ADR-0108）。
//!
//! 本模块提供纯几何与按键分类函数，支持高覆盖率无头单测：
//! - `compute_minimal_scroll_delta`：外扩 `FocusVisualMargin`（默认 `4.0px`）并扣减
//!   `ScrollableArea::sticky_insets`，以最小位移钳制目标矩形落入可见安全区；
//! - `compute_nested_bring_into_view_deltas`：沿祖先 `ScrollableArea` 链自内向外逐层求解并累加位移；
//! - `classify_scroll_page_key`：识别 Step 4 滚动容器翻页按键（`PageUp`/`PageDown`/`Home`/`End`）。

use unbound_abi::Edges;
use unbound_math::{Rect, Vec2};

use crate::{AppKey, Modifiers};

/// 焦点框视觉安全外边距（逻辑像素，避免焦点环被滚动视口边缘裁切）。
pub const FOCUS_VISUAL_MARGIN: f32 = 4.0;

/// Step 4 `PageUp` / `PageDown` 单页翻页占视口高度的比例（`85%`）。
pub const SCROLL_PAGE_VIEWPORT_RATIO: f32 = 0.85;

/// 延迟到布局与滚动区收敛后执行的自动滚入视口请求。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BringIntoViewRequest {
    /// 目标节点键（真实聚焦节点、`ActiveDescendant` 虚拟子项或无障碍 `ScrollIntoView` 目标）。
    pub target: u64,
    /// 焦点框安全外边距（默认 [`FOCUS_VISUAL_MARGIN`] = `4.0px`）。
    pub margin: f32,
}

impl BringIntoViewRequest {
    /// 以默认视觉安全外边距创建自动滚入视口请求。
    #[must_use]
    pub const fn new(target: u64) -> Self {
        Self {
            target,
            margin: FOCUS_VISUAL_MARGIN,
        }
    }
}

/// Step 4 最近可滚祖先 `ScrollableArea` 键盘翻页命令。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScrollPageAction {
    /// 向上翻一页（`-0.85 * viewport.height`）。
    PageUp,
    /// 向下翻一页（`+0.85 * viewport.height`）。
    PageDown,
    /// 滚动至顶部（`Home` 或 `Ctrl+Home`）。
    Home,
    /// 滚动至底部（`End` 或 `Ctrl+End`）。
    End,
}

/// 纯函数：识别 Step 4 滚区翻页按键。
///
/// - `PageUp` / `PageDown`：严格要求无修饰键；
/// - `Home` / `End`：支持裸按与 `Ctrl+Home` / `Ctrl+End`（不含 `Alt`/`Meta`/`Shift`）。
#[must_use]
pub const fn classify_scroll_page_key(
    key: AppKey,
    modifiers: Modifiers,
) -> Option<ScrollPageAction> {
    if modifiers.alt || modifiers.meta || modifiers.shift {
        return None;
    }
    match key {
        AppKey::PageUp if !modifiers.ctrl => Some(ScrollPageAction::PageUp),
        AppKey::PageDown if !modifiers.ctrl => Some(ScrollPageAction::PageDown),
        AppKey::Home => Some(ScrollPageAction::Home),
        AppKey::End => Some(ScrollPageAction::End),
        _ => None,
    }
}

/// 纯函数：计算使 `target` 外扩 `margin` 后完全落入 `viewport` 扣减 `sticky_insets` 后的最小滚动增量。
///
/// 返回值语义与 `ScrollState::scroll_by` 一致：
/// - `delta.y > 0` 表示向下滚动内容（增大 `offset.y`，目标在屏幕中向上移动）；
/// - `delta.y < 0` 表示向上滚动内容（减小 `offset.y`，目标在屏幕中向下移动）；
/// - 目标已在安全区内时返回 `Vec2::ZERO`。
#[must_use]
pub fn compute_minimal_scroll_delta(
    target: Rect,
    viewport: Rect,
    sticky_insets: Edges,
    margin: f32,
) -> Vec2 {
    if viewport.width() <= 0.0 || viewport.height() <= 0.0 {
        return Vec2::ZERO;
    }
    let m = margin.max(0.0);
    let t_left = target.origin.x - m;
    let t_right = target.max().x + m;
    let t_top = target.origin.y - m;
    let t_bottom = target.max().y + m;

    let v_left = viewport.origin.x + sticky_insets.left.max(0.0);
    let v_right = (viewport.max().x - sticky_insets.right.max(0.0)).max(v_left);
    let v_top = viewport.origin.y + sticky_insets.top.max(0.0);
    let v_bottom = (viewport.max().y - sticky_insets.bottom.max(0.0)).max(v_top);

    let dx = compute_axis_minimal_delta(t_left, t_right, v_left, v_right);
    let dy = compute_axis_minimal_delta(t_top, t_bottom, v_top, v_bottom);
    Vec2::new(dx, dy)
}

#[inline]
fn compute_axis_minimal_delta(t_min: f32, t_max: f32, v_min: f32, v_max: f32) -> f32 {
    if t_min < v_min {
        t_min - v_min
    } else if t_max > v_max {
        // 若目标比视口更高/更宽，优先对齐起始边避免越过起始边界。
        (t_max - v_max).min(t_min - v_min)
    } else {
        0.0
    }
}

/// 嵌套滚动区单层几何约束快照（供纯函数自内向外求解与无头单测使用）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NestedScrollLayer {
    /// 该滚动区在窗口坐标系下的视口矩形。
    pub viewport: Rect,
    /// 吸顶表头/底栏安全内缩。
    pub sticky_insets: Edges,
    /// 当前滚动偏移量。
    pub current_offset: Vec2,
    /// 最大合法滚动偏移量（`content_size - viewport_size`，非负）。
    pub max_offset: Vec2,
}

/// 纯函数：沿祖先滚动区列表（由内向外）迭代求解每层实际钳制后的滚动增量。
///
/// 每层实际生效的偏移量 `actual_delta` 会同步从目标矩形的窗口坐标中扣除，
/// 供更外层滚动区基于更新后的可见位置继续最小位移求解。
#[must_use]
pub fn compute_nested_bring_into_view_deltas(
    mut target_rect: Rect,
    margin: f32,
    layers_inner_to_outer: &[NestedScrollLayer],
) -> Vec<Vec2> {
    let mut deltas = Vec::with_capacity(layers_inner_to_outer.len());
    for layer in layers_inner_to_outer {
        let desired =
            compute_minimal_scroll_delta(target_rect, layer.viewport, layer.sticky_insets, margin);
        let next_x = (layer.current_offset.x + desired.x).clamp(0.0, layer.max_offset.x.max(0.0));
        let next_y = (layer.current_offset.y + desired.y).clamp(0.0, layer.max_offset.y.max(0.0));
        let actual = Vec2::new(
            next_x - layer.current_offset.x,
            next_y - layer.current_offset.y,
        );
        target_rect.origin.x -= actual.x;
        target_rect.origin.y -= actual.y;
        deltas.push(actual);
    }
    deltas
}

#[cfg(test)]
mod tests {
    use unbound_abi::Edges;
    use unbound_math::{Rect, Vec2};

    use crate::keyboard_dispatch::bring_into_view::{
        FOCUS_VISUAL_MARGIN, NestedScrollLayer, ScrollPageAction, classify_scroll_page_key,
        compute_minimal_scroll_delta, compute_nested_bring_into_view_deltas,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn minimal_scroll_respects_focus_margin_and_sticky_header_insets() {
        let viewport = Rect::new(0.0, 100.0, 400.0, 200.0);
        let sticky = Edges::ltrb(0.0, 32.0, 0.0, 16.0);

        // 目标位于吸顶表头下方安全区内：无需滚动。
        let safe_target = Rect::new(20.0, 140.0, 100.0, 30.0);
        assert_eq!(
            compute_minimal_scroll_delta(safe_target, viewport, sticky, FOCUS_VISUAL_MARGIN),
            Vec2::ZERO
        );

        // 目标顶边被 32px 吸顶表头遮挡（y = 110 < 132 + 4）：向上回滚 -26px。
        let under_sticky = Rect::new(20.0, 110.0, 100.0, 30.0);
        let delta_up =
            compute_minimal_scroll_delta(under_sticky, viewport, sticky, FOCUS_VISUAL_MARGIN);
        assert!((delta_up.y - (-26.0)).abs() < 1e-4, "got {delta_up:?}");

        // 目标底边越出底部安全区（max_y = 290，外扩 4px = 294，底安全边 = 284）：向下滚 +10px。
        let below_bottom = Rect::new(20.0, 260.0, 100.0, 30.0);
        let delta_down =
            compute_minimal_scroll_delta(below_bottom, viewport, sticky, FOCUS_VISUAL_MARGIN);
        assert!((delta_down.y - 10.0).abs() < 1e-4, "got {delta_down:?}");
    }

    #[test]
    fn nested_bring_into_view_solves_inner_to_outer_and_accumulates_offset() {
        // 外层视口 [0..300]，内层视口位于 [250..450]（内层本身在页面底部半露）。
        // 目标位于内层内容下方 y = 520..550。
        let inner = NestedScrollLayer {
            viewport: Rect::new(0.0, 250.0, 300.0, 200.0),
            sticky_insets: Edges::ZERO,
            current_offset: Vec2::ZERO,
            max_offset: Vec2::new(0.0, 400.0),
        };
        let outer = NestedScrollLayer {
            viewport: Rect::new(0.0, 0.0, 300.0, 300.0),
            sticky_insets: Edges::ltrb(0.0, 24.0, 0.0, 0.0),
            current_offset: Vec2::ZERO,
            max_offset: Vec2::new(0.0, 600.0),
        };
        let target = Rect::new(10.0, 520.0, 80.0, 30.0);
        let deltas =
            compute_nested_bring_into_view_deltas(target, FOCUS_VISUAL_MARGIN, &[inner, outer]);
        assert_eq!(deltas.len(), 2);
        // 内层滚入：target bottom 550 + 4 = 554 -> 视口底 450，需要内层滚动 +104px，
        // 之后目标落到 [416..446]。
        assert!((deltas[0].y - 104.0).abs() < 1e-4, "inner={:?}", deltas[0]);
        // 外层继续接力：目标底 446 + 4 = 450 -> 外层视口底 300，需要外层滚动 +150px。
        assert!((deltas[1].y - 150.0).abs() < 1e-4, "outer={:?}", deltas[1]);
    }

    #[test]
    fn scroll_page_key_classification_supports_ctrl_home_end_and_rejects_alt_shift() {
        let bare = Modifiers::default();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };

        assert_eq!(
            classify_scroll_page_key(AppKey::PageUp, bare),
            Some(ScrollPageAction::PageUp)
        );
        assert_eq!(
            classify_scroll_page_key(AppKey::PageDown, bare),
            Some(ScrollPageAction::PageDown)
        );
        assert_eq!(classify_scroll_page_key(AppKey::PageDown, ctrl), None);
        assert_eq!(
            classify_scroll_page_key(AppKey::Home, bare),
            Some(ScrollPageAction::Home)
        );
        assert_eq!(
            classify_scroll_page_key(AppKey::Home, ctrl),
            Some(ScrollPageAction::Home)
        );
        assert_eq!(
            classify_scroll_page_key(AppKey::End, ctrl),
            Some(ScrollPageAction::End)
        );
        assert_eq!(classify_scroll_page_key(AppKey::End, shift), None);
    }
}
