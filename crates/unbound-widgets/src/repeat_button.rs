
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const DEFAULT_REPEAT_DELAY_MS: u32 = 500;
pub const DEFAULT_REPEAT_INTERVAL_MS: u32 = 100;
pub const REPEAT_BUTTON_RADIUS: f32 = 4.0;
pub const REPEAT_BUTTON_HEIGHT: f32 = 32.0;

#[derive(Clone, Debug, PartialEq)]
pub struct RepeatButtonDesc {
    pub rect: Rect,
    pub label: String,
    pub repeat_delay_ms: u32,
    pub repeat_interval_ms: u32,
    pub radius: f32,
    pub disabled: bool,
    pub z: u16,
}

impl RepeatButtonDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            repeat_delay_ms: DEFAULT_REPEAT_DELAY_MS,
            repeat_interval_ms: DEFAULT_REPEAT_INTERVAL_MS,
            radius: REPEAT_BUTTON_RADIUS,
            disabled: false,
            z: 706,
        }
    }

    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::new(Rect::new(0.0, 0.0, 120.0, REPEAT_BUTTON_HEIGHT), label)
    }

    #[must_use]
    pub fn with_timing(mut self, delay_ms: u32, interval_ms: u32) -> Self {
        self.repeat_delay_ms = delay_ms;
        self.repeat_interval_ms = interval_ms.max(1);
        self
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn interval_ms(&self) -> u32 {
        if self.repeat_interval_ms == 0 {
            1
        } else {
            self.repeat_interval_ms
        }
    }

    #[must_use]
    pub const fn should_repeat(&self, elapsed_ms: u32) -> bool {
        elapsed_ms >= self.repeat_delay_ms
    }

    #[must_use]
    pub fn next_repeat_due(&self, elapsed_ms: u32) -> u32 {
        if elapsed_ms < self.repeat_delay_ms {
            return self.repeat_delay_ms;
        }
        let interval = self.interval_ms();
        let completed = (elapsed_ms - self.repeat_delay_ms) / interval;
        self.repeat_delay_ms
            .saturating_add(completed.saturating_add(1).saturating_mul(interval))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepeatButtonState {
    pub held: bool,
    pub elapsed_ms: u32,
}

impl RepeatButtonState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self) {
        self.held = true;
        self.elapsed_ms = 0;
    }

    pub fn end(&mut self) {
        self.held = false;
        self.elapsed_ms = 0;
    }

    pub fn handle_key_down(&mut self, is_space_or_enter: bool) -> bool {
        if is_space_or_enter && !self.held {
            self.begin();
            true
        } else {
            false
        }
    }

    pub fn handle_key_up(&mut self, is_space_or_enter: bool) -> bool {
        if is_space_or_enter && self.held {
            self.end();
            true
        } else {
            false
        }
    }

    pub fn advance(&mut self, desc: &RepeatButtonDesc, dt_ms: u32) -> bool {
        if !self.held {
            return false;
        }
        let before = self.elapsed_ms;
        self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms);
        let interval = desc.interval_ms();
        if self.elapsed_ms < desc.repeat_delay_ms {
            return false;
        }
        let last = (self.elapsed_ms - desc.repeat_delay_ms) / interval;
        let first = if before < desc.repeat_delay_ms {
            0
        } else {
            (before - desc.repeat_delay_ms) / interval + 1
        };
        last >= first
    }
}

#[must_use]
pub fn keyboard_activation(state: ControlState, space_or_enter_down: bool) -> ControlState {
    if space_or_enter_down && state.focused && !state.disabled {
        ControlState {
            phase: PointerPhase::Pressed,
            ..state
        }
    } else {
        state
    }
}

#[must_use]
pub fn emit_repeat_button(
    node: u64,
    desc: &RepeatButtonDesc,
    state: &RepeatButtonState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let radii = [desc.radius; 4];
    let disabled = control.disabled || desc.disabled;
    let held = state.held && !disabled;

    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if control.phase == PointerPhase::Pressed || held {
        Token::CONTROL_PRESSED
    } else if control.phase == PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(4 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    primitives.push(outlined(rect, desc.radius, fill, border, 1.0, 0.0, z));
    if !disabled {
        let inset = desc.radius.min(rect.size.x * 0.5);
        primitives.push(surface(
            Rect::new(
                rect.origin.x + inset,
                rect.max().y - 1.0,
                (rect.size.x - inset * 2.0).max(0.0),
                1.0,
            ),
            0.0,
            Token::CONTROL_STROKE_SECONDARY,
            z + 1,
        ));
    } else {
        primitives.push(surface(Rect::ZERO, 0.0, Token::NONE, z + 1));
    }
    emit_glyphs(glyphs, ink, z + 1, &mut primitives, &mut payloads);
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded { radii, corner_n: 2.0 })
            .with_cursor(CursorKind::Pointer)
    });

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(
            A11yNode::new(Role::Button, desc.label.clone(), rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

impl UiWidget for RepeatButtonDesc {
    type State = RepeatButtonState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.label, 14.0, 400);
        let w = (measured.x + 22.0).max(self.rect.width()).max(64.0);
        let h = REPEAT_BUTTON_HEIGHT.max(self.rect.height());
        Vec2::new(w, h)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            match event {
                WidgetInputEvent::PointerDown { .. } => {
                    state.begin();
                    true
                }
                WidgetInputEvent::PointerUp { .. } => {
                    state.end();
                    true
                }
                WidgetInputEvent::Command { id, .. }
                    if id.as_str() == unbound_input::commands::builtin_commands::NAV_CONFIRM =>
                {
                    state.handle_key_down(true)
                }
                WidgetInputEvent::KeyDown(chord) => {
                    let is_space = matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' '));
                    state.handle_key_down(is_space)
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut glyphs =
            text_ctx.shape_line(&desc.label, rect, 14.0, 400, AlignX::Center, AlignY::Middle);
        emit_repeat_button(node, &desc, state, control, &mut glyphs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> RepeatButtonDesc {
        RepeatButtonDesc::new(Rect::new(0.0, 0.0, 120.0, REPEAT_BUTTON_HEIGHT), "Repeat")
    }

    #[test]
    fn the_first_repeat_waits_for_the_delay() {
        let d = desc();
        assert!(!d.should_repeat(499));
        assert!(d.should_repeat(500));
        assert_eq!(d.next_repeat_due(0), 500);
        assert_eq!(d.next_repeat_due(500), 600);
        assert_eq!(d.next_repeat_due(650), 700);
    }

    #[test]
    fn holding_repeats_after_the_delay_and_every_interval() {
        let d = desc();
        let mut state = RepeatButtonState::new();
        state.begin();
        assert!(!state.advance(&d, 400));
        assert!(
            state.advance(&d, 200),
            "crossing 500 ms fires the first repeat"
        );
        assert!(state.advance(&d, 100), "the next interval fires again");
        assert!(!state.advance(&d, 50));
        state.end();
        assert!(!state.held);
        assert!(!state.advance(&d, 1_000));
    }

    #[test]
    fn key_down_and_up_drive_held_state() {
        let mut state = RepeatButtonState::new();
        assert!(state.handle_key_down(true));
        assert!(state.held);
        assert!(!state.handle_key_down(true));

        assert!(state.handle_key_up(true));
        assert!(!state.held);
        assert!(!state.handle_key_up(true));
    }

    #[test]
    fn keyboard_activation_collapses_to_pressed() {
        let focused = ControlState {
            focused: true,
            ..ControlState::default()
        };
        let active = keyboard_activation(focused, true);
        assert_eq!(active.phase, PointerPhase::Pressed);

        let inactive = keyboard_activation(focused, false);
        assert_eq!(inactive.phase, PointerPhase::Idle);
    }

    #[test]
    fn a_disabled_button_never_repeats_visually() {
        let output = emit_repeat_button(
            1,
            &desc().disabled(true),
            &RepeatButtonState {
                held: true,
                elapsed_ms: 900,
            },
            ControlState::default(),
            &mut [],
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv as u16,
            Token::CONTROL_DISABLED_BG.raw()
        );
        assert!(output.hit.is_none());
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let repeat = RepeatButtonState {
                            held: focused,
                            elapsed_ms: 750,
                        };
                        counts.push(
                            emit_repeat_button(1, &d, &repeat, state, &mut [])
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_without_inset() {
        let d = desc();
        let out = emit_repeat_button(
            1,
            &d,
            &RepeatButtonState::new(),
            ControlState::default(),
            &mut [],
        );
        assert_eq!(out.primitives.len(), 2);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [d.radius; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);
    }
}
