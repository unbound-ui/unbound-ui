mod keyboard_a11y;
mod layout_invariants;
#[cfg(feature = "offscreen")]
mod offscreen;
mod overlay_stack_audit;
mod scroll_geometry;
mod surface_overlap;
mod virtual_desktop;

pub use keyboard_a11y::{DevToolsHarnessMode, KeyboardA11yHarness};
pub use layout_invariants::{
    LayoutInvariantConfig, LayoutInvariantReport, LayoutViolation,
    assert_headless_layout_invariants, assert_headless_layout_invariants_with_config,
    check_headless_layout_invariants, check_headless_layout_invariants_with_config,
    check_text_input_glyph_clips,
};
#[cfg(feature = "offscreen")]
pub use offscreen::{OffscreenInitError, OffscreenTestHarness, RgbaImage, shared_offscreen_gpu};
pub use overlay_stack_audit::{
    OverlayAuditKind, OverlayAuditViolation, OverlayStackAudit, audit_overlay_stack,
};
pub use scroll_geometry::{
    ScrollShiftVerification, assert_scroll_shifts_nodes_visually, drive_wheel_scroll,
    is_descendant_of, node_screen_rect,
};
pub use surface_overlap::{
    SameColorSurfaceOverlap, SurfaceOverlapConfig, SurfaceOverlapReport,
    assert_frame_no_same_color_surface_overlap,
    assert_frame_no_same_color_surface_overlap_with_config,
    assert_primitives_no_same_color_surface_overlap, check_frame_surface_overlaps,
    check_frame_surface_overlaps_with_config, check_primitives_surface_overlaps,
};
pub use virtual_desktop::{
    DesktopCompositeMetadata, DesktopWindowCompositeEntry, GestureEvidenceBundle,
    GestureEvidenceStage, GestureEvidenceStageMetadata, VirtualDesktopHarness, VirtualMonitor,
};
#[cfg(feature = "offscreen")]
pub use virtual_desktop::{VirtualDesktopComposite, composite_rgba_layers};

use unbound_input::PointerButton;
use unbound_math::Vec2;

use crate::clock::{ClockAdvanceReport, TestClock};
use crate::gesture::{
    DragDiagnosticsSnapshot, GesturePointerButton, SemanticAnchorTarget, StagedGestureAction,
};
use crate::gesture_session::{
    GestureSessionError, GestureSessionManager, GestureStepOutcome, GestureTermination,
};
use crate::{AppKey, AppRuntime, Application, DirtyFlags, FrameReport, Modifiers};

const DRAG_STEP_DT_SECS: f32 = 1.0 / 60.0;

pub trait InteractionDriver {
    fn click(&mut self, pos: Vec2) -> DirtyFlags {
        self.click_button(pos, PointerButton::Left)
    }

    fn click_button(&mut self, pos: Vec2, button: PointerButton) -> DirtyFlags;

    fn drag(&mut self, from: Vec2, to: Vec2, steps: usize) -> DirtyFlags {
        self.drag_button(from, to, PointerButton::Left, steps)
    }

    fn drag_button(
        &mut self,
        from: Vec2,
        to: Vec2,
        button: PointerButton,
        steps: usize,
    ) -> DirtyFlags;

    fn wheel(&mut self, pos: Vec2, delta: Vec2) -> DirtyFlags;

    fn key_tap(&mut self, key: AppKey, modifiers: Modifiers) -> DirtyFlags;

    fn text_input(&mut self, text: impl Into<String>) -> DirtyFlags;

    fn resize(&mut self, size: Vec2) -> DirtyFlags;

    fn file_hover_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags;

    fn file_drop_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags;

    fn step_frames(&mut self, count: usize, dt: f32);
}

impl<A: Application> InteractionDriver for AppRuntime<A> {
    fn click_button(&mut self, pos: Vec2, button: PointerButton) -> DirtyFlags {
        let mut dirty = self.pointer_move(pos);
        dirty = dirty.merge(self.pointer_down(pos, button));
        dirty = dirty.merge(self.pointer_up(pos, button));
        dirty
    }

    fn drag_button(
        &mut self,
        from: Vec2,
        to: Vec2,
        button: PointerButton,
        steps: usize,
    ) -> DirtyFlags {
        let steps = steps.max(2);
        let mut dirty = self.pointer_move(from);
        dirty = dirty.merge(self.pointer_down(from, button));
        self.advance(DRAG_STEP_DT_SECS);
        for i in 1..=steps {
            let t = (i as f32) / (steps as f32);
            let pos = Vec2::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            dirty = dirty.merge(self.pointer_move(pos));
            self.advance(DRAG_STEP_DT_SECS);
        }
        dirty = dirty.merge(self.pointer_up(to, button));
        dirty
    }

    fn wheel(&mut self, pos: Vec2, delta: Vec2) -> DirtyFlags {
        AppRuntime::wheel(self, pos, delta)
    }

    fn key_tap(&mut self, key: AppKey, modifiers: Modifiers) -> DirtyFlags {
        let down = self.key(key, true, modifiers);
        let up = self.key(key, false, modifiers);
        down.merge(up)
    }

    fn text_input(&mut self, text: impl Into<String>) -> DirtyFlags {
        self.text(text)
    }

    fn resize(&mut self, size: Vec2) -> DirtyFlags {
        AppRuntime::resize(self, size)
    }

    fn file_hover_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        AppRuntime::file_hover_at(self, paths, pos, modifiers)
    }

    fn file_drop_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        AppRuntime::file_drop_at(self, paths, pos, modifiers)
    }

    fn step_frames(&mut self, count: usize, dt: f32) {
        for _ in 0..count {
            let _ = self.tick(dt);
            let _ = self.frame(0.0);
        }
    }
}

type BeforeRenderHookFn<A> = Box<dyn FnMut(&mut AppRuntime<A>) + Send>;

pub struct HeadlessTestHarness<A: Application> {
    runtime: AppRuntime<A>,
    on_before_render: Option<BeforeRenderHookFn<A>>,
    last_report: Option<FrameReport>,
    clock: TestClock,
    gestures: GestureSessionManager,
    enforce_overlay_stack_audit: bool,
}

impl<A: Application> HeadlessTestHarness<A> {
    #[must_use]
    pub fn new(app: A, width: u32, height: u32) -> Self {
        let viewport = Vec2::new(width.max(1) as f32, height.max(1) as f32);
        Self {
            runtime: AppRuntime::new(app, viewport),
            on_before_render: None,
            last_report: None,
            clock: TestClock::virtual_default(),
            gestures: GestureSessionManager::new(),
            enforce_overlay_stack_audit: true,
        }
    }

    #[must_use]
    pub fn with_gesture_lease_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.gestures.set_lease_timeout_ms(timeout_ms);
        self
    }

    #[must_use]
    pub const fn with_overlay_stack_audit(mut self, enabled: bool) -> Self {
        self.enforce_overlay_stack_audit = enabled;
        self
    }

    pub const fn set_overlay_stack_audit(&mut self, enabled: bool) {
        self.enforce_overlay_stack_audit = enabled;
    }

    #[must_use]
    pub fn with_on_before_render(
        mut self,
        hook: impl FnMut(&mut AppRuntime<A>) + Send + 'static,
    ) -> Self {
        self.on_before_render = Some(Box::new(hook));
        self
    }

    pub fn set_on_before_render(&mut self, hook: impl FnMut(&mut AppRuntime<A>) + Send + 'static) {
        self.on_before_render = Some(Box::new(hook));
        self.runtime.invalidate();
    }

    #[must_use]
    pub const fn runtime(&self) -> &AppRuntime<A> {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut AppRuntime<A> {
        &mut self.runtime
    }

    #[must_use]
    pub const fn clock(&self) -> &TestClock {
        &self.clock
    }

    pub fn clock_mut(&mut self) -> &mut TestClock {
        &mut self.clock
    }

    #[must_use]
    pub const fn gesture_manager(&self) -> &GestureSessionManager {
        &self.gestures
    }

    pub fn gesture_manager_mut(&mut self) -> &mut GestureSessionManager {
        &mut self.gestures
    }

    #[must_use]
    pub const fn last_report(&self) -> Option<&FrameReport> {
        self.last_report.as_ref()
    }

    pub fn step_frame(&mut self, dt: f32) -> &FrameReport {
        if let Some(hook) = self.on_before_render.as_mut() {
            hook(&mut self.runtime);
        }
        let _ = self.runtime.tick(dt);
        let report = self.runtime.frame(0.0);
        if self.enforce_overlay_stack_audit {
            self.runtime.last_frame_overlay_audit().assert_clean();
        }
        self.last_report = Some(report);
        self.last_report.as_ref().expect("last_report just set")
    }

    pub fn advance_ms(&mut self, ms: u64) -> ClockAdvanceReport {
        let runtime = &mut self.runtime;
        let on_before_render = &mut self.on_before_render;
        let last_report = &mut self.last_report;
        let enforce_overlay_stack_audit = self.enforce_overlay_stack_audit;
        self.clock.advance_ms_with(ms, |dt| {
            if let Some(hook) = on_before_render.as_mut() {
                hook(runtime);
            }
            let _ = runtime.tick(dt);
            *last_report = Some(runtime.frame(0.0));
            if enforce_overlay_stack_audit {
                runtime.last_frame_overlay_audit().assert_clean();
            }
        })
    }

    pub fn gesture(
        &mut self,
        action: StagedGestureAction,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures
            .execute(action, &mut self.runtime, &mut self.clock)
    }

    pub fn gesture_begin(
        &mut self,
        target: SemanticAnchorTarget,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures.begin(
            &target,
            GesturePointerButton::Left,
            &mut self.runtime,
            &mut self.clock,
        )
    }

    pub fn gesture_move(
        &mut self,
        target: SemanticAnchorTarget,
        steps: usize,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures
            .move_to(&target, steps, &mut self.runtime, &mut self.clock)
    }

    pub fn gesture_hover(&mut self, ms: u64) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures.hover(ms, &mut self.runtime, &mut self.clock)
    }

    pub fn gesture_modifier(
        &mut self,
        modifiers: Modifiers,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures
            .set_modifiers(modifiers, &mut self.runtime, &mut self.clock)
    }

    pub fn gesture_key(
        &mut self,
        key: &str,
        pressed: bool,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures
            .key(key, pressed, &mut self.runtime, &mut self.clock)
    }

    pub fn gesture_wheel(
        &mut self,
        dx: f32,
        dy: f32,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures
            .wheel(dx, dy, &mut self.runtime, &mut self.clock)
    }

    #[must_use]
    pub fn gesture_status(&self) -> GestureStepOutcome {
        self.gestures.status(&self.runtime)
    }

    pub fn gesture_commit(&mut self) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures.commit(&mut self.runtime, &mut self.clock)
    }

    pub fn gesture_cancel(&mut self) -> Result<GestureStepOutcome, GestureSessionError> {
        self.gestures.cancel(&mut self.runtime, &mut self.clock)
    }

    pub fn poll_gesture_lease(&mut self) -> Option<GestureTermination> {
        self.gestures.poll_lease(&mut self.runtime, &mut self.clock)
    }

    pub fn preempt_gesture_by_physical_pointer_down(&mut self) -> Option<GestureTermination> {
        self.gestures
            .on_physical_pointer_down(&mut self.runtime, &mut self.clock)
    }

    pub fn preempt_gesture_by_physical_key_down(
        &mut self,
        key: AppKey,
    ) -> Option<GestureTermination> {
        self.gestures
            .on_physical_key_down(key, &mut self.runtime, &mut self.clock)
    }

    #[must_use]
    pub fn drag_snapshot(&self) -> DragDiagnosticsSnapshot {
        self.gestures.drag_snapshot(&self.runtime)
    }

    #[must_use]
    pub fn check_layout_invariants(&self) -> LayoutInvariantReport {
        check_headless_layout_invariants(&self.runtime)
    }

    pub fn assert_layout_invariants(&self) {
        assert_headless_layout_invariants(&self.runtime);
    }

    #[must_use]
    pub fn overlay_stack_audit(&self) -> &OverlayStackAudit {
        self.runtime.last_frame_overlay_audit()
    }

    pub fn assert_overlay_stack_invariants(&self) {
        self.runtime.last_frame_overlay_audit().assert_clean();
    }
}

impl<A: Application> InteractionDriver for HeadlessTestHarness<A> {
    fn click_button(&mut self, pos: Vec2, button: PointerButton) -> DirtyFlags {
        self.runtime.click_button(pos, button)
    }

    fn drag_button(
        &mut self,
        from: Vec2,
        to: Vec2,
        button: PointerButton,
        steps: usize,
    ) -> DirtyFlags {
        self.runtime.drag_button(from, to, button, steps)
    }

    fn wheel(&mut self, pos: Vec2, delta: Vec2) -> DirtyFlags {
        self.runtime.wheel(pos, delta)
    }

    fn key_tap(&mut self, key: AppKey, modifiers: Modifiers) -> DirtyFlags {
        self.runtime.key_tap(key, modifiers)
    }

    fn text_input(&mut self, text: impl Into<String>) -> DirtyFlags {
        self.runtime.text_input(text)
    }

    fn resize(&mut self, size: Vec2) -> DirtyFlags {
        self.runtime.resize(size)
    }

    fn file_hover_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.runtime.file_hover_at(paths, pos, modifiers)
    }

    fn file_drop_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.runtime.file_drop_at(paths, pos, modifiers)
    }

    fn step_frames(&mut self, count: usize, dt: f32) {
        for _ in 0..count {
            let _ = self.step_frame(dt);
        }
    }
}
