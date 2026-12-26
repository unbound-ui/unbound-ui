
use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{TextCtx, UiWidget, WidgetTickOutcome};
use crate::primitive::{arc_stroke, surface};
use crate::{ControlState, WidgetOutput};

const SPINNER_STROKE: f32 = 4.0;
const SPINNER_SWEEP: f32 = core::f32::consts::TAU * 0.30;
const AUTO_SPIN_PHASE: f32 = -1.0;
pub const SPINNER_ROTATIONS_PER_SEC: f32 = 1.0 / 1.2;
pub const SPINNER_PERIOD: f32 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct SpinnerDesc {
    pub rect: Rect,
    pub phase: f32,
    pub label: String,
    pub z: u16,
}

impl SpinnerDesc {
    #[must_use]
    pub fn new(rect: Rect, phase: f32) -> Self {
        let normalized_phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        Self {
            rect,
            phase: normalized_phase,
            label: "Loading".to_owned(),
            z: 750,
        }
    }

    #[must_use]
    pub fn spinning(rect: Rect) -> Self {
        Self {
            rect,
            phase: AUTO_SPIN_PHASE,
            label: "Loading".to_owned(),
            z: 750,
        }
    }

    #[must_use]
    pub const fn is_spinning(&self) -> bool {
        self.phase < 0.0
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn render_with_opacity(&self, state: ControlState, opacity: f32) -> WidgetOutput {
        let mut primitives = Vec::with_capacity(2);
        let mut payloads = Vec::with_capacity(2);
        let alpha = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let sz = self.rect.width().min(self.rect.height()).max(16.0);
        let cx = self.rect.origin.x + self.rect.width() * 0.5;
        let cy = self.rect.origin.y + self.rect.height() * 0.5;
        let stroke = SPINNER_STROKE.max(sz * 0.10).min(sz * 0.25);
        let radius = (sz * 0.5 - stroke * 0.5).max(2.0);

        arc_stroke(
            [cx, cy],
            radius,
            0.0,
            core::f32::consts::TAU,
            stroke,
            Token::CARD_BORDER,
            alpha,
            self.z,
            &mut primitives,
            &mut payloads,
        );

        let effective_phase = if self.phase.is_finite() && self.phase >= 0.0 {
            self.phase.rem_euclid(1.0)
        } else {
            0.0
        };
        let start_angle = effective_phase * core::f32::consts::TAU - core::f32::consts::FRAC_PI_2;
        arc_stroke(
            [cx, cy],
            radius,
            start_angle,
            SPINNER_SWEEP,
            stroke,
            if state.disabled {
                Token::DISABLED
            } else {
                Token::PRIMARY
            },
            alpha,
            self.z.saturating_add(1),
            &mut primitives,
            &mut payloads,
        );

        let a11y_label = if self.label.is_empty() {
            "Loading".to_owned()
        } else {
            self.label.clone()
        };
        let a11y = A11yNode::new(Role::ProgressIndicator, a11y_label, self.rect)
            .disabled(state.disabled)
            .with_live(Live::Polite)
            .with_value("busy")
            .with_tag("busy");

        WidgetOutput {
            primitives,
            payloads,
            hit: None,
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpinnerState {
    phase: f32,
}

impl SpinnerState {
    #[must_use]
    pub const fn new() -> Self {
        Self { phase: 0.0 }
    }

    #[must_use]
    pub const fn phase(&self) -> f32 {
        self.phase
    }

    pub fn set_phase(&mut self, phase: f32) {
        self.phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
    }

    pub fn tick(&mut self, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if policy.should_snap_for(MotionCategory::Decorative, false) {
            if self.phase.abs() > f32::EPSILON {
                self.phase = 0.0;
                return WidgetTickOutcome::repaint_once();
            }
            return WidgetTickOutcome::IDLE;
        }
        let effective_dt = policy.effective_dt_for(MotionCategory::Decorative, dt);
        let changed = if effective_dt > 0.0 {
            self.phase = (self.phase + effective_dt * SPINNER_ROTATIONS_PER_SEC).rem_euclid(1.0);
            true
        } else {
            false
        };
        WidgetTickOutcome {
            repaint: changed,
            relayout: false,
            keep_animating: true,
        }
    }

    pub fn tick_with_policy(&mut self, dt: f32, active: bool, policy: MotionPolicy) -> bool {
        if !active || policy.should_snap_for(MotionCategory::Decorative, false) {
            return false;
        }
        let scaled_dt = policy.effective_dt_for(MotionCategory::Decorative, dt);
        if scaled_dt <= 0.0 {
            return false;
        }
        self.phase = (self.phase + scaled_dt / SPINNER_PERIOD).rem_euclid(1.0);
        true
    }
}

impl UiWidget for SpinnerDesc {
    type State = SpinnerState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(24.0), self.rect.height().max(24.0))
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if self.is_spinning() {
            state.tick(dt, policy)
        } else {
            WidgetTickOutcome::IDLE
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.is_spinning()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if self.is_spinning() {
            desc.phase = state.phase();
        }
        emit_spinner(&desc, control)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadingOverlayDesc {
    pub rect: Rect,
    pub active: bool,
    pub phase: f32,
    pub label: String,
    pub z: u16,
}

impl LoadingOverlayDesc {
    #[must_use]
    pub fn new(rect: Rect, active: bool, phase: f32) -> Self {
        Self {
            rect,
            active,
            phase,
            label: "Loading".to_owned(),
            z: 900,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

#[must_use]
pub fn emit_spinner(desc: &SpinnerDesc, state: ControlState) -> WidgetOutput {
    desc.render_with_opacity(state, 1.0)
}

#[must_use]
pub fn emit_loading_overlay(desc: &LoadingOverlayDesc, state: ControlState) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3);
    let mut scrim = surface(desc.rect, 6.0, Token::SURFACE_SUNKEN, desc.z);
    scrim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        scrim.depth_u16(),
        if desc.active { 0.65 } else { 0.0 },
    );
    primitives.push(scrim);

    let spin_sz = desc.rect.width().min(desc.rect.height()).clamp(20.0, 32.0);
    let spin_rect = Rect::new(
        desc.rect.origin.x + (desc.rect.width() - spin_sz) * 0.5,
        desc.rect.origin.y + (desc.rect.height() - spin_sz) * 0.5,
        spin_sz,
        spin_sz,
    );
    let spin = emit_spinner(&SpinnerDesc::new(spin_rect, desc.phase), state);
    for mut p in spin.primitives {
        if !desc.active {
            p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), 0.0);
        }
        primitives.push(p);
    }

    let a11y_label = if desc.label.is_empty() {
        "Loading".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::ProgressIndicator, a11y_label, desc.rect)
        .disabled(state.disabled)
        .with_live(Live::Polite);
    if desc.active {
        a11y = a11y.with_value("busy").with_tag("busy");
    }

    WidgetOutput {
        primitives,
        payloads: spin.payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{Live, Role};
    use unbound_anim::MotionPolicy;
    use unbound_gpu::data::PrimType;
    use unbound_math::Rect;

    use crate::ControlState;
    use crate::ergonomics::{UiWidget, WidgetTickOutcome};
    use crate::spinner::{
        LoadingOverlayDesc, SPINNER_PERIOD, SpinnerDesc, SpinnerState, emit_loading_overlay,
        emit_spinner,
    };

    #[test]
    fn spinning_spinner_advances_phase_and_respects_reduced_motion() {
        let desc = SpinnerDesc::spinning(Rect::new(0.0, 0.0, 24.0, 24.0));
        assert!(desc.is_spinning());

        let mut state = desc.initial_state();
        assert_eq!(state.phase(), 0.0);

        let probe = desc.tick(&mut state, 0.0, MotionPolicy::normal());
        assert!(probe.keep_animating);
        assert!(!probe.repaint);

        let step = desc.tick(&mut state, 0.3, MotionPolicy::normal());
        assert!(step.repaint);
        assert!(!step.relayout);
        assert!(step.keep_animating);
        assert!(state.phase() > 0.2 && state.phase() < 0.3);

        let reduced = desc.tick(&mut state, 0.3, MotionPolicy::reduced());
        assert!(reduced.repaint);
        assert!(!reduced.keep_animating);
        assert_eq!(state.phase(), 0.0);

        let reduced_steady = desc.tick(&mut state, 0.3, MotionPolicy::reduced());
        assert_eq!(reduced_steady, WidgetTickOutcome::IDLE);
    }

    #[test]
    fn explicit_phase_spinner_stays_backward_compatible() {
        let desc = SpinnerDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0), 0.25);
        assert!(!desc.is_spinning());
        assert!((desc.phase - 0.25).abs() < 1e-6);

        let mut state = desc.initial_state();
        let outcome = desc.tick(&mut state, 0.2, MotionPolicy::normal());
        assert_eq!(outcome, WidgetTickOutcome::IDLE);
        assert_eq!(state.phase(), 0.0);
    }

    #[test]
    fn spinner_emits_constant_two_analytic_arc_primitives() {
        let desc = SpinnerDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), 0.25);
        let out = emit_spinner(&desc, ControlState::default());
        assert_eq!(out.primitives.len(), 2);
        assert_eq!(out.payloads.len(), 2);
        for prim in &out.primitives {
            assert_eq!(prim.prim_type(), PrimType::Arc);
        }
        let Some(a11y) = out.a11y else {
            panic!("spinner must emit an accessibility node");
        };
        assert_eq!(a11y.role, Role::ProgressIndicator);
        assert_eq!(a11y.live, Some(Live::Polite));
        assert_eq!(a11y.value, "busy");
        assert!(a11y.tags.iter().any(|tag| tag == "busy"));
    }

    #[test]
    fn spinner_opacity_variant_preserves_constant_primitive_count() {
        let desc = SpinnerDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), 0.5);
        let out = desc.render_with_opacity(ControlState::default(), 0.4);
        assert_eq!(out.primitives.len(), 2);
        assert_eq!(out.payloads.len(), 2);
        for prim in &out.primitives {
            assert_eq!(prim.prim_type(), PrimType::Arc);
            assert!((prim.opacity() - 0.4).abs() < 0.02);
        }
    }

    #[test]
    fn loading_overlay_keeps_constant_three_primitives_and_toggles_busy_semantics() {
        let active_out = emit_loading_overlay(
            &LoadingOverlayDesc::new(Rect::new(0.0, 0.0, 200.0, 120.0), true, 0.1),
            ControlState::default(),
        );
        let inactive_out = emit_loading_overlay(
            &LoadingOverlayDesc::new(Rect::new(0.0, 0.0, 200.0, 120.0), false, 0.1),
            ControlState::default(),
        );
        assert_eq!(active_out.primitives.len(), 3);
        assert_eq!(inactive_out.primitives.len(), 3);

        let Some(active_a11y) = active_out.a11y else {
            panic!("active loading overlay must emit an accessibility node");
        };
        assert_eq!(active_a11y.live, Some(Live::Polite));
        assert_eq!(active_a11y.value, "busy");
        assert!(active_a11y.tags.iter().any(|tag| tag == "busy"));

        let Some(inactive_a11y) = inactive_out.a11y else {
            panic!("inactive loading overlay must emit an accessibility node");
        };
        assert_eq!(inactive_a11y.live, Some(Live::Polite));
        assert!(inactive_a11y.value.is_empty());
        assert!(!inactive_a11y.tags.iter().any(|tag| tag == "busy"));
    }

    #[test]
    fn spinner_state_honors_motion_policy_and_stops_when_inactive_or_reduced() {
        let mut state = SpinnerState::new();
        assert!(!state.tick_with_policy(0.25, false, MotionPolicy::normal()));
        assert_eq!(state.phase(), 0.0);

        assert!(state.tick_with_policy(SPINNER_PERIOD * 0.25, true, MotionPolicy::normal()));
        assert!((state.phase() - 0.25).abs() < 1e-4);

        assert!(state.tick_with_policy(
            SPINNER_PERIOD * 0.25,
            true,
            MotionPolicy::new(false, 2.0)
        ));
        assert!((state.phase() - 0.75).abs() < 1e-4);

        assert!(!state.tick_with_policy(0.5, true, MotionPolicy::reduced()));
        assert!((state.phase() - 0.75).abs() < 1e-4);
    }
}
