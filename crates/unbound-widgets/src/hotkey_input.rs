
use accesskit::{Live, Role};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{
    CommandId, ConflictSeverity, CursorKind, EffectiveBinding, HitRegion, InputChord, InputKey,
    InputSequence, KeyChord, KeyDisplayDialect, KeyName, ShortcutConflict, ShortcutDisplaySpec,
    TriggerPhase, detect_conflicts, is_forbidden_global_left_click,
};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::TextCtx;
use crate::kbd::{KbdSize, KbdVariant};
use crate::primitive::{glyphs, outlined, surface};
use crate::shortcut_hint::{OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_math::Vec2;
use crate::ergonomics::{AlignX, AlignY, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};

const HOTKEY_RADIUS: f32 = 4.0;

#[must_use]
pub fn is_modifier_only_chord(chord: &KeyChord) -> bool {
    match chord.key {
        KeyName::Named(name) => matches!(
            name.to_ascii_lowercase().as_str(),
            "control"
                | "ctrl"
                | "controlleft"
                | "controlright"
                | "shift"
                | "shiftleft"
                | "shiftright"
                | "alt"
                | "altleft"
                | "altright"
                | "meta"
                | "super"
                | "win"
                | "metaleft"
                | "metaright"
                | "superleft"
                | "superright"
        ),
        KeyName::Char(_) | KeyName::Function(_) => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyRecordOutcome {
    Ignored,
    Cancelled,
    Cleared,
    Rejected { reason: String },
    Recorded { conflicts: Vec<ShortcutConflict> },
}

#[must_use]
pub fn is_reserved_system_chord(chord: InputChord) -> bool {
    match chord.key {
        InputKey::Named("Delete") if chord.ctrl && chord.alt => true,
        InputKey::Function(4) if chord.alt && !chord.ctrl && !chord.shift && !chord.meta => true,
        InputKey::Char('l' | 'L') if chord.meta && !chord.ctrl && !chord.alt && !chord.shift => {
            true
        }
        _ => false,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HotkeyInputState {
    pub chord: Option<KeyChord>,
    pub sequence: Option<InputSequence>,
    pub phase: TriggerPhase,
    pub append_sequence_mode: bool,
    pub recording: bool,
    pub conflict: bool,
    pub rejected_reason: Option<String>,
    pub conflicts: Vec<ShortcutConflict>,
}

#[must_use]
pub const fn hotkey_clear_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x900
}

#[must_use]
pub fn format_key_chord(chord: &KeyChord) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(5);
    if chord.ctrl {
        parts.push("Ctrl".to_owned());
    }
    if chord.alt {
        parts.push("Alt".to_owned());
    }
    if chord.shift {
        parts.push("Shift".to_owned());
    }
    if chord.meta {
        parts.push("Win".to_owned());
    }
    match chord.key {
        KeyName::Char(c) => {
            parts.push(c.to_ascii_uppercase().to_string());
        }
        KeyName::Named(name) => {
            parts.push(name.to_owned());
        }
        KeyName::Function(n) => {
            parts.push(format!("F{n}"));
        }
    }
    parts.join("+")
}

impl HotkeyInputState {
    #[must_use]
    pub fn formatted_chord(&self) -> Option<String> {
        self.chord.as_ref().map(format_key_chord)
    }

    pub fn start_recording(&mut self) {
        self.recording = true;
        self.conflict = false;
    }

    pub fn cancel_recording(&mut self) {
        self.recording = false;
    }

    pub fn clear(&mut self) {
        self.chord = None;
        self.sequence = None;
        self.recording = false;
        self.append_sequence_mode = false;
        self.conflict = false;
        self.rejected_reason = None;
        self.conflicts.clear();
    }

    pub fn handle_key(&mut self, chord: KeyChord, existing_bindings: &[KeyChord]) -> bool {
        if !self.recording {
            return false;
        }
        if is_modifier_only_chord(&chord) {
            return false;
        }
        let no_mods = !chord.ctrl && !chord.alt && !chord.shift && !chord.meta;
        if no_mods {
            if let KeyName::Named(name) = chord.key {
                if name.eq_ignore_ascii_case("Escape") || name.eq_ignore_ascii_case("Esc") {
                    self.recording = false;
                    return false;
                }
                if name.eq_ignore_ascii_case("Backspace") || name.eq_ignore_ascii_case("Delete") {
                    self.clear();
                    return true;
                }
            }
        }
        self.conflict = existing_bindings.contains(&chord);
        self.chord = Some(chord);
        self.sequence = Some(InputSequence::single(InputChord::from(chord)));
        self.recording = false;
        !self.conflict
    }

    pub fn set_phase(&mut self, phase: TriggerPhase) {
        self.phase = phase;
    }

    pub fn begin_append_sequence(&mut self) {
        self.recording = true;
        self.append_sequence_mode = true;
        self.rejected_reason = None;
    }

    #[must_use]
    pub fn formatted_sequence(&self) -> Option<String> {
        let seq_text = self
            .sequence
            .as_ref()
            .map(InputSequence::display_label)
            .or_else(|| self.formatted_chord())?;
        if self.phase == TriggerPhase::Press {
            Some(seq_text)
        } else {
            Some(format!("{seq_text} [{}]", self.phase.label()))
        }
    }

    pub fn handle_input(
        &mut self,
        chord: InputChord,
        target_context: Option<&str>,
        existing: &[EffectiveBinding],
        command_id: &CommandId,
    ) -> HotkeyRecordOutcome {
        if !self.recording {
            return HotkeyRecordOutcome::Ignored;
        }
        self.rejected_reason = None;

        if chord.has_no_modifiers() {
            if let InputKey::Named(name) = chord.key {
                if name.eq_ignore_ascii_case("Escape") || name.eq_ignore_ascii_case("Esc") {
                    self.recording = false;
                    self.append_sequence_mode = false;
                    return HotkeyRecordOutcome::Cancelled;
                }
                if name.eq_ignore_ascii_case("Backspace") || name.eq_ignore_ascii_case("Delete") {
                    self.clear();
                    self.sequence = None;
                    self.append_sequence_mode = false;
                    self.conflicts.clear();
                    return HotkeyRecordOutcome::Cleared;
                }
            }
        }

        if is_reserved_system_chord(chord) {
            let reason = "Reserved system shortcut cannot be bound".to_owned();
            self.rejected_reason = Some(reason.clone());
            return HotkeyRecordOutcome::Rejected { reason };
        }

        let candidate_seq = if self.append_sequence_mode {
            let mut steps = self
                .sequence
                .as_ref()
                .map(|s| s.steps().to_vec())
                .unwrap_or_default();
            steps.push(chord);
            InputSequence::from(steps)
        } else {
            InputSequence::single(chord)
        };

        if is_forbidden_global_left_click(&candidate_seq, self.phase, target_context) {
            let reason = "Global unmodified Left Click is forbidden".to_owned();
            self.rejected_reason = Some(reason.clone());
            return HotkeyRecordOutcome::Rejected { reason };
        }

        let conflicts = detect_conflicts(
            command_id,
            &candidate_seq,
            self.phase,
            target_context,
            existing,
        );
        self.conflict = conflicts
            .iter()
            .any(|c| c.severity == ConflictSeverity::Hard);
        self.conflicts = conflicts.clone();
        self.sequence = Some(candidate_seq);
        self.recording = false;
        self.append_sequence_mode = false;
        HotkeyRecordOutcome::Recorded { conflicts }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HotkeyInputDesc {
    pub rect: Rect,
    pub shortcut_text: String,
    pub sequence: Option<InputSequence>,
    pub phase: TriggerPhase,
    pub dialect: KeyDisplayDialect,
    pub recording: bool,
    pub conflict: bool,
    pub label: String,
    pub z: u16,
}

impl HotkeyInputDesc {
    #[must_use]
    pub fn new(rect: Rect, shortcut_text: impl Into<String>) -> Self {
        Self {
            rect,
            shortcut_text: shortcut_text.into(),
            sequence: None,
            phase: TriggerPhase::Press,
            dialect: KeyDisplayDialect::host_default(),
            recording: false,
            conflict: false,
            label: "Shortcut Input".to_owned(),
            z: 600,
        }
    }

    #[must_use]
    pub fn from_sequence(rect: Rect, sequence: InputSequence) -> Self {
        let label = sequence.display_label();
        Self {
            sequence: Some(sequence),
            ..Self::new(rect, label)
        }
    }

    #[must_use]
    pub fn with_sequence(mut self, sequence: Option<InputSequence>) -> Self {
        self.sequence = sequence;
        self
    }

    #[must_use]
    pub const fn with_phase(mut self, phase: TriggerPhase) -> Self {
        self.phase = phase;
        self
    }

    #[must_use]
    pub const fn with_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    #[must_use]
    pub fn resolve_display_spec(&self) -> Option<ShortcutDisplaySpec> {
        let phase = (self.phase != TriggerPhase::Press).then_some(self.phase);
        if let Some(ref seq) = self.sequence {
            if !seq.is_empty() {
                return Some(ShortcutDisplaySpec::from_sequence(seq).with_phase(phase));
            }
        }
        if self.shortcut_text.is_empty() {
            return None;
        }
        unbound_input::parse_shortcut_str(&self.shortcut_text)
            .ok()
            .filter(|s| !s.is_empty())
            .map(|spec| {
                if phase.is_some() {
                    spec.with_phase(phase)
                } else {
                    spec
                }
            })
    }
}

#[must_use]
pub fn emit_hotkey_input(
    node: u64,
    desc: &HotkeyInputDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_hotkey_input_with_text_ctx(node, desc, state, label_glyphs, None)
}

#[must_use]
pub fn emit_hotkey_input_with_text_ctx(
    node: u64,
    desc: &HotkeyInputDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    let border = if desc.conflict {
        Token::ERROR
    } else if desc.recording || state.focused {
        Token::PRIMARY
    } else if hovered {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(
        desc.rect,
        HOTKEY_RADIUS,
        if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        },
        border,
        1.0,
        0.0,
        desc.z,
    ));

    let slot_w = (desc.rect.width() - 32.0).max(16.0);
    let slot_x = desc.rect.origin.x + 6.0;
    let resolved_spec = if desc.recording {
        None
    } else {
        desc.resolve_display_spec()
    };

    let a11y_value = if let Some(ref spec) = resolved_spec {
        let hint_h = KbdSize::Sm.height();
        let hint_y = desc.rect.origin.y + (desc.rect.height() - hint_h) * 0.5;
        let hint_desc =
            ShortcutHintDesc::from_spec(Rect::new(slot_x, hint_y, slot_w, hint_h), spec.clone())
                .with_variant(KbdVariant::Plain)
                .with_size(KbdSize::Sm)
                .with_dialect(desc.dialect)
                .with_available_width(Some(slot_w))
                .with_overflow_policy(OverflowPolicy::Visible)
                .with_z(desc.z + 1);
        let hint_state = ControlState {
            disabled: state.disabled,
            ..ControlState::default()
        };
        let hint_out = emit_shortcut_hint(node ^ 0x484B_5F48, &hint_desc, hint_state, text_ctx);
        WidgetOutput::extend_primitives_and_payloads(
            &mut primitives,
            &mut payloads,
            hint_out.primitives,
            hint_out.payloads,
        );
        spec.a11y_label(desc.dialect)
    } else {
        if !label_glyphs.is_empty() {
            glyphs(
                label_glyphs,
                if desc.recording {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                },
                desc.z + 3,
                &mut primitives,
                &mut payloads,
            );
        }
        desc.shortcut_text.clone()
    };

    let dot_r = Rect::new(
        desc.rect.max().x - 16.0,
        desc.rect.origin.y + (desc.rect.height() - 8.0) * 0.5,
        8.0,
        8.0,
    );
    primitives.push(surface(
        dot_r,
        4.0,
        if desc.conflict {
            Token::ERROR
        } else if desc.recording {
            Token::PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        desc.z + 1,
    ));

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y_label = if desc.label.is_empty() {
        "Keyboard shortcut".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::TextInput, a11y_label, desc.rect)
        .clickable()
        .disabled(state.disabled)
        .with_value(a11y_value);
    a11y.actions.insert(A11yAction::SetValue);
    if desc.recording {
        a11y = a11y
            .with_description("Recording shortcut")
            .with_live(Live::Polite);
    }

    let text_input_mode = if !state.disabled && desc.recording {
        unbound_input::TextInputMode::active(false)
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        text_input_mode,
        ..Default::default()
    };

    if !state.disabled {
        let clear_key = hotkey_clear_node(node);
        let clear_r = Rect::new(dot_r.origin.x - 4.0, dot_r.origin.y - 4.0, 16.0, 16.0);
        out.with_sub_control(
            clear_key,
            HitRegion::new(clear_key, CONTROL_LAYER, u32::from(desc.z) + 1, clear_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, "Clear shortcut", clear_r).clickable(),
            true,
        );
    }

    out
}

impl HotkeyInputDesc {
    #[must_use]
    pub fn shortcut(shortcut_text: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, shortcut_text)
    }

    #[must_use]
    pub fn sequence(mut self, sequence: Option<unbound_input::InputSequence>) -> Self {
        self.sequence = sequence;
        self
    }

    #[must_use]
    pub const fn phase(mut self, phase: unbound_input::TriggerPhase) -> Self {
        self.phase = phase;
        self
    }

    #[must_use]
    pub const fn dialect(mut self, dialect: unbound_input::KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    #[must_use]
    pub fn recording(mut self, recording: bool) -> Self {
        self.recording = recording;
        self
    }

    #[must_use]
    pub fn conflict(mut self, conflict: bool) -> Self {
        self.conflict = conflict;
        self
    }

    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

impl UiWidget for HotkeyInputDesc {
    type State = crate::hotkey_input::HotkeyInputState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::CompositeCustom {
            reason: "Hotkey recorder intercepts raw key chords while recording instead of standard text/IME input",
        };

    fn initial_state(&self) -> Self::State {
        crate::hotkey_input::HotkeyInputState {
            sequence: self.sequence.clone(),
            phase: self.phase,
            recording: self.recording,
            conflict: self.conflict,
            ..Default::default()
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let hint_w = if let Some(spec) = self.resolve_display_spec() {
            crate::shortcut_hint::ShortcutHintDesc::from_spec(Rect::ZERO, spec)
                .with_variant(crate::kbd::KbdVariant::Plain)
                .with_size(crate::kbd::KbdSize::Sm)
                .with_dialect(self.dialect)
                .compute_layout(Some(text_ctx))
                .bounds
                .width()
        } else {
            text_ctx.measure_line(&self.shortcut_text, 12.5, 500).x
        };
        Vec2::new(
            (hint_w + 48.0).max(self.rect.width()).max(148.0),
            self.rect.height().max(32.0),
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
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let clear_r = Rect::new(
                        rect.max().x - 20.0,
                        rect.origin.y + (rect.height() - 16.0) * 0.5,
                        16.0,
                        16.0,
                    );
                    if clear_r.contains_point(*pos)
                        && (state.chord.is_some() || state.sequence.is_some())
                    {
                        state.clear();
                        return WidgetReduceOutcome::consumed();
                    }
                    state.recording = !state.recording;
                    true
                }
                WidgetInputEvent::KeyDown(chord) if state.recording => {
                    let _ = state.handle_key(*chord, &[]);
                    true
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
        desc.sequence = state.sequence.clone().or_else(|| self.sequence.clone());
        desc.phase = state.phase;
        if let Some(seq_text) = state.formatted_sequence() {
            desc.shortcut_text = seq_text;
        } else if state.sequence.is_none() && state.chord.is_none() {
            desc.shortcut_text.clear();
        }
        desc.recording = state.recording;
        desc.conflict = desc.conflict || state.conflict;
        let placeholder_glyphs = if desc.recording {
            let text_r = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + 4.0,
                (rect.width() - 36.0).max(16.0),
                (rect.height() - 8.0).max(12.0),
            );
            text_ctx.shape_line(
                "Press a shortcut...",
                text_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            )
        } else if desc.resolve_display_spec().is_none() {
            let text_r = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + 4.0,
                (rect.width() - 36.0).max(16.0),
                (rect.height() - 8.0).max(12.0),
            );
            text_ctx.shape_line(
                "Not bound",
                text_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        crate::hotkey_input::emit_hotkey_input_with_text_ctx(
            node,
            &desc,
            control,
            &placeholder_glyphs,
            Some(text_ctx),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn hotkey_input_recording_escape_backspace_and_modifier_guard() {
        let existing = vec![KeyChord::character('s').with_ctrl()];
        let mut st = HotkeyInputState::default();

        assert!(!st.handle_key(KeyChord::character('k').with_ctrl(), &existing));
        assert!(st.chord.is_none());

        st.start_recording();
        let ctrl_k = KeyChord::character('k').with_ctrl().with_shift();
        assert!(st.handle_key(ctrl_k, &existing));
        assert!(!st.recording);
        assert!(!st.conflict);
        assert_eq!(st.formatted_chord().as_deref(), Some("Ctrl+Shift+K"));

        st.start_recording();
        let lone_ctrl = KeyChord::named("ControlLeft").with_ctrl();
        assert!(!st.handle_key(lone_ctrl, &existing));
        assert!(st.recording);
        assert_eq!(st.chord, Some(ctrl_k));

        assert!(!st.handle_key(KeyChord::named("Escape"), &existing));
        assert!(!st.recording);
        assert_eq!(st.chord, Some(ctrl_k));

        st.start_recording();
        assert!(!st.handle_key(KeyChord::character('s').with_ctrl(), &existing));
        assert!(st.conflict);
        assert!(!st.recording);

        st.start_recording();
        assert!(st.handle_key(KeyChord::named("Backspace"), &existing));
        assert!(st.chord.is_none());
        assert!(!st.recording);
        assert!(!st.conflict);
    }

    #[test]
    fn hotkey_input_headless_geometry() {
        let rect = Rect::new(20.0, 20.0, 200.0, 32.0);
        let desc = HotkeyInputDesc::new(rect, "Ctrl+K");
        let out = emit_hotkey_input(1, &desc, ControlState::default(), &[]);
        assert_eq!(out.primitives.len(), 4);

        let empty_desc = HotkeyInputDesc::new(rect, "");
        let empty_out = emit_hotkey_input(1, &empty_desc, ControlState::default(), &[]);
        assert_eq!(empty_out.primitives.len(), 2);
        assert_eq!(
            empty_out.primitives[0].border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );

        let mut rec_desc = HotkeyInputDesc::new(rect, "Press shortcut...");
        rec_desc.recording = true;
        let rec_out = emit_hotkey_input(1, &rec_desc, ControlState::default(), &[]);
        assert_eq!(rec_out.primitives.len(), 2);
        assert_eq!(
            rec_out.primitives[0].border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "HotkeyInput",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn hotkey_input_renders_sequence_mouse_wheel_phase_and_compact_degradation() {
        use unbound_input::WheelDirection;

        let seq = InputSequence::from(vec![
            InputChord::character('k').with_ctrl(),
            InputChord::wheel(WheelDirection::Up),
        ]);
        let wide = HotkeyInputDesc::from_sequence(Rect::new(0.0, 0.0, 260.0, 32.0), seq.clone())
            .with_phase(TriggerPhase::Hold)
            .with_dialect(KeyDisplayDialect::Windows);
        let wide_out = emit_hotkey_input(1, &wide, ControlState::default(), &[]);
        assert!(wide_out.primitives.len() >= 6);

        let narrow = HotkeyInputDesc::from_sequence(Rect::new(0.0, 0.0, 96.0, 32.0), seq)
            .with_phase(TriggerPhase::Hold)
            .with_dialect(KeyDisplayDialect::Windows);
        let narrow_out = emit_hotkey_input(1, &narrow, ControlState::default(), &[]);
        assert!(narrow_out.primitives.len() < wide_out.primitives.len());
    }
}
