use slotmap::Key;
use unbound_a11y::{A11yNode, Semantics};
use unbound_input::{CursorKind, HitRegion, PointerConfig, PointerEvent, Router};
use unbound_math::Vec2;
use unbound_world::{NodeId, UiWorld};

use crate::clock::{ClockAdvanceReport, TestClock};
use crate::{Frame, Harness, Report};

pub const DEFAULT_ROOT: u64 = 1;

#[derive(Clone, Debug, Default)]
pub struct ClickReport {
    pub pressed: Option<u64>,
    pub events: Vec<PointerEvent>,
}

impl ClickReport {
    #[must_use]
    pub fn clicked(&self) -> Option<u64> {
        self.events.iter().find_map(|event| match event {
            PointerEvent::Click { target, .. } => Some(*target),
            _ => None,
        })
    }

    #[must_use]
    pub fn click_count(&self) -> Option<u8> {
        self.events.iter().find_map(|event| match event {
            PointerEvent::Click { count, .. } => Some(*count),
            _ => None,
        })
    }

    #[must_use]
    pub fn is_double_click(&self) -> bool {
        self.events
            .iter()
            .any(|event| matches!(event, PointerEvent::DoubleClick { .. }))
    }
}

pub struct TestApp {
    pub world: UiWorld,
    pub router: Router,
    pub semantics: Semantics,
    pub viewport: Vec2,
    pub zoom: f32,
    pub pan: Vec2,
    focus: Option<u64>,
    pointer: Option<Vec2>,
    clock: TestClock,
    generation: u64,
}

impl TestApp {
    #[must_use]
    pub fn new(viewport: (f32, f32)) -> Self {
        Self::with_root(viewport, DEFAULT_ROOT)
    }

    #[must_use]
    pub fn with_root(viewport: (f32, f32), root: u64) -> Self {
        Self {
            world: UiWorld::new(),
            router: Router::new(PointerConfig::default()),
            semantics: Semantics::new(root),
            viewport: sanitize_viewport(viewport),
            zoom: 1.0,
            pan: Vec2::ZERO,
            focus: None,
            pointer: None,
            clock: TestClock::virtual_default(),
            generation: 0,
        }
    }

    #[must_use]
    pub const fn clock(&self) -> &TestClock {
        &self.clock
    }

    pub fn clock_mut(&mut self) -> &mut TestClock {
        &mut self.clock
    }

    pub fn advance(&mut self, seconds: f64) {
        self.clock.advance_secs(seconds);
    }

    pub fn advance_ms(&mut self, ms: u64) -> ClockAdvanceReport {
        self.clock.advance_ms(ms)
    }

    pub fn advance_ms_with<F>(&mut self, ms: u64, on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32),
    {
        self.clock.advance_ms_with(ms, on_step)
    }

    pub fn advance_ms_split<F>(&mut self, ms: u64, on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32, f32),
    {
        self.clock.advance_ms_split(ms, on_step)
    }

    pub fn advance_frames_with<F>(&mut self, count: usize, on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32),
    {
        self.clock.advance_frames_with(count, on_step)
    }

    pub fn advance_until_settled<F>(&mut self, max_frames: usize, on_step: F) -> ClockAdvanceReport
    where
        F: FnMut(f32) -> bool,
    {
        self.clock.advance_until_settled(max_frames, on_step)
    }

    pub fn advance_until_settled_split<F>(
        &mut self,
        max_frames: usize,
        on_step: F,
    ) -> ClockAdvanceReport
    where
        F: FnMut(f32, f32) -> bool,
    {
        self.clock.advance_until_settled_split(max_frames, on_step)
    }

    #[must_use]
    pub fn time(&self) -> f64 {
        self.clock.now_secs()
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[inline]
    fn effective_zoom(&self) -> f32 {
        if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom
        } else {
            1.0
        }
    }

    #[must_use]
    pub fn anchor(&self) -> Vec2 {
        let zoom = self.effective_zoom();
        self.viewport * 0.5 - self.pan / zoom
    }

    #[must_use]
    pub fn screen_to_canvas(&self, screen: Vec2) -> Vec2 {
        let zoom = self.effective_zoom();
        (screen - self.viewport * 0.5) / zoom + self.anchor()
    }

    #[must_use]
    pub fn canvas_to_screen(&self, canvas: Vec2) -> Vec2 {
        let zoom = self.effective_zoom();
        (canvas - self.anchor()) * zoom + self.viewport * 0.5
    }

    pub fn pan_by(&mut self, delta: Vec2) {
        if !is_finite_vec2(delta) {
            return;
        }
        let next_pan = self.pan + delta;
        if !is_finite_vec2(next_pan) {
            return;
        }
        self.pan = next_pan;
        self.refresh_pointer();
    }

    pub fn zoom_at(&mut self, anchor: Vec2, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 || !is_finite_vec2(anchor) {
            return;
        }
        let current_zoom = self.effective_zoom();
        let next_zoom = (current_zoom * factor).clamp(0.25, 8.0);
        if !next_zoom.is_finite() || next_zoom <= 0.0 {
            return;
        }
        let before = self.screen_to_canvas(anchor);
        let anchor_canvas = before - (anchor - self.viewport * 0.5) / next_zoom;
        let next_pan = (self.viewport * 0.5 - anchor_canvas) * next_zoom;
        if !is_finite_vec2(next_pan) {
            return;
        }
        self.zoom = next_zoom;
        self.pan = next_pan;
        self.refresh_pointer();
    }

    pub fn move_to(&mut self, screen: Vec2) -> Option<u64> {
        if !is_finite_vec2(screen) {
            return self.router.hover();
        }
        self.pointer = Some(screen);
        self.router.pointer_move(self.screen_to_canvas(screen));
        self.router.hover()
    }

    pub fn pointer_down(&mut self) -> Option<u64> {
        let position = self.screen_to_canvas(self.pointer_position());
        self.router.pointer_down(position, self.time());
        self.router.pointer().pressed()
    }

    pub fn pointer_up(&mut self) -> Vec<PointerEvent> {
        let position = self.screen_to_canvas(self.pointer_position());
        self.router.pointer_up(position, self.time())
    }

    pub fn click(&mut self, screen: Vec2) -> ClickReport {
        if !is_finite_vec2(screen) {
            return ClickReport {
                pressed: None,
                events: Vec::new(),
            };
        }
        self.move_to(screen);
        let pressed = self.pointer_down();
        let events = self.pointer_up();
        ClickReport { pressed, events }
    }

    pub fn drag(&mut self, from: Vec2, to: Vec2) -> ClickReport {
        if !is_finite_vec2(from) || !is_finite_vec2(to) {
            return ClickReport {
                pressed: None,
                events: Vec::new(),
            };
        }
        self.move_to(from);
        let pressed = self.pointer_down();
        self.move_to(to);
        let events = self.pointer_up();
        ClickReport { pressed, events }
    }

    pub fn cancel(&mut self) -> Option<PointerEvent> {
        self.router.cancel()
    }

    #[must_use]
    pub fn pick(&self, screen: Vec2) -> Option<u64> {
        if !is_finite_vec2(screen) {
            return None;
        }
        self.router
            .pick(self.screen_to_canvas(screen))
            .map(|region| region.node)
    }

    #[must_use]
    pub fn cursor(&self) -> CursorKind {
        self.router.cursor()
    }

    pub fn install(
        &mut self,
        regions: Vec<HitRegion>,
        semantics: Semantics,
    ) -> Option<PointerEvent> {
        self.router.set_regions(regions);
        let capture_lost = if self
            .router
            .pointer()
            .capture()
            .is_some_and(|node| !self.router.regions().iter().any(|r| r.node == node))
        {
            self.router.cancel()
        } else {
            None
        };
        self.semantics = semantics;
        if self
            .focus
            .is_some_and(|key| key != self.semantics.root() && self.semantics.get(key).is_none())
        {
            self.focus = None;
        }
        self.apply_focus();
        self.generation = self.generation.wrapping_add(1);
        capture_lost
    }

    pub fn set_focus(&mut self, node: Option<NodeId>) {
        self.focus = node.map(node_key);
        self.apply_focus();
    }

    pub fn set_focus_key(&mut self, key: u64) {
        self.focus = Some(key);
        self.apply_focus();
    }

    pub fn clear_focus(&mut self) {
        self.focus = None;
        self.apply_focus();
    }

    #[must_use]
    pub fn focused_key(&self) -> Option<u64> {
        self.focus
    }

    #[must_use]
    pub fn semantics_node(&self, node: NodeId) -> &A11yNode {
        let key = node_key(node);
        self.semantics
            .get(key)
            .unwrap_or_else(|| panic!("node {key} is not in the semantic tree"))
    }

    pub fn assert_label(&self, node: NodeId, expected: &str) {
        assert_eq!(
            self.semantics_node(node).label,
            expected,
            "label of {node:?}"
        );
    }

    pub fn assert_value(&self, node: NodeId, expected: &str) {
        assert_eq!(
            self.semantics_node(node).value,
            expected,
            "value of {node:?}"
        );
    }

    pub fn assert_focus(&self, expected: Option<NodeId>) {
        assert_eq!(
            self.focused_key(),
            expected.map(node_key),
            "focus must match"
        );
        assert_eq!(
            self.semantics.focus(),
            self.focused_key().unwrap_or_else(|| self.semantics.root())
        );
    }

    #[must_use]
    pub fn check(&self, frame: &Frame) -> Report {
        Harness::run(frame)
    }

    pub fn assert_clean(&self, frame: &Frame) -> Report {
        Harness::assert_clean(frame)
    }

    fn pointer_position(&self) -> Vec2 {
        self.pointer
            .expect("move the pointer before pressing or releasing")
    }

    fn refresh_pointer(&mut self) {
        if let Some(screen) = self.pointer {
            self.router.refresh_at(self.screen_to_canvas(screen));
        }
    }

    fn apply_focus(&mut self) {
        let target = self.focus.unwrap_or_else(|| self.semantics.root());
        self.semantics.set_focus(target);
    }
}

#[must_use]
pub fn node_key(node: NodeId) -> u64 {
    node.data().as_ffi()
}

#[inline]
fn is_finite_vec2(v: Vec2) -> bool {
    v.x.is_finite() && v.y.is_finite()
}

#[inline]
fn sanitize_viewport(viewport: (f32, f32)) -> Vec2 {
    let w = if viewport.0.is_finite() && viewport.0 >= 0.0 {
        viewport.0
    } else {
        0.0
    };
    let h = if viewport.1.is_finite() && viewport.1 >= 0.0 {
        viewport.1
    } else {
        0.0
    };
    Vec2::new(w, h)
}
