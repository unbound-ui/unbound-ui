
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::number_input::{NUMBER_RADIUS, spin_down_rect, spin_up_rect};
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DurationUnit {
    #[default]
    Ms,
    Sec,
    Min,
    Hour,
}

impl DurationUnit {
    #[must_use]
    pub const fn multiplier_ms(self) -> f64 {
        match self {
            Self::Ms => 1.0,
            Self::Sec => 1_000.0,
            Self::Min => 60_000.0,
            Self::Hour => 3_600_000.0,
        }
    }

    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Ms => "ms",
            Self::Sec => "s",
            Self::Min => "m",
            Self::Hour => "h",
        }
    }
}

pub fn parse_duration_ms(input: &str, default_unit: DurationUnit) -> Result<u64, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Duration cannot be empty".to_owned());
    }

    let lower = trimmed.to_ascii_lowercase();
    let (num_str, unit) = if let Some(s) = lower.strip_suffix("ms") {
        (s.trim(), DurationUnit::Ms)
    } else if let Some(s) = lower.strip_suffix("sec") {
        (s.trim(), DurationUnit::Sec)
    } else if let Some(s) = lower.strip_suffix('s') {
        (s.trim(), DurationUnit::Sec)
    } else if let Some(s) = lower.strip_suffix("min") {
        (s.trim(), DurationUnit::Min)
    } else if let Some(s) = lower.strip_suffix('m') {
        (s.trim(), DurationUnit::Min)
    } else if let Some(s) = lower.strip_suffix("hr") {
        (s.trim(), DurationUnit::Hour)
    } else if let Some(s) = lower.strip_suffix('h') {
        (s.trim(), DurationUnit::Hour)
    } else {
        (lower.as_str(), default_unit)
    };

    let value: f64 = num_str
        .parse()
        .map_err(|_| format!("Invalid duration value: {trimmed}"))?;
    if !value.is_finite() || value < 0.0 {
        return Err("Duration must be a non-negative finite number".to_owned());
    }

    let ms = (value * unit.multiplier_ms()).round();
    if !ms.is_finite() || ms < 0.0 || ms > u64::MAX as f64 {
        return Err("Duration overflows supported millisecond range".to_owned());
    }
    Ok(ms as u64)
}

#[must_use]
pub fn format_duration_ms(ms: u64) -> String {
    if ms == 0 {
        return "0ms".to_owned();
    }
    if ms % 3_600_000 == 0 {
        return format!("{}h", ms / 3_600_000);
    }
    if ms % 60_000 == 0 {
        return format!("{}m", ms / 60_000);
    }
    if ms >= 1_000 {
        if ms % 1_000 == 0 {
            return format!("{}s", ms / 1_000);
        }
        if ms % 100 == 0 {
            let tenths = ms / 100;
            return format!("{}.{}s", tenths / 10, tenths % 10);
        }
        if ms % 10 == 0 && ms < 60_000 {
            let hundredths = ms / 10;
            return format!("{}.{:02}s", hundredths / 100, hundredths % 100);
        }
    }
    format!("{ms}ms")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DurationInputState {
    value_ms: u64,
    min_ms: u64,
    max_ms: u64,
    step_ms: u64,
    large_step_ms: u64,
    default_unit: DurationUnit,
    draft: String,
    editing: bool,
    error: Option<String>,
}

impl Default for DurationInputState {
    fn default() -> Self {
        Self::new(1000, 0, 3_600_000)
    }
}

impl DurationInputState {
    #[must_use]
    pub fn new(value_ms: u64, min_ms: u64, max_ms: u64) -> Self {
        let max_ms = max_ms.max(min_ms);
        let clamped = value_ms.clamp(min_ms, max_ms);
        Self {
            value_ms: clamped,
            min_ms,
            max_ms,
            step_ms: 100,
            large_step_ms: 1000,
            default_unit: DurationUnit::Ms,
            draft: format_duration_ms(clamped),
            editing: false,
            error: None,
        }
    }

    #[must_use]
    pub fn with_step_ms(mut self, step_ms: u64) -> Self {
        let step = step_ms.max(1);
        self.step_ms = step;
        self.large_step_ms = step.saturating_mul(10);
        self
    }

    #[must_use]
    pub fn with_large_step_ms(mut self, large_step_ms: u64) -> Self {
        self.large_step_ms = large_step_ms.max(1);
        self
    }

    #[must_use]
    pub const fn with_default_unit(mut self, unit: DurationUnit) -> Self {
        self.default_unit = unit;
        self
    }

    #[must_use]
    pub const fn value_ms(&self) -> u64 {
        self.value_ms
    }

    #[must_use]
    pub const fn min_ms(&self) -> u64 {
        self.min_ms
    }

    #[must_use]
    pub const fn max_ms(&self) -> u64 {
        self.max_ms
    }

    #[must_use]
    pub const fn is_editing(&self) -> bool {
        self.editing
    }

    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[must_use]
    pub fn display_text(&self) -> String {
        if self.editing {
            self.draft.clone()
        } else {
            format_duration_ms(self.value_ms)
        }
    }

    pub fn set_value_ms(&mut self, value_ms: u64) -> bool {
        let clamped = value_ms.clamp(self.min_ms, self.max_ms);
        let changed = clamped != self.value_ms;
        self.value_ms = clamped;
        self.draft = format_duration_ms(clamped);
        self.error = None;
        changed
    }

    pub fn set_draft(&mut self, draft: impl Into<String>) {
        self.editing = true;
        self.draft = draft.into();
        self.error = None;
    }

    pub fn commit(&mut self) -> Result<u64, String> {
        let raw = self.draft.clone();
        match parse_duration_ms(&raw, self.default_unit) {
            Ok(ms) => {
                let clamped = ms.clamp(self.min_ms, self.max_ms);
                self.value_ms = clamped;
                self.draft = format_duration_ms(clamped);
                self.editing = false;
                self.error = None;
                Ok(clamped)
            }
            Err(err) => {
                self.draft = format_duration_ms(self.value_ms);
                self.editing = false;
                self.error = Some(err.clone());
                Err(err)
            }
        }
    }

    pub fn on_blur(&mut self) -> Result<u64, String> {
        if self.editing {
            self.commit()
        } else {
            Ok(self.value_ms)
        }
    }

    pub fn cancel(&mut self) {
        self.editing = false;
        self.draft = format_duration_ms(self.value_ms);
        self.error = None;
    }

    pub fn step(&mut self, delta_steps: i32, large: bool) -> bool {
        if delta_steps == 0 {
            return false;
        }
        let step = if large {
            self.large_step_ms
        } else {
            self.step_ms
        };
        let magnitude = step.saturating_mul(delta_steps.unsigned_abs() as u64);
        let next = if delta_steps > 0 {
            self.value_ms.saturating_add(magnitude)
        } else {
            self.value_ms.saturating_sub(magnitude)
        };
        self.editing = false;
        self.set_value_ms(next)
    }

    pub fn handle_named_key(&mut self, key: &str, shift: bool) -> bool {
        match key {
            "ArrowUp" => self.step(1, shift),
            "ArrowDown" => self.step(-1, shift),
            "Enter" => self.commit().is_ok(),
            "Escape" => {
                self.cancel();
                true
            }
            _ => false,
        }
    }

    pub fn handle_command(&mut self, id: &unbound_input::CommandId, shift: bool) -> bool {
        let cmd = id.as_str();
        if cmd == unbound_input::commands::builtin_commands::NAV_UP {
            self.step(1, shift)
        } else if cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
            self.step(-1, shift)
        } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            self.commit().is_ok()
        } else if cmd == unbound_input::commands::builtin_commands::NAV_CANCEL {
            self.cancel();
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DurationInputDesc {
    pub rect: Rect,
    pub value_ms: u64,
    pub display_text: String,
    pub label: String,
    pub has_error: bool,
    pub error_message: Option<String>,
    pub z: u16,
}

impl DurationInputDesc {
    #[must_use]
    pub fn new(rect: Rect, value_ms: u64) -> Self {
        Self {
            rect,
            value_ms,
            display_text: format_duration_ms(value_ms),
            label: "Duration".to_owned(),
            has_error: false,
            error_message: None,
            z: 20,
        }
    }

    #[must_use]
    pub fn from_state(rect: Rect, state: &DurationInputState) -> Self {
        Self {
            rect,
            value_ms: state.value_ms(),
            display_text: state.display_text(),
            label: "Duration".to_owned(),
            has_error: state.error().is_some(),
            error_message: state.error().map(ToOwned::to_owned),
            z: 20,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_error(mut self, error: impl Into<String>) -> Self {
        self.has_error = true;
        self.error_message = Some(error.into());
        self
    }

    #[must_use]
    pub fn error_message_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.max().y + 4.0,
            self.rect.width(),
            18.0,
        )
    }
}

#[must_use]
pub const fn duration_spin_up_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA301
}

#[must_use]
pub const fn duration_spin_down_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA302
}

#[must_use]
pub fn emit_duration_input(
    node: u64,
    desc: &DurationInputDesc,
    state: ControlState,
    text_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let r = desc.rect;
    let z = desc.z;
    let mut primitives = Vec::with_capacity(10 + text_glyphs.len());
    let mut payloads = Vec::with_capacity(4 + text_glyphs.len());

    let (fill, border) = if state.disabled {
        (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
    } else if desc.has_error {
        (Token::INPUT_BG, Token::INPUT_BORDER_ERROR)
    } else if state.phase == PointerPhase::Hovered {
        (Token::INPUT_BG, Token::INPUT_BORDER_HOVER)
    } else {
        (Token::INPUT_BG, Token::CONTROL_STROKE)
    };
    primitives.push(outlined(r, NUMBER_RADIUS, fill, border, 1.0, 0.0, z));

    let accent_tok = if desc.has_error {
        Token::INPUT_BORDER_ERROR
    } else {
        Token::PRIMARY
    };
    let mut accent = surface(
        Rect::new(
            r.origin.x + 1.0,
            r.max().y - 2.0,
            (r.width() - 2.0).max(0.0),
            2.0,
        ),
        0.0,
        accent_tok,
        z + 1,
    );
    accent.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z + 1,
        if !state.disabled && (state.focused || desc.has_error) {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(accent);

    let up_r = spin_up_rect(r);
    let down_r = spin_down_rect(r);
    let spin_fill = if state.disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.phase == PointerPhase::Pressed {
        Token::PRESSED
    } else if state.phase == PointerPhase::Hovered {
        Token::HOVER
    } else {
        Token::CONTROL_FILL
    };
    primitives.push(surface(up_r, 0.0, spin_fill, z + 1));
    primitives.push(surface(down_r, 0.0, spin_fill, z + 1));

    let arrow_tok = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    let ux = up_r.origin.x + up_r.width() * 0.5;
    let uy = up_r.origin.y + up_r.height() * 0.5;
    curve_stroke(
        [ux - 3.0, uy + 1.5],
        [ux, uy - 1.5],
        1.4,
        arrow_tok,
        z + 2,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [ux, uy - 1.5],
        [ux + 3.0, uy + 1.5],
        1.4,
        arrow_tok,
        z + 2,
        &mut primitives,
        &mut payloads,
    );

    let dx = down_r.origin.x + down_r.width() * 0.5;
    let dy = down_r.origin.y + down_r.height() * 0.5;
    curve_stroke(
        [dx - 3.0, dy - 1.5],
        [dx, dy + 1.5],
        1.4,
        arrow_tok,
        z + 2,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [dx, dy + 1.5],
        [dx + 3.0, dy - 1.5],
        1.4,
        arrow_tok,
        z + 2,
        &mut primitives,
        &mut payloads,
    );

    let mut err_bg = outlined(
        desc.error_message_rect(),
        4.0,
        Token::ERROR_SOFT,
        Token::INPUT_BORDER_ERROR,
        1.0,
        0.0,
        z + 2,
    );
    err_bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z + 2,
        if desc.has_error && desc.error_message.is_some() && !state.disabled {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(err_bg);

    if !text_glyphs.is_empty() {
        let text_tok = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(text_glyphs, text_tok, z + 4, &mut primitives, &mut payloads);
    }

    let mut actions = A11yActions::NONE;
    actions.insert(A11yAction::Click);
    actions.insert(A11yAction::Focus);
    actions.insert(A11yAction::SetValue);
    actions.insert(A11yAction::Increment);
    actions.insert(A11yAction::Decrement);
    let a11y_label = if desc.label.is_empty() {
        "Duration".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::SpinButton, a11y_label, r)
        .with_value(desc.display_text.clone())
        .with_actions(actions)
        .with_focusable(!state.disabled)
        .with_numeric_value(desc.value_ms as f64)
        .with_numeric_range(0.0, u64::MAX as f64, Some(1000.0))
        .disabled(state.disabled);
    if let Some(err) = &desc.error_message {
        a11y = a11y.with_description(err.clone());
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), r)
            .with_shape(Shape::Rounded {
                radii: [NUMBER_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Text)
    });

    let text_input_mode = if !state.disabled {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [r.origin.x, r.origin.y, r.size.x, r.size.y],
        )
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
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }

    if !state.disabled {
        let up_id = duration_spin_up_node(node);
        out.with_sub_control(
            up_id,
            HitRegion::new(up_id, CONTROL_LAYER, u32::from(z) + 1, up_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, "Increase Duration", up_r).clickable(),
            false,
        );
        let down_id = duration_spin_down_node(node);
        out.with_sub_control(
            down_id,
            HitRegion::new(down_id, CONTROL_LAYER, u32::from(z) + 1, down_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, "Decrease Duration", down_r).clickable(),
            false,
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn duration_parser_and_formatter_handle_units_and_invalid_input() {
        assert_eq!(parse_duration_ms("500ms", DurationUnit::Ms), Ok(500));
        assert_eq!(parse_duration_ms("1.5s", DurationUnit::Ms), Ok(1500));
        assert_eq!(parse_duration_ms("2m", DurationUnit::Ms), Ok(120_000));
        assert_eq!(parse_duration_ms("1h", DurationUnit::Ms), Ok(3_600_000));
        assert_eq!(parse_duration_ms("25", DurationUnit::Sec), Ok(25_000));

        assert!(parse_duration_ms("", DurationUnit::Ms).is_err());
        assert!(parse_duration_ms("-5s", DurationUnit::Ms).is_err());
        assert!(parse_duration_ms("abc", DurationUnit::Ms).is_err());

        assert_eq!(format_duration_ms(0), "0ms");
        assert_eq!(format_duration_ms(500), "500ms");
        assert_eq!(format_duration_ms(1500), "1.5s");
        assert_eq!(format_duration_ms(120_000), "2m");
        assert_eq!(format_duration_ms(3_600_000), "1h");
    }

    #[test]
    fn duration_input_keyboard_stepping_clamping_and_rollback() {
        let mut st = DurationInputState::new(1000, 200, 5000).with_step_ms(100);
        assert!(st.handle_named_key("ArrowUp", false));
        assert_eq!(st.value_ms(), 1100);
        assert!(st.handle_named_key("ArrowUp", true));
        assert_eq!(st.value_ms(), 2100);

        st.set_draft("30s");
        assert_eq!(st.commit(), Ok(5000));
        assert_eq!(st.display_text(), "5s");

        st.set_draft("not-a-duration");
        assert!(st.commit().is_err());
        assert_eq!(st.value_ms(), 5000);
        assert_eq!(st.display_text(), "5s");
        assert!(st.error().is_some());

        assert!(st.step(-100, true));
        assert_eq!(st.value_ms(), 200);
    }

    #[test]
    fn duration_input_a11y_spinbutton_stable_shape_and_headless() {
        let rect = Rect::new(20.0, 20.0, 180.0, 32.0);
        let desc = DurationInputDesc::new(rect, 1500);
        let out = emit_duration_input(1, &desc, ControlState::default(), &[]);
        let a11y = out.a11y.as_ref().expect("DurationInput must emit A11yNode");
        assert_eq!(a11y.role, Role::SpinButton);
        assert_eq!(a11y.value, "1.5s");

        let base = out.primitives.len();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(
                            emit_duration_input(1, &desc, st, &[]).primitives.len(),
                            base
                        );
                    }
                }
            }
        }

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "DurationInput",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }
}
