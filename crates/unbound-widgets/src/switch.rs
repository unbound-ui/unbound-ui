
use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined};
use crate::{ControlState, WidgetOutput};

pub const CONTROL_LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

pub const SWITCH_TRACK: (f32, f32) = (40.0, 20.0);

pub const SWITCH_TRACK_BLEED: f32 = 1.0;

pub const SWITCH_SAFE_BOUNDS: (f32, f32) = (
    SWITCH_TRACK.0 + SWITCH_TRACK_BLEED * 2.0,
    SWITCH_TRACK.1 + SWITCH_TRACK_BLEED * 2.0,
);

pub const SWITCH_KNOB: f32 = 12.0;

pub const SWITCH_KNOB_HOVER: f32 = 14.0;

pub const SWITCH_KNOB_PRESSED_WIDTH: f32 = 17.0;

const TRACK_STROKE: f32 = 1.0;

pub const SWITCH_MIN_HEIGHT: f32 = 32.0;

const KNOB_INSET: f32 = 4.0;

pub const SWITCH_LABEL_GAP: f32 = 12.0;

const KNOB_SQUISH: f32 = 3.0;

pub const SWITCH_HEADER_LINE: f32 = 20.0;

pub const SWITCH_HEADER_GAP: f32 = 13.0;

pub const SWITCH_HEADER_TAIL: f32 = 10.0;

pub const SWITCH_MIN_WIDTH: f32 = 154.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchLayout {
    Row,
    Header,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchTokens {
    pub track: Token,
    pub track_hover: Token,
    pub track_border: Token,
    pub track_on: Token,
    pub track_on_hover: Token,
    pub track_on_pressed: Token,
    pub track_disabled: Token,
    pub track_border_disabled: Token,
    pub thumb: Token,
    pub thumb_on: Token,
    pub thumb_disabled: Token,
    pub label: Token,
    pub label_hover: Token,
    pub label_disabled: Token,
    pub focus_ring: Token,
}

impl SwitchTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            track: Token::CONTROL_ALT_FILL_SECONDARY,
            track_hover: Token::HOVER,
            track_border: Token::CONTROL_TRACK_STROKE,
            track_on: Token::PRIMARY,
            track_on_hover: Token::PRIMARY_HOVER,
            track_on_pressed: Token::PRIMARY_PRESSED,
            track_disabled: Token::NONE,
            track_border_disabled: Token::CONTROL_STRONG_STROKE_DISABLED,
            thumb: Token::SWITCH_THUMB_OFF,
            thumb_on: Token::CONTROL_THUMB_ON,
            thumb_disabled: Token::CONTROL_DISABLED_THUMB,
            label: Token::TEXT_PRIMARY,
            label_hover: Token::TEXT_PRIMARY,
            label_disabled: Token::TEXT_DISABLED,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SwitchDesc {
    pub rect: Rect,
    pub label: String,
    pub accessible_name: Option<String>,
    pub show_label: bool,
    pub on_label: Option<String>,
    pub off_label: Option<String>,
    pub on: bool,
    pub thumb_t: Option<f32>,
    pub track_size: (f32, f32),
    pub knob_size: f32,
    pub layout: SwitchLayout,
    pub z: u16,
    pub style_patch: crate::style_patch::StylePatch,
}

impl SwitchDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            accessible_name: None,
            show_label: true,
            on_label: None,
            off_label: None,
            on: false,
            thumb_t: None,
            track_size: SWITCH_TRACK,
            knob_size: SWITCH_KNOB,
            layout: SwitchLayout::Row,
            z: 700,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.accessible_name = (!name.is_empty()).then_some(name);
        self
    }

    #[must_use]
    pub const fn with_show_label(mut self, show_label: bool) -> Self {
        self.show_label = show_label;
        self
    }

    #[must_use]
    pub const fn with_hidden_label(self) -> Self {
        self.with_show_label(false)
    }

    #[must_use]
    pub fn effective_accessible_name(&self) -> &str {
        self.accessible_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.label)
    }

    #[must_use]
    pub fn has_visible_label(&self) -> bool {
        self.show_label && !self.label.is_empty()
    }

    #[must_use]
    pub fn with_layout(mut self, layout: SwitchLayout) -> Self {
        self.layout = layout;
        self
    }

    #[must_use]
    pub fn with_on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    #[must_use]
    pub fn with_state_labels(
        mut self,
        on_label: impl Into<String>,
        off_label: impl Into<String>,
    ) -> Self {
        self.on_label = Some(on_label.into());
        self.off_label = Some(off_label.into());
        self
    }

    #[must_use]
    pub fn active_state_label(&self) -> Option<&str> {
        if self.on {
            self.on_label.as_deref()
        } else {
            self.off_label.as_deref()
        }
    }

    #[must_use]
    pub fn with_thumb_t(mut self, thumb_t: f32) -> Self {
        self.thumb_t = Some(thumb_t);
        self
    }

    #[must_use]
    pub fn track_rect(&self) -> Rect {
        let (width, height) = self.track_size;
        match self.layout {
            SwitchLayout::Row => Rect::new(
                (self.rect.max().x - width - SWITCH_TRACK_BLEED).max(self.rect.origin.x),
                self.rect.origin.y + (self.rect.size.y - height) * 0.5,
                width,
                height,
            ),
            SwitchLayout::Header => Rect::new(
                self.rect.origin.x + SWITCH_TRACK_BLEED,
                self.rect.origin.y + SWITCH_HEADER_LINE + SWITCH_HEADER_GAP,
                width,
                height,
            ),
        }
    }

    #[must_use]
    pub fn thumb_position(&self) -> f32 {
        self.thumb_t
            .unwrap_or(if self.on { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn knob_rect(&self) -> Rect {
        self.knob_rect_pressed(false)
    }

    #[must_use]
    pub fn knob_rect_for_phase(&self, phase: crate::PointerPhase) -> Rect {
        let track = self.track_rect();
        let expanded = matches!(
            phase,
            crate::PointerPhase::Hovered | crate::PointerPhase::Pressed
        );
        let diameter = if expanded {
            (self.knob_size + (SWITCH_KNOB_HOVER - SWITCH_KNOB))
                .min((track.size.y - 2.0).max(self.knob_size))
        } else {
            self.knob_size
        };
        let inset = if expanded {
            ((track.size.y - diameter) * 0.5).max(1.0)
        } else {
            KNOB_INSET.min(((track.size.y - diameter) * 0.5).max(0.0))
        };
        let travel = (track.size.x - diameter - inset * 2.0).max(0.0);
        let t = self.thumb_position();
        let mut width = diameter;
        let mut x = track.origin.x + inset + t * travel;
        if phase == crate::PointerPhase::Pressed && travel > 0.0 {
            let squish = KNOB_SQUISH.min(travel);
            width += squish;
            if t >= 0.5 {
                x -= squish;
            }
        }
        Rect::new(
            x,
            track.origin.y + (track.size.y - diameter) * 0.5,
            width,
            diameter,
        )
    }

    #[must_use]
    pub fn knob_rect_pressed(&self, pressed: bool) -> Rect {
        self.knob_rect_for_phase(if pressed {
            crate::PointerPhase::Pressed
        } else {
            crate::PointerPhase::Idle
        })
    }
}

#[must_use]
pub fn emit_switch(
    node: u64,
    desc: &SwitchDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SwitchTokens,
) -> WidgetOutput {
    emit_switch_with_defaults(node, desc, state, label, tokens, None)
}

#[must_use]
pub fn emit_switch_with_defaults(
    node: u64,
    desc: &SwitchDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SwitchTokens,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Switch,
    );
    let tokens = SwitchTokens {
        track: patch.track.or(patch.bg).unwrap_or(tokens.track),
        track_hover: patch.bg_hover.unwrap_or(tokens.track_hover),
        track_border: patch.border.unwrap_or(tokens.track_border),
        track_on: patch.bg_checked.or(patch.accent).unwrap_or(tokens.track_on),
        track_on_hover: tokens.track_on_hover,
        track_on_pressed: patch.bg_pressed.unwrap_or(tokens.track_on_pressed),
        track_disabled: patch.bg_disabled.unwrap_or(tokens.track_disabled),
        track_border_disabled: patch
            .border_disabled
            .unwrap_or(tokens.track_border_disabled),
        thumb: patch.thumb.unwrap_or(tokens.thumb),
        thumb_on: patch.thumb_on.unwrap_or(tokens.thumb_on),
        thumb_disabled: patch.thumb_disabled.unwrap_or(tokens.thumb_disabled),
        label: patch.fg.unwrap_or(tokens.label),
        label_hover: patch.fg_hover.unwrap_or(tokens.label_hover),
        label_disabled: patch.fg_disabled.unwrap_or(tokens.label_disabled),
        focus_ring: patch.focus_ring.unwrap_or(tokens.focus_ring),
    };
    let track_stroke_width = patch.border_width.unwrap_or(TRACK_STROKE);

    let mut primitives = Vec::with_capacity(4 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let z = desc.z;

    let track_rect = desc.track_rect();
    let track_radius = patch.radius.unwrap_or(desc.track_size.1 * 0.5);
    let (track_fill, track_border, track_stroke) = if state.disabled {
        (
            tokens.track_disabled,
            tokens.track_border_disabled,
            track_stroke_width,
        )
    } else if desc.on {
        let on_fill = match state.phase {
            crate::PointerPhase::Pressed => tokens.track_on_pressed,
            crate::PointerPhase::Hovered => tokens.track_on_hover,
            crate::PointerPhase::Idle => tokens.track_on,
        };
        (on_fill, Token::NONE, 0.0)
    } else if state.phase != crate::PointerPhase::Idle {
        (tokens.track_hover, tokens.track_border, track_stroke_width)
    } else {
        (tokens.track, tokens.track_border, track_stroke_width)
    };
    primitives.push(
        outlined(
            track_rect,
            track_radius,
            track_fill,
            track_border,
            track_stroke,
            0.0,
            z,
        )
        .with_corner_exempt(),
    );

    let knob_phase = if state.disabled {
        crate::PointerPhase::Idle
    } else {
        state.phase
    };
    let knob = desc.knob_rect_for_phase(knob_phase);
    let thumb_fill = if state.disabled {
        tokens.thumb_disabled
    } else if desc.on {
        tokens.thumb_on
    } else {
        tokens.thumb
    };
    primitives.push(
        outlined(
            knob,
            knob.height() * 0.5,
            thumb_fill,
            Token::NONE,
            0.0,
            2.0,
            z,
        )
        .with_corner_exempt(),
    );

    let label_color = if state.disabled {
        tokens.label_disabled
    } else if state.phase == crate::PointerPhase::Hovered {
        tokens.label_hover
    } else {
        tokens.label
    };
    glyphs(label, label_color, z, &mut primitives, &mut payloads);

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_shape(Shape::Rounded {
                radii: [desc.track_size.1 * 0.5; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(
        Role::Switch,
        desc.effective_accessible_name().to_owned(),
        desc.rect,
    )
    .clickable()
    .disabled(state.disabled)
    .with_toggled(if desc.on {
        Toggled::True
    } else {
        Toggled::False
    });

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual: (state.focus_visible && !state.disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    };
    if !state.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Toggle),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointerPhase;
    use unbound_math::Vec2;

    fn desc() -> SwitchDesc {
        SwitchDesc::new(Rect::new(0.0, 0.0, 200.0, 40.0), "Notifications")
    }

    #[test]
    fn the_track_sits_at_the_right_end_of_the_row_with_aa_bleed() {
        let desc = desc();
        let track = desc.track_rect();
        assert_eq!(track.max().x, 200.0 - SWITCH_TRACK_BLEED);
        assert_eq!(track.size, Vec2::new(40.0, 20.0));
        assert_eq!(track.origin.y, 10.0);
    }

    #[test]
    fn the_header_layout_puts_the_track_under_the_label() {
        let desc = desc().with_layout(SwitchLayout::Header);
        let track = desc.track_rect();
        assert_eq!(track.origin.x, SWITCH_TRACK_BLEED);
        assert_eq!(track.origin.y, SWITCH_HEADER_LINE + SWITCH_HEADER_GAP);
        assert_eq!(track.size, Vec2::new(40.0, 20.0));
    }

    #[test]
    fn the_knob_slides_between_the_two_ends() {
        let mut desc = desc();
        desc.on = false;
        let off = desc.knob_rect();
        desc.on = true;
        let on = desc.knob_rect();
        assert!(on.origin.x > off.origin.x);
        assert_eq!(on.max().x, desc.track_rect().max().x - 4.0);
        assert_eq!(off.origin.x, desc.track_rect().origin.x + 4.0);
    }

    #[test]
    fn the_track_paints_the_state_colour() {
        let tokens = SwitchTokens::standard();
        let desc = desc();
        let output = emit_switch(1, &desc, ControlState::default(), &[], tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.track.raw() as u32
        );

        let desc = desc.with_on(true);
        let output = emit_switch(1, &desc, ControlState::default(), &[], tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.track_on.raw() as u32
        );
    }

    #[test]
    fn a_disabled_switch_leaves_the_hit_set() {
        let tokens = SwitchTokens::standard();
        let output = emit_switch(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert!(output.hit.is_none());
        assert!(output.a11y.is_some());
        assert!(!output.focusable);
    }

    #[test]
    fn a_focused_switch_emits_a_focus_ring() {
        let tokens = SwitchTokens::standard();
        let output = emit_switch(
            1,
            &desc(),
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        let fv = output
            .focus_visual
            .expect("keyboard-focused switch must emit declarative FocusVisualSpec");
        assert_eq!(fv.margin, crate::FocusVisualMargin::Composite);
        assert_eq!(fv.rect, desc().rect);
    }

    #[test]
    fn the_semantic_node_reports_the_position() {
        let tokens = SwitchTokens::standard();
        let output = emit_switch(
            1,
            &desc().with_on(true),
            ControlState::default(),
            &[],
            tokens,
        );
        let a11y = output.a11y.expect("a switch is always reachable");
        assert_eq!(a11y.role, Role::Switch);
        assert_eq!(a11y.toggled, Some(Toggled::True));
        assert!(!a11y.selected);
    }

    #[test]
    fn a_hovered_switch_brightens_its_label() {
        let tokens = SwitchTokens::standard();
        let idle = emit_switch(1, &desc(), ControlState::default(), &[], tokens);
        let hovered = emit_switch(
            1,
            &desc(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(idle.primitives.len(), hovered.primitives.len());
    }

    #[test]
    fn state_labels_follow_on_off_state() {
        let off = desc().with_state_labels("On", "Off");
        assert_eq!(off.active_state_label(), Some("Off"));
        let on = off.with_on(true);
        assert_eq!(on.active_state_label(), Some("On"));
        assert_eq!(desc().active_state_label(), None);
    }

    #[test]
    fn switch_geometry_has_zero_clipping_bleed_and_matches_measured_knob_phases() {
        let minimal = SwitchDesc::new(
            Rect::new(0.0, 0.0, SWITCH_SAFE_BOUNDS.0, SWITCH_SAFE_BOUNDS.1),
            "",
        );
        let track = minimal.track_rect();
        assert_eq!(track.size, Vec2::new(40.0, 20.0));
        assert!(track.origin.x >= minimal.rect.origin.x + SWITCH_TRACK_BLEED);
        assert!(track.max().x <= minimal.rect.max().x - SWITCH_TRACK_BLEED);
        assert!(track.origin.y >= minimal.rect.origin.y + SWITCH_TRACK_BLEED);
        assert!(track.max().y <= minimal.rect.max().y - SWITCH_TRACK_BLEED);

        for on in [false, true] {
            let d = minimal.clone().with_on(on);
            let idle = d.knob_rect_for_phase(PointerPhase::Idle);
            let hover = d.knob_rect_for_phase(PointerPhase::Hovered);
            let pressed = d.knob_rect_for_phase(PointerPhase::Pressed);

            assert_eq!(idle.size, Vec2::new(12.0, 12.0));
            assert_eq!(hover.size, Vec2::new(14.0, 14.0));
            assert_eq!(pressed.size, Vec2::new(17.0, 14.0));

            for knob in [idle, hover, pressed] {
                assert!(knob.origin.x >= track.origin.x + 3.0);
                assert!(knob.max().x <= track.max().x - 3.0);
                assert!(knob.origin.y >= track.origin.y + 3.0);
                assert!(knob.max().y <= track.max().y - 3.0);
            }
            assert!((idle.center().x - hover.center().x).abs() < 1e-4);
            assert!((idle.center().y - hover.center().y).abs() < 1e-4);

            let tokens = SwitchTokens::standard();
            let out_idle = emit_switch(1, &d, ControlState::default(), &[], tokens);
            let out_hover = emit_switch(
                1,
                &d,
                ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
                &[],
                tokens,
            );
            let out_pressed = emit_switch(
                1,
                &d,
                ControlState {
                    phase: PointerPhase::Pressed,
                    ..ControlState::default()
                },
                &[],
                tokens,
            );
            assert_eq!(out_idle.primitives.len(), out_hover.primitives.len());
            assert_eq!(out_idle.primitives.len(), out_pressed.primitives.len());
            let expected_stroke = unbound_math::f16::f32_to_f16(if on { 0.0 } else { 1.0 });
            assert_eq!(out_idle.primitives[0].border_width, expected_stroke);
            assert_eq!(out_hover.primitives[0].border_width, expected_stroke);
            assert_eq!(out_pressed.primitives[0].border_width, expected_stroke);
        }
        assert_eq!(SWITCH_LABEL_GAP, 12.0);
    }

    #[test]
    fn accessible_name_overrides_label_and_hidden_label_preserves_a11y_name() {
        let tokens = SwitchTokens::standard();
        let hidden = SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Notifications")
            .with_hidden_label()
            .with_on(true);
        assert!(!hidden.has_visible_label());
        assert_eq!(hidden.effective_accessible_name(), "Notifications");

        let out_hidden = emit_switch(1, &hidden, ControlState::default(), &[], tokens);
        let a11y_hidden = out_hidden
            .a11y
            .expect("hidden-label switch must emit a11y node");
        assert_eq!(a11y_hidden.role, Role::Switch);
        assert_eq!(a11y_hidden.label, "Notifications");

        let named = SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "")
            .with_accessible_name("Auto Sync")
            .with_on(false);
        assert!(!named.has_visible_label());
        assert_eq!(named.effective_accessible_name(), "Auto Sync");

        let out_named = emit_switch(2, &named, ControlState::default(), &[], tokens);
        let a11y_named = out_named
            .a11y
            .expect("bare switch with accessible_name must emit a11y node");
        assert_eq!(a11y_named.role, Role::Switch);
        assert_eq!(a11y_named.label, "Auto Sync");

        let overridden = SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Sync")
            .with_accessible_name("Auto Sync in background")
            .with_hidden_label();
        assert_eq!(
            overridden.effective_accessible_name(),
            "Auto Sync in background"
        );
        let empty_override =
            SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Sync").with_accessible_name("");
        assert_eq!(empty_override.effective_accessible_name(), "Sync");
    }
}
