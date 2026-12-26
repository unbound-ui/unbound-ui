use unbound_math::{Rect, Vec2};
use unbound_widgets::{ControlState, PointerPhase};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VStack {
    bounds: Rect,
    cursor_y: f32,
    gap: f32,
}

impl VStack {
    #[must_use]
    pub const fn new(bounds: Rect, gap: f32) -> Self {
        Self {
            bounds,
            cursor_y: bounds.origin.y,
            gap: if gap.is_finite() && gap > 0.0 {
                gap
            } else {
                0.0
            },
        }
    }

    pub fn next(&mut self, height: f32) -> Option<Rect> {
        if !height.is_finite() {
            return None;
        }
        let h = height.max(0.0);
        let bottom = self.bounds.origin.y + self.bounds.size.y;
        if self.cursor_y + h > bottom {
            return None;
        }
        let rect = Rect::new(self.bounds.origin.x, self.cursor_y, self.bounds.size.x, h);
        self.cursor_y += h + self.gap;
        Some(rect)
    }

    #[must_use]
    pub fn take_remaining(&mut self) -> Rect {
        let bottom = self.bounds.origin.y + self.bounds.size.y;
        let h = (bottom - self.cursor_y).max(0.0);
        let rect = Rect::new(self.bounds.origin.x, self.cursor_y, self.bounds.size.x, h);
        self.cursor_y = bottom;
        rect
    }

    #[must_use]
    pub const fn cursor_y(&self) -> f32 {
        self.cursor_y
    }

    #[must_use]
    pub fn remaining_height(&self) -> f32 {
        (self.bounds.origin.y + self.bounds.size.y - self.cursor_y).max(0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HStack {
    bounds: Rect,
    left_x: f32,
    right_x: f32,
    gap: f32,
}

impl HStack {
    #[must_use]
    pub fn new(bounds: Rect, gap: f32) -> Self {
        Self {
            bounds,
            left_x: bounds.origin.x,
            right_x: bounds.origin.x + bounds.size.x,
            gap: if gap.is_finite() && gap > 0.0 {
                gap
            } else {
                0.0
            },
        }
    }

    pub fn next_left(&mut self, width: f32) -> Option<Rect> {
        if !width.is_finite() {
            return None;
        }
        let w = width.max(0.0);
        if self.left_x + w > self.right_x {
            return None;
        }
        let rect = Rect::new(self.left_x, self.bounds.origin.y, w, self.bounds.size.y);
        self.left_x += w + self.gap;
        Some(rect)
    }

    pub fn next_right(&mut self, width: f32) -> Option<Rect> {
        if !width.is_finite() {
            return None;
        }
        let w = width.max(0.0);
        if self.right_x - w < self.left_x {
            return None;
        }
        self.right_x -= w;
        let rect = Rect::new(self.right_x, self.bounds.origin.y, w, self.bounds.size.y);
        self.right_x -= self.gap;
        Some(rect)
    }

    #[must_use]
    pub fn remaining(&self) -> Rect {
        Rect::new(
            self.left_x,
            self.bounds.origin.y,
            (self.right_x - self.left_x).max(0.0),
            self.bounds.size.y,
        )
    }
}

#[derive(Clone, Debug)]
pub struct WidgetRouter<A> {
    targets: Vec<(Rect, A)>,
    cursor: Option<Vec2>,
    hovered: Option<A>,
}

impl<A> Default for WidgetRouter<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A> WidgetRouter<A> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            targets: Vec::new(),
            cursor: None,
            hovered: None,
        }
    }

    pub fn begin_frame(&mut self) {
        self.targets.clear();
    }

    pub fn register(&mut self, rect: Rect, action: A) {
        self.targets.push((rect, action));
    }

    #[must_use]
    pub const fn cursor(&self) -> Option<Vec2> {
        self.cursor
    }

    #[must_use]
    pub fn control_state(&self, rect: Rect, selected: bool, disabled: bool) -> ControlState {
        let phase = if disabled {
            PointerPhase::Idle
        } else if self.cursor.is_some_and(|p| point_in_rect(p, rect)) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        };
        ControlState {
            phase,
            focused: false,
            focus_visible: false,
            disabled,
            selected,
        }
    }
}

impl<A: Clone + PartialEq> WidgetRouter<A> {
    fn hit_test_ref(&self, point: Vec2) -> Option<&A> {
        self.targets
            .iter()
            .rev()
            .find_map(|(rect, action)| point_in_rect(point, *rect).then_some(action))
    }

    #[must_use]
    pub fn hit_test(&self, point: Vec2) -> Option<A> {
        self.hit_test_ref(point).cloned()
    }

    pub fn on_pointer_move(&mut self, point: Vec2) -> bool {
        self.cursor = Some(point);
        let next = self.hit_test_ref(point);
        if next != self.hovered.as_ref() {
            self.hovered = next.cloned();
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollState {
    offset_y: f32,
}

impl ScrollState {
    #[must_use]
    pub const fn new() -> Self {
        Self { offset_y: 0.0 }
    }

    #[must_use]
    pub const fn offset_y(&self) -> f32 {
        self.offset_y
    }

    pub fn scroll_by(&mut self, delta_y: f32, content_height: f32, viewport_height: f32) -> bool {
        if !delta_y.is_finite() || !content_height.is_finite() || !viewport_height.is_finite() {
            return false;
        }
        let max_scroll = (content_height - viewport_height).max(0.0);
        let next = (self.offset_y + delta_y).clamp(0.0, max_scroll);
        if (next - self.offset_y).abs() > 1e-3 {
            self.offset_y = next;
            true
        } else {
            false
        }
    }

    pub fn reset(&mut self) {
        self.offset_y = 0.0;
    }
}

fn point_in_rect(point: Vec2, rect: Rect) -> bool {
    point.x >= rect.origin.x
        && point.x <= rect.origin.x + rect.size.x
        && point.y >= rect.origin.y
        && point.y <= rect.origin.y + rect.size.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vstack_and_hstack_allocate_non_overlapping_rects() {
        let mut vs = VStack::new(Rect::new(10.0, 20.0, 400.0, 200.0), 8.0);
        let r1 = vs.next(44.0).expect("first row");
        let r2 = vs.next(68.0).expect("second row");
        assert_eq!(r1, Rect::new(10.0, 20.0, 400.0, 44.0));
        assert_eq!(r2, Rect::new(10.0, 72.0, 400.0, 68.0));
        let rem = vs.take_remaining();
        assert_eq!(rem, Rect::new(10.0, 148.0, 400.0, 72.0));
        assert_eq!(vs.remaining_height(), 0.0);

        let mut hs = HStack::new(Rect::new(0.0, 0.0, 300.0, 32.0), 8.0);
        let left = hs.next_left(80.0).expect("left item");
        let right = hs.next_right(100.0).expect("right item");
        assert_eq!(left, Rect::new(0.0, 0.0, 80.0, 32.0));
        assert_eq!(right, Rect::new(200.0, 0.0, 100.0, 32.0));
        assert!(hs.next_left(120.0).is_none());
    }

    #[test]
    fn widget_router_tracks_hover_transitions_and_topmost_hit() {
        let mut router = WidgetRouter::new();
        let card = Rect::new(0.0, 0.0, 400.0, 68.0);
        let btn = Rect::new(300.0, 20.0, 80.0, 28.0);
        router.register(card, "select-card");
        router.register(btn, "click-btn");

        assert!(router.on_pointer_move(Vec2::new(50.0, 30.0)));
        assert!(!router.on_pointer_move(Vec2::new(60.0, 30.0)));
        assert_eq!(router.hit_test(Vec2::new(320.0, 30.0)), Some("click-btn"));
        assert!(router.on_pointer_move(Vec2::new(320.0, 30.0)));
        assert_eq!(
            router.control_state(btn, false, false).phase,
            PointerPhase::Hovered
        );
    }

    #[test]
    fn scroll_state_clamps_within_bounds() {
        let mut scroll = ScrollState::new();
        assert!(scroll.scroll_by(120.0, 500.0, 200.0));
        assert_eq!(scroll.offset_y(), 120.0);
        assert!(scroll.scroll_by(999.0, 500.0, 200.0));
        assert_eq!(scroll.offset_y(), 300.0);
        assert!(!scroll.scroll_by(50.0, 500.0, 200.0));
        scroll.reset();
        assert_eq!(scroll.offset_y(), 0.0);
    }

    #[test]
    fn stacks_and_scroll_guard_non_finite_inputs() {
        let mut vs = VStack::new(Rect::new(0.0, 0.0, 100.0, 100.0), f32::INFINITY);
        assert!(vs.next(f32::NAN).is_none());
        assert!(vs.next(f32::INFINITY).is_none());
        assert_eq!(vs.next(20.0), Some(Rect::new(0.0, 0.0, 100.0, 20.0)));
        assert_eq!(vs.cursor_y(), 20.0);

        let mut hs = HStack::new(Rect::new(0.0, 0.0, 100.0, 32.0), f32::NAN);
        assert!(hs.next_left(f32::NAN).is_none());
        assert!(hs.next_right(f32::INFINITY).is_none());
        assert_eq!(hs.next_left(30.0), Some(Rect::new(0.0, 0.0, 30.0, 32.0)));

        let mut scroll = ScrollState::new();
        assert!(!scroll.scroll_by(f32::NAN, 500.0, 200.0));
        assert!(!scroll.scroll_by(10.0, f32::INFINITY, 200.0));
        assert_eq!(scroll.offset_y(), 0.0);
    }

    #[test]
    fn widget_router_avoids_cloning_when_hover_target_is_unchanged() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[derive(Debug)]
        struct CountingAction {
            id: u32,
            clones: Arc<AtomicUsize>,
        }

        impl PartialEq for CountingAction {
            fn eq(&self, other: &Self) -> bool {
                self.id == other.id
            }
        }

        impl Clone for CountingAction {
            fn clone(&self) -> Self {
                self.clones.fetch_add(1, Ordering::Relaxed);
                Self {
                    id: self.id,
                    clones: Arc::clone(&self.clones),
                }
            }
        }

        let clones = Arc::new(AtomicUsize::new(0));
        let mut router = WidgetRouter::new();
        router.register(
            Rect::new(0.0, 0.0, 200.0, 40.0),
            CountingAction {
                id: 1,
                clones: Arc::clone(&clones),
            },
        );

        assert!(router.on_pointer_move(Vec2::new(10.0, 10.0)));
        assert_eq!(clones.load(Ordering::Relaxed), 1);

        for i in 0..10 {
            assert!(!router.on_pointer_move(Vec2::new(15.0 + i as f32, 12.0)));
        }
        assert_eq!(clones.load(Ordering::Relaxed), 1);
    }
}
