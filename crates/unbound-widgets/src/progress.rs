
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive::{arc_stroke, surface};

pub const RING_SEGMENTS: usize = 48;
pub const PROGRESS_RATE: f32 = 12.0;
pub const PROGRESS_BAR_HEIGHT: f32 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProgressKind {
    #[default]
    Linear,
    Circular,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProgressDesc {
    pub rect: Rect,
    pub kind: ProgressKind,
    pub thickness: f32,
    pub value: Option<f32>,
    pub label: String,
    pub z: u16,
    pub style_patch: crate::style_patch::StylePatch,
}

impl ProgressDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            kind: ProgressKind::Linear,
            thickness: PROGRESS_BAR_HEIGHT,
            value: Some(0.0),
            label: String::new(),
            z: 500,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn circular(rect: Rect) -> Self {
        Self {
            kind: ProgressKind::Circular,
            thickness: 4.0,
            ..Self::new(rect)
        }
    }

    #[must_use]
    pub fn value(mut self, value: f32) -> Self {
        self.value = Some(value.clamp(0.0, 1.0));
        self
    }

    #[must_use]
    pub fn indeterminate(mut self) -> Self {
        self.value = None;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn centre(&self) -> Vec2 {
        self.rect.center()
    }

    #[must_use]
    pub fn radius(&self) -> f32 {
        (self.rect.size.x.min(self.rect.size.y) - self.thickness).max(0.0) * 0.5
    }

    #[must_use]
    pub fn fill_rect(&self, fraction: f32) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.size.x * fraction.clamp(0.0, 1.0),
            self.rect.size.y,
        )
    }

    #[allow(dead_code)]
    fn bar_rect(&self) -> Rect {
        let height = self.thickness.max(1.0);
        Rect::new(
            self.rect.origin.x,
            self.rect.center().y - height * 0.5,
            self.rect.size.x,
            height,
        )
    }

    #[must_use]
    pub fn segment_rect(&self, start: f32, sweep: f32, segment: usize) -> Rect {
        let centre = self.centre();
        let step = sweep / RING_SEGMENTS.max(1) as f32;
        let fraction = start + step * (segment as f32 + 0.5);
        let angle = fraction * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let radius = self.radius();
        let x = centre.x + angle.cos() * radius;
        let y = centre.y + angle.sin() * radius;
        let thickness = self.thickness.max(1.0);
        Rect::new(
            x - thickness * 0.5,
            y - thickness * 0.5,
            thickness,
            thickness,
        )
    }

    #[must_use]
    pub fn slider_rect(&self, phase: f32) -> Rect {
        let width = (self.rect.size.x * 0.32).max(12.0);
        let travel = (self.rect.size.x - width).max(0.0);
        let t = phase.rem_euclid(1.0);
        Rect::new(
            self.rect.origin.x + travel * t,
            self.rect.origin.y,
            width,
            self.rect.size.y,
        )
    }
}

#[derive(Clone, Debug)]
pub struct ProgressState {
    shown: f32,
    phase: f32,
}

impl Default for ProgressState {
    fn default() -> Self {
        Self {
            shown: 0.0,
            phase: 0.0,
        }
    }
}

impl ProgressState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn shown(&self) -> f32 {
        self.shown
    }

    #[must_use]
    pub fn phase(&self) -> f32 {
        self.phase
    }

    pub fn jump_to(&mut self, value: f32) {
        self.shown = value.clamp(0.0, 1.0);
    }

    pub fn reset_phase(&mut self) {
        self.phase = 0.0;
    }

    pub fn tick_with_policy(
        &mut self,
        dt: f32,
        target: Option<f32>,
        animated: bool,
        policy: MotionPolicy,
    ) -> bool {
        let mut changed = false;
        if animated {
            if policy.should_snap_for(MotionCategory::Decorative, false) {
                if self.phase.abs() > f32::EPSILON {
                    self.phase = 0.0;
                    changed = true;
                }
            } else {
                let dec_dt = policy.effective_dt_for(MotionCategory::Decorative, dt);
                if dec_dt > 0.0 {
                    self.phase = (self.phase + dec_dt * 0.6).rem_euclid(1.0);
                    changed = true;
                }
            }
        }
        if let Some(target) = target {
            let target = target.clamp(0.0, 1.0);
            if policy.should_snap_for(MotionCategory::Movement, false) {
                if (self.shown - target).abs() > f32::EPSILON {
                    self.shown = target;
                    changed = true;
                }
            } else {
                let move_dt = policy.effective_dt_for(MotionCategory::Movement, dt);
                let blend = (move_dt * PROGRESS_RATE).clamp(0.0, 1.0);
                let next = self.shown + (target - self.shown) * blend;
                let next = if (target - next).abs() < 0.001 {
                    target
                } else {
                    next
                };
                if (next - self.shown).abs() > f32::EPSILON {
                    self.shown = next;
                    changed = true;
                }
            }
        }
        changed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressTokens {
    pub track: Token,
    pub fill: Token,
    pub sweep: Token,
}

impl ProgressTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            track: Token::CONTROL_TRACK_STROKE,
            fill: Token::PRIMARY,
            sweep: Token::PRIMARY_SOFT,
        }
    }
}

#[must_use]
pub fn emit_progress(desc: &ProgressDesc, state: &ProgressState) -> WidgetOutput {
    emit_progress_with_defaults(desc, state, None)
}

#[must_use]
pub fn emit_progress_with_defaults(
    desc: &ProgressDesc,
    state: &ProgressState,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Progress,
    );
    let base_tokens = ProgressTokens::standard();
    let tokens = ProgressTokens {
        track: patch.track.or(patch.bg).unwrap_or(base_tokens.track),
        fill: patch
            .accent
            .or(patch.bg_checked)
            .unwrap_or(base_tokens.fill),
        sweep: patch.accent.unwrap_or(base_tokens.sweep),
    };
    let effective_thickness = patch.size.or(patch.height).unwrap_or(desc.thickness);
    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::with_capacity(2);
    match desc.kind {
        ProgressKind::Linear => {
            let height = effective_thickness.max(1.0);
            let bar = Rect::new(
                desc.rect.origin.x,
                desc.rect.center().y - height * 0.5,
                desc.rect.size.x,
                height,
            );
            let radius = patch.radius.unwrap_or(bar.size.y * 0.5);
            primitives.push(surface(bar, radius, tokens.track, desc.z));
            match desc.value {
                Some(_) => {
                    let fill = desc.fill_rect(state.shown);
                    primitives.push(surface(
                        Rect::new(fill.origin.x, bar.origin.y, fill.size.x, bar.size.y),
                        radius,
                        tokens.fill,
                        desc.z + 1,
                    ));
                }
                None => {
                    let sweep = desc.slider_rect(state.phase);
                    primitives.push(surface(
                        Rect::new(sweep.origin.x, bar.origin.y, sweep.size.x, bar.size.y),
                        radius,
                        tokens.fill,
                        desc.z + 1,
                    ));
                }
            }
        }
        ProgressKind::Circular => {
            let centre = desc.centre();
            let radius =
                (desc.rect.size.x.min(desc.rect.size.y) - effective_thickness).max(0.0) * 0.5;
            let thickness = effective_thickness.max(1.0);
            arc_stroke(
                [centre.x, centre.y],
                radius,
                0.0,
                std::f32::consts::TAU,
                thickness,
                tokens.track,
                1.0,
                desc.z,
                &mut primitives,
                &mut payloads,
            );
            let (start_frac, sweep_frac) = match desc.value {
                Some(_) => (0.0, state.shown.clamp(0.0, 1.0)),
                None => (state.phase, 0.28),
            };
            let start_angle = start_frac * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let sweep_angle = sweep_frac * std::f32::consts::TAU;
            let sweep_opacity = if sweep_angle > 1e-4 { 1.0 } else { 0.0 };
            arc_stroke(
                [centre.x, centre.y],
                radius,
                start_angle,
                sweep_angle.max(1e-4),
                thickness,
                tokens.fill,
                sweep_opacity,
                desc.z + 1,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let value = desc.value.map_or_else(
        || "In progress".to_owned(),
        |value| format!("{:.0}%", value.clamp(0.0, 1.0) * 100.0),
    );
    let a11y_label = if desc.label.is_empty() {
        "Progress".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::ProgressIndicator, a11y_label, desc.rect)
        .with_value(value)
        .with_description("Progress");
    if let Some(progress) = desc.value {
        a11y = a11y
            .with_numeric_value(f64::from(progress.clamp(0.0, 1.0) * 100.0))
            .with_numeric_range(0.0, 100.0, None);
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_eases_toward_the_target() {
        let mut state = ProgressState::new();
        assert!(state.tick_with_policy(1.0 / 60.0, Some(0.5), false, MotionPolicy::normal()));
        assert!(state.shown() > 0.0);
        assert!(state.shown() < 0.5);
        state.tick_with_policy(1.0, Some(0.5), false, MotionPolicy::normal());
        assert_eq!(state.shown(), 0.5);
    }

    #[test]
    fn the_display_clamps_to_the_unit_interval() {
        let mut state = ProgressState::new();
        state.jump_to(2.0);
        assert_eq!(state.shown(), 1.0);
        state.jump_to(-1.0);
        assert_eq!(state.shown(), 0.0);
    }

    #[test]
    fn the_indeterminate_phase_advances_only_when_animated() {
        let mut state = ProgressState::new();
        assert!(!state.tick_with_policy(0.5, None, false, MotionPolicy::normal()));
        assert_eq!(state.phase(), 0.0);
        assert!(state.tick_with_policy(0.5, None, true, MotionPolicy::normal()));
        assert!(state.phase() > 0.0);
    }

    #[test]
    fn the_linear_fill_is_proportional() {
        let desc = ProgressDesc::new(Rect::new(0.0, 0.0, 200.0, 8.0)).value(0.25);
        assert_eq!(desc.fill_rect(0.25).size.x, 50.0);
        assert_eq!(desc.fill_rect(2.0).size.x, 200.0);
    }

    #[test]
    fn the_sweep_stays_inside_the_bar() {
        let desc = ProgressDesc::new(Rect::new(0.0, 0.0, 200.0, 8.0)).indeterminate();
        for phase in [0.0, 0.5, 0.99, 1.0, 7.25] {
            let band = desc.slider_rect(phase);
            assert!(band.origin.x >= 0.0);
            assert!(band.max().x <= 200.0 + 0.01);
        }
    }

    #[test]
    fn ring_segments_sit_on_the_radius() {
        let desc = ProgressDesc::circular(Rect::new(0.0, 0.0, 40.0, 40.0));
        let centre = desc.centre();
        let segment = desc.segment_rect(0.0, 1.0, 0);
        let dx = segment.center().x - centre.x;
        let dy = segment.center().y - centre.y;
        let distance = dx.hypot(dy);
        assert!(
            (distance - desc.radius()).abs() < 0.75,
            "distance = {distance}"
        );
    }

    #[test]
    fn the_emitter_reports_progress_and_a_percentage() {
        let desc = ProgressDesc::new(Rect::new(0.0, 0.0, 200.0, 8.0))
            .value(0.4)
            .with_label("Upload");
        let output = emit_progress(&desc, &ProgressState::new());
        let a11y = output.a11y.expect("progress");
        assert_eq!(a11y.role, Role::ProgressIndicator);
        assert_eq!(a11y.value, "40%");
        assert_eq!(a11y.label, "Upload");
        assert_eq!(output.primitives.len(), 2);
    }

    #[test]
    fn an_indeterminate_ring_emits_analytic_track_and_sweep_arcs() {
        let desc = ProgressDesc::circular(Rect::new(0.0, 0.0, 40.0, 40.0)).indeterminate();
        let output = emit_progress(&desc, &ProgressState::new());
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(output.payloads.len(), 2);
        assert!(
            output
                .primitives
                .iter()
                .all(|p| p.prim_type() == unbound_gpu::data::PrimType::Arc)
        );
        assert_eq!(output.a11y.expect("progress").value, "In progress");
    }
}

#[cfg(test)]
mod tick_protocol_tests {
    use unbound_anim::MotionPolicy;

    use crate::ergonomics::{UiWidget, WidgetTickOutcome};
    use crate::progress::ProgressDesc;
    use unbound_math::Rect;

    #[test]
    fn indeterminate_progress_ticks_via_ui_widget_and_stops_on_reduced_motion() {
        let desc = ProgressDesc::new(Rect::new(0.0, 0.0, 200.0, 8.0)).indeterminate();
        let mut state = desc.initial_state();
        assert_eq!(state.phase(), 0.0);

        let probe = desc.tick(&mut state, 0.0, MotionPolicy::normal());
        assert!(probe.keep_animating);
        assert!(!probe.repaint);

        let outcome = desc.tick(&mut state, 0.25, MotionPolicy::normal());
        assert!(outcome.repaint);
        assert!(!outcome.relayout);
        assert!(outcome.keep_animating);
        assert!(state.phase() > 0.1);

        let reduced = desc.tick(&mut state, 0.25, MotionPolicy::reduced());
        assert!(reduced.repaint);
        assert!(!reduced.keep_animating);
        assert_eq!(state.phase(), 0.0);

        let settled = desc.tick(&mut state, 0.25, MotionPolicy::reduced());
        assert_eq!(settled, WidgetTickOutcome::IDLE);
    }
}
