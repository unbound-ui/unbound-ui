use unbound_abi::Edges;
use unbound_math::{Rect, Vec2};

use crate::{AppKey, Modifiers};

pub const FOCUS_VISUAL_MARGIN: f32 = 4.0;

pub const SCROLL_PAGE_VIEWPORT_RATIO: f32 = 0.85;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BringIntoViewRequest {
    pub target: u64,
    pub margin: f32,
}

impl BringIntoViewRequest {
    #[must_use]
    pub const fn new(target: u64) -> Self {
        Self {
            target,
            margin: FOCUS_VISUAL_MARGIN,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScrollPageAction {
    PageUp,
    PageDown,
    Home,
    End,
}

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
        (t_max - v_max).min(t_min - v_min)
    } else {
        0.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NestedScrollLayer {
    pub viewport: Rect,
    pub sticky_insets: Edges,
    pub current_offset: Vec2,
    pub max_offset: Vec2,
}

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

        let safe_target = Rect::new(20.0, 140.0, 100.0, 30.0);
        assert_eq!(
            compute_minimal_scroll_delta(safe_target, viewport, sticky, FOCUS_VISUAL_MARGIN),
            Vec2::ZERO
        );

        let under_sticky = Rect::new(20.0, 110.0, 100.0, 30.0);
        let delta_up =
            compute_minimal_scroll_delta(under_sticky, viewport, sticky, FOCUS_VISUAL_MARGIN);
        assert!((delta_up.y - (-26.0)).abs() < 1e-4, "got {delta_up:?}");

        let below_bottom = Rect::new(20.0, 260.0, 100.0, 30.0);
        let delta_down =
            compute_minimal_scroll_delta(below_bottom, viewport, sticky, FOCUS_VISUAL_MARGIN);
        assert!((delta_down.y - 10.0).abs() < 1e-4, "got {delta_down:?}");
    }

    #[test]
    fn nested_bring_into_view_solves_inner_to_outer_and_accumulates_offset() {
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
        assert!((deltas[0].y - 104.0).abs() < 1e-4, "inner={:?}", deltas[0]);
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
