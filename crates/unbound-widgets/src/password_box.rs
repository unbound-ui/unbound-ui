
use accesskit::{Role, Toggled};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_anim::{
    DurationToken, IconMotionSlot, IconMotionSpec, IconMotionTier, IconSpringProfile,
    MorphTrigger, MotionCategory, SemanticIconMotion,
};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, KeyChord, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, instance, outlined, surface};
use crate::text_input::{TEXT_INPUT_LAYER, focus_underline};
use crate::{
    AlignX, AlignY, ControlState, IconDrawCommand, IconMotionBinding, PointerPhase, TextCtx,
    UiWidget, WidgetInputEvent, WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};

pub const MASK_CHAR: char = '\u{25cf}';
pub const PASSWORD_BOX_RADIUS: f32 = 4.0;
pub const PASSWORD_BOX_HEIGHT: f32 = 32.0;
pub const PASSWORD_BOX_FONT_SIZE: f32 = 14.0;
pub const PASSWORD_BOX_INNER_BUTTON_WIDTH: f32 = 30.0;
pub const PASSWORD_BOX_INNER_BUTTON_MARGIN: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PasswordBoxDesc {
    pub rect: Rect,
    pub label: String,
    pub placeholder: String,
    pub disabled: bool,
    pub z: u16,
    pub radius: f32,
    pub font_size: f32,
}

impl PasswordBoxDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            placeholder: String::new(),
            disabled: false,
            z: 709,
            radius: PASSWORD_BOX_RADIUS,
            font_size: PASSWORD_BOX_FONT_SIZE,
        }
    }

    #[must_use]
    pub fn password(placeholder: impl Into<String>) -> Self {
        Self::new(Rect::new(0.0, 0.0, 200.0, PASSWORD_BOX_HEIGHT)).with_placeholder(placeholder)
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn reveal_rect(&self) -> Rect {
        let height = (self.rect.size.y - PASSWORD_BOX_INNER_BUTTON_MARGIN * 2.0).max(16.0);
        Rect::new(
            self.rect.max().x - PASSWORD_BOX_INNER_BUTTON_MARGIN - PASSWORD_BOX_INNER_BUTTON_WIDTH,
            self.rect.origin.y + PASSWORD_BOX_INNER_BUTTON_MARGIN,
            PASSWORD_BOX_INNER_BUTTON_WIDTH,
            height,
        )
    }

    #[must_use]
    pub fn accessible_label(&self) -> String {
        if self.label.is_empty() {
            self.placeholder.clone()
        } else {
            self.label.clone()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasswordBoxState {
    pub text: String,
    pub reveal: bool,
}

impl PasswordBoxState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            reveal: false,
        }
    }

    #[must_use]
    pub fn masked_text(&self) -> String {
        let count = self.text.chars().count();
        let mut masked = String::with_capacity(count * MASK_CHAR.len_utf8());
        for _ in 0..count {
            masked.push(MASK_CHAR);
        }
        masked
    }

    #[must_use]
    pub fn display_text(&self) -> String {
        if self.reveal {
            self.text.clone()
        } else {
            self.masked_text()
        }
    }

    pub fn toggle_reveal(&mut self) {
        self.reveal = !self.reveal;
    }

    pub fn insert_text(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub fn backspace(&mut self) -> bool {
        self.text.pop().is_some()
    }

    pub fn clear(&mut self) {
        self.text.clear();
    }

    pub fn handle_command(&mut self, id: &unbound_input::CommandId) -> bool {
        if id.as_str() == unbound_input::commands::builtin_commands::PASSWORD_TOGGLE_REVEAL {
            self.toggle_reveal();
            true
        } else {
            false
        }
    }

    pub fn handle_key(&mut self, chord: &KeyChord) -> bool {
        match chord.key {
            KeyName::Named("Backspace") => self.backspace(),
            KeyName::Named("Escape") => {
                if !self.text.is_empty() {
                    self.clear();
                    true
                } else {
                    false
                }
            }
            KeyName::Char(c) if !chord.ctrl && !chord.alt && !chord.meta && !c.is_control() => {
                self.text.push(c);
                true
            }
            _ => false,
        }
    }
}

impl UiWidget for PasswordBoxDesc {
    type State = PasswordBoxState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::TextInput { ime_allowed: false };

    fn initial_state(&self) -> Self::State {
        if self.label.is_empty() {
            PasswordBoxState::new()
        } else {
            PasswordBoxState::with_text(&self.label)
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let sample = if !self.label.is_empty() {
            self.label.as_str()
        } else {
            self.placeholder.as_str()
        };
        let measured = text_ctx.measure_line(sample, self.font_size, 400);
        Vec2::new(
            (measured.x + 44.0).max(self.rect.width()).max(160.0),
            PASSWORD_BOX_HEIGHT,
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if self.disabled {
                return WidgetReduceOutcome::ignored();
            }
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let mut desc = self.clone();
                    desc.rect = rect;
                    if desc.reveal_rect().contains_point(*pos) {
                        state.toggle_reveal();
                        true
                    } else {
                        true
                    }
                }
                WidgetInputEvent::Command { id, .. } => state.handle_command(id),
                WidgetInputEvent::TextInput(text) => {
                    state.insert_text(text);
                    true
                }
                WidgetInputEvent::KeyDown(chord) => {
                    if matches!(chord.key, KeyName::Char(_)) && !chord.ctrl && !chord.alt && !chord.meta
                    {
                        false
                    } else {
                        state.handle_key(chord)
                    }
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
        let display = state.display_text();
        let sample = if state.text.is_empty() {
            desc.placeholder.as_str()
        } else {
            &display
        };
        let text_rect = Rect::new(
            rect.origin.x + 11.0,
            rect.origin.y,
            (rect.width() - 48.0).max(0.0),
            rect.height(),
        );
        let mut glyphs = text_ctx.shape_line(
            sample,
            text_rect,
            desc.font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_password_box(node, &desc, state, control, &mut glyphs)
    }
}

#[must_use]
pub const fn reveal_button_node(node: u64) -> u64 {
    node ^ 0x0050_4245_5945
}

#[must_use]
pub const fn password_eye_node(node: u64) -> u64 {
    reveal_button_node(node)
}

#[must_use]
pub const fn password_eye_blink_spec() -> IconMotionSpec {
    SemanticIconMotion::EyeBlink.default_spec()
}

#[must_use]
pub const fn password_eye_slash_spec() -> IconMotionSpec {
    IconMotionSpec::state_morph(
        MotionCategory::Movement,
        MorphTrigger::StateChange,
        DurationToken::Gentle,
        DurationToken::Medium,
    )
}

#[must_use]
pub fn emit_password_box(
    node: u64,
    desc: &PasswordBoxDesc,
    state: &PasswordBoxState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let radii = [desc.radius; 4];
    let disabled = control.disabled || desc.disabled;
    let eye = desc.reveal_rect();

    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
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
    } else if state.text.is_empty() {
        Token::TEXT_SECONDARY
    } else {
        Token::TEXT_PRIMARY
    };
    let show_eye = control.focused && !disabled && !state.text.is_empty();
    let eye_key = password_eye_node(node);
    let eye_ink = if disabled {
        Token::TEXT_DISABLED
    } else if state.reveal {
        Token::PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    let eye_opacity = if show_eye { 1.0 } else { 0.0 };

    let mut primitives = Vec::with_capacity(8 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());
    let mut icons = Vec::with_capacity(1);

    primitives.push(outlined(rect, desc.radius, fill, border, 1.0, 0.0, z));
    let underline = if disabled || control.focused {
        Token::NONE
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let inset = desc.radius.min(rect.size.x * 0.5);
    let mut bottom_stroke = instance(
        Rect::new(
            rect.origin.x + inset,
            rect.max().y - 1.0,
            (rect.size.x - inset * 2.0).max(0.0),
            1.0,
        ),
        [0.0; 4],
        underline,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        z + 1,
    );
    if underline != Token::NONE {
        bottom_stroke.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.92);
    }
    primitives.push(bottom_stroke);
    primitives.push(focus_underline(
        rect,
        desc.radius,
        z + 1,
        if control.focused && !disabled {
            1.0
        } else {
            0.0
        },
    ));

    primitives.push(surface(eye, 4.0, Token::NONE, z + 1));
    let slash_target = if state.reveal { 1.0 } else { 0.0 };
    let eye_source = IconSource::Animated(
        AnimatedIconSource::new(
            AnimatedIconPreset::EyeBlink {
                slash_progress: slash_target,
            },
            0.0,
        )
        .with_reduced_motion(disabled),
    );
    let eye_slot = if disabled {
        IconMotionSlot::new(IconMotionTier::M0)
    } else {
        IconMotionSlot::new(IconMotionTier::M3)
    };
    let eye_binding = IconMotionBinding::new(0, eye_slot, password_eye_blink_spec())
        .with_secondary_spec(password_eye_slash_spec())
        .with_secondary_spring_profile(IconSpringProfile::SpatialStandard)
        .with_trigger_node(eye_key)
        .with_state_target(slash_target);
    icons.push(
        IconDrawCommand::centered(
            eye_source,
            eye,
            14.0,
            IconRenderOptions::new(eye_ink)
                .with_opacity(eye_opacity)
                .with_disabled(disabled)
                .with_z(z + 2),
        )
        .with_motion_slot(eye_binding),
    );

    emit_glyphs(glyphs, ink, z + 2, &mut primitives, &mut payloads);

    let hit = (!disabled).then(|| {
        HitRegion::new(node, TEXT_INPUT_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded { radii, corner_n: 2.0 })
            .with_cursor(CursorKind::Text)
    });

    let a11y_label = {
        let label = desc.accessible_label();
        if label.is_empty() {
            "Password".to_owned()
        } else {
            label
        }
    };
    let mut a11y = A11yNode::new(Role::PasswordInput, a11y_label, rect)
        .clickable()
        .disabled(disabled)
        .with_value(state.masked_text());
    if !desc.placeholder.is_empty() {
        a11y = a11y.with_placeholder(desc.placeholder.clone());
    }
    a11y.actions.insert(A11yAction::SetValue);
    a11y.actions.insert(A11yAction::ReplaceSelectedText);
    a11y.actions.insert(A11yAction::SetTextSelection);
    a11y.actions.insert(A11yAction::Focus);

    let text_input_mode = if !disabled {
        unbound_input::TextInputMode::active_with_cursor_area(
            false,
            [rect.origin.x, rect.origin.y, rect.size.x, rect.size.y],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        text_input_mode,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::PASSWORD_BOX),
        );
    }

    if !disabled {
        let eye_label = if state.reveal {
            "Hide password"
        } else {
            "Show password"
        };
        out.with_sub_control(
            eye_key,
            HitRegion::new(eye_key, TEXT_INPUT_LAYER, u32::from(z) + 1, eye)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, eye_label, eye)
                .clickable()
                .with_toggled(if state.reveal {
                    Toggled::True
                } else {
                    Toggled::False
                }),
            true,
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> PasswordBoxDesc {
        PasswordBoxDesc::new(Rect::new(0.0, 0.0, 220.0, PASSWORD_BOX_HEIGHT))
            .with_placeholder("Password")
    }

    #[test]
    fn masked_text_replaces_every_scalar_with_the_mask_character() {
        let state = PasswordBoxState::with_text("hunter2");
        assert_eq!(state.masked_text(), MASK_CHAR.to_string().repeat(7));
        assert_eq!(state.display_text(), state.masked_text());
        assert_eq!(
            state.masked_text().chars().count(),
            state.text.chars().count()
        );
    }

    #[test]
    fn revealing_shows_the_plain_buffer_and_toggles_back() {
        let mut state = PasswordBoxState::with_text("s3cret");
        assert_eq!(state.display_text(), MASK_CHAR.to_string().repeat(6));
        state.toggle_reveal();
        assert_eq!(state.display_text(), "s3cret");
        state.toggle_reveal();
        assert_eq!(state.display_text(), MASK_CHAR.to_string().repeat(6));
    }

    #[test]
    fn the_eye_button_is_a_separate_sub_control() {
        let out = emit_password_box(
            7,
            &desc(),
            &PasswordBoxState::with_text("abc"),
            ControlState::default(),
            &mut [],
        );
        assert_eq!(out.sub_hits.len(), 1);
        assert_eq!(out.sub_hits[0].node, reveal_button_node(7));
        assert!(out.sub_hits[0].bounds.max().x <= desc().rect.max().x);
        assert_eq!(out.sub_a11y.len(), 1);
        assert_eq!(out.sub_a11y[0].1.role, Role::Button);
        assert!(out.focus_emits.iter().any(|e| matches!(e, crate::FocusEmit::Node(n) if n.id == unbound_input::FocusId::new(reveal_button_node(7)))));
        let node = out.a11y.expect("reachable");
        assert_eq!(node.role, Role::PasswordInput);
        assert_eq!(node.value, MASK_CHAR.to_string().repeat(3));
    }

    #[test]
    fn hover_changes_the_field() {
        let idle = emit_password_box(
            1,
            &desc(),
            &PasswordBoxState::with_text("abc"),
            ControlState::default(),
            &mut [],
        );
        let hovered = emit_password_box(
            1,
            &desc(),
            &PasswordBoxState::with_text("abc"),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_ne!(idle.primitives, hovered.primitives);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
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
                        counts.push(
                            emit_password_box(
                                1,
                                &desc(),
                                &PasswordBoxState::with_text("abc"),
                                state,
                                &mut [],
                            )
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
    fn keyboard_operations_modify_state() {
        let mut state = PasswordBoxState::new();
        state.insert_text("123");
        assert_eq!(state.text, "123");
        state.insert_text("4");
        assert_eq!(state.text, "1234");
        assert!(state.backspace());
        assert_eq!(state.text, "123");

        let chord_char = KeyChord::character('5');
        assert!(state.handle_key(&chord_char));
        assert_eq!(state.text, "1235");

        let chord_bs = KeyChord::named("Backspace");
        assert!(state.handle_key(&chord_bs));
        assert_eq!(state.text, "123");

        assert!(state.handle_command(&unbound_input::CommandId::new(
            unbound_input::commands::builtin_commands::PASSWORD_TOGGLE_REVEAL,
        )));
        assert!(state.reveal);

        let chord_esc = KeyChord::named("Escape");
        assert!(state.handle_key(&chord_esc));
        assert_eq!(state.text, "");
    }

    #[test]
    fn password_box_masks_a11y_value_and_uses_password_input_role() {
        let desc = PasswordBoxDesc::new(Rect::new(0.0, 0.0, 220.0, 32.0))
            .with_placeholder("Enter password");
        let mut state = PasswordBoxState::new();
        state.text = "SuperSecret!".to_owned();
        let out = emit_password_box(1, &desc, &state, ControlState::default(), &mut []);
        let a11y = out.a11y.expect("password box a11y");
        assert_eq!(a11y.role, Role::PasswordInput);
        assert!(!a11y.value.contains("SuperSecret"));
        assert_eq!(a11y.placeholder, "Enter password");
    }

    #[test]
    fn password_eye_uses_unified_icon_pipeline_and_independent_trigger_node() {
        let node = 42;
        let focused = ControlState {
            focused: true,
            ..ControlState::default()
        };
        let hovered_box = ControlState {
            focused: true,
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let st_hidden = PasswordBoxState::with_text("s3cret");
        let mut st_revealed = PasswordBoxState::with_text("s3cret");
        st_revealed.toggle_reveal();

        let out_hidden = emit_password_box(node, &desc(), &st_hidden, focused, &mut []);
        let out_box_hover = emit_password_box(node, &desc(), &st_hidden, hovered_box, &mut []);
        let out_revealed = emit_password_box(node, &desc(), &st_revealed, focused, &mut []);

        let eye_key = password_eye_node(node);
        assert_eq!(eye_key, reveal_button_node(node));
        assert_ne!(eye_key, node);
        assert_eq!(out_hidden.primitives[3], out_box_hover.primitives[3]);

        assert_eq!(out_hidden.icons.len(), 1);
        assert_eq!(
            out_hidden.icons[0].source,
            IconSource::Animated(AnimatedIconSource::new(
                AnimatedIconPreset::EyeBlink {
                    slash_progress: 0.0,
                },
                0.0,
            ))
        );
        assert_eq!(
            out_revealed.icons[0].source,
            IconSource::Animated(AnimatedIconSource::new(
                AnimatedIconPreset::EyeBlink {
                    slash_progress: 1.0,
                },
                0.0,
            ))
        );

        let binding_hidden = out_hidden.icons[0]
            .motion_slot
            .expect("password eye must bind M3 motion slot");
        assert_eq!(binding_hidden.trigger_node, Some(eye_key));
        assert_ne!(binding_hidden.trigger_node, Some(node));
        assert_eq!(binding_hidden.max_tier(), IconMotionTier::M3);
        assert_eq!(binding_hidden.spec, password_eye_blink_spec());
        assert_eq!(
            binding_hidden.secondary_spec,
            Some(password_eye_slash_spec())
        );
        assert_eq!(
            binding_hidden.secondary_spring_profile,
            Some(IconSpringProfile::SpatialStandard)
        );
        assert_eq!(binding_hidden.state_target, Some(0.0));

        let binding_revealed = out_revealed.icons[0]
            .motion_slot
            .expect("revealed password eye must bind motion slot");
        assert_eq!(binding_revealed.state_target, Some(1.0));

        let out_disabled = emit_password_box(
            node,
            &desc().disabled(true),
            &st_hidden,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut [],
        );
        let disabled_binding = out_disabled.icons[0]
            .motion_slot
            .expect("disabled eye keeps slot for stable shape");
        assert!(disabled_binding.slot.is_silent());
        assert_eq!(disabled_binding.max_tier(), IconMotionTier::M0);
        assert_eq!(out_disabled.icons[0].options.opacity, 0.0);
    }

    #[test]
    fn password_eye_dual_channel_blink_and_slash_preemption() {
        use std::time::{Duration, Instant};
        use unbound_anim::{IconMotionEvent, IconMotionPhase, IconMotionState, MotionPolicy};

        let policy = MotionPolicy::normal();
        let t0 = Instant::now();
        let mut blink = IconMotionState::new(password_eye_blink_spec());
        let mut slash = IconMotionState::new(password_eye_slash_spec());

        let pending = blink.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            policy,
            MotionCategory::Decorative,
        );
        assert!(!pending.is_animating);
        assert_eq!(pending.wake_after, Some(Duration::from_millis(24)));

        let playing = blink.step(
            0.024,
            t0 + Duration::from_millis(24),
            policy,
            MotionCategory::Decorative,
        );
        assert!(playing.is_animating);
        assert!(matches!(blink.phase(), IconMotionPhase::Playing { .. }));

        let t_click = t0 + Duration::from_millis(50);
        let preempted = blink.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t_click,
            policy,
            MotionCategory::Decorative,
        );
        assert!(!preempted.is_animating);
        assert_eq!(blink.phase(), IconMotionPhase::Idle);

        let slash_start = slash.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t_click,
            policy,
            MotionCategory::Movement,
        );
        assert!(slash_start.is_animating);
        let slash_mid = slash.step(
            0.090,
            t_click + Duration::from_millis(90),
            policy,
            MotionCategory::Movement,
        );
        assert!(slash_mid.progress > 0.0 && slash_mid.progress < 1.0);

        let reduced = MotionPolicy::reduced();
        let mut blink_r = IconMotionState::new(password_eye_blink_spec());
        let br = blink_r.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            reduced,
            MotionCategory::Decorative,
        );
        assert!(!br.is_animating);
        assert_eq!(br.wake_after, None);

        let mut slash_r = IconMotionState::new(password_eye_slash_spec());
        let sr = slash_r.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0,
            reduced,
            MotionCategory::Movement,
        );
        assert!(!sr.is_animating);
        assert!((sr.progress - 1.0).abs() < 1e-6);
    }

    #[test]
    fn password_box_resolved_stable_shape_across_24_states_and_reveal() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_gpu::data::GpuTransform;
        use unbound_icons::IconAtlas;

        let mut atlas = IconAtlas::new();
        let mut baseline: Option<(usize, usize)> = None;

        for text in ["", "abc"] {
            for reveal in [false, true] {
                let mut pb_state = PasswordBoxState::with_text(text);
                pb_state.reveal = reveal;
                for phase in [
                    PointerPhase::Idle,
                    PointerPhase::Hovered,
                    PointerPhase::Pressed,
                ] {
                    for focused in [false, true] {
                        for disabled in [false, true] {
                            for selected in [false, true] {
                                let control = ControlState {
                                    phase,
                                    focused,
                                    focus_visible: focused,
                                    disabled,
                                    selected,
                                };
                                let mut out =
                                    emit_password_box(1, &desc(), &pb_state, control, &mut []);
                                let mut transforms = vec![GpuTransform::IDENTITY];
                                IconEmitContext::new(&mut atlas, 1.0)
                                    .resolve_widget_output(&mut out, &mut transforms);
                                let shape = (out.primitives.len(), out.payloads.len());
                                if let Some(expected) = baseline {
                                    assert_eq!(
                                        shape, expected,
                                        "Stable Shape violated for text={text:?}, reveal={reveal}, control={control:?}"
                                    );
                                } else {
                                    baseline = Some(shape);
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(baseline.is_some());
    }

    #[test]
    fn single_primitive_background_preserves_z_order_and_adr0128_bottom_opacity() {
        let d = desc();
        let state = PasswordBoxState::with_text("abc");
        let out = emit_password_box(1, &d, &state, ControlState::default(), &mut []);
        assert_eq!(out.primitives.len(), 4);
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
        assert_eq!(bg.depth_u16(), d.z);

        let bottom = &out.primitives[1];
        assert_eq!(bottom.depth_u16(), d.z + 1);
        assert!((bottom.opacity() - 0.92).abs() < 0.01);
        assert_eq!(out.primitives[2].depth_u16(), d.z + 1);
        assert_eq!(out.primitives[3].depth_u16(), d.z + 1);
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].options.z, d.z + 2);
    }
}
