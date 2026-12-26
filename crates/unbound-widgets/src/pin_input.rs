
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const MAX_PIN_SLOTS: usize = 6;
const CELL_RADIUS: f32 = 4.0;
const CELL_GAP: f32 = 6.0;
const CELL_MIN_HEIGHT: f32 = 32.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinInputState {
    pub digits: Vec<char>,
    pub cursor: usize,
}

#[must_use]
pub const fn pin_cell_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x800 + index as u64)
}

impl PinInputState {
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            let idx = (self.cursor - 1).min(self.digits.len().saturating_sub(1));
            if idx < self.digits.len() {
                self.digits.remove(idx);
            }
            self.cursor -= 1;
        }
    }

    pub fn push_char(&mut self, ch: char, length: usize) {
        let cap = length.clamp(1, MAX_PIN_SLOTS);
        if self.cursor < cap {
            if self.cursor < self.digits.len() {
                self.digits[self.cursor] = ch;
            } else {
                self.digits.push(ch);
            }
            self.cursor = (self.cursor + 1).min(cap);
        }
    }

    pub fn paste(&mut self, text: &str, length: usize) {
        for ch in text.chars().filter(|c| !c.is_whitespace()) {
            if self.cursor >= length.clamp(1, MAX_PIN_SLOTS) {
                break;
            }
            self.push_char(ch, length);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinInputDesc {
    pub rect: Rect,
    pub length: usize,
    pub filled: usize,
    pub masked: bool,
    pub label: String,
    pub z: u16,
}

impl PinInputDesc {
    #[must_use]
    pub fn new(rect: Rect, length: usize, filled: usize) -> Self {
        Self {
            rect,
            length: length.clamp(1, MAX_PIN_SLOTS),
            filled,
            masked: false,
            label: "PIN Input".to_owned(),
            z: 600,
        }
    }

    #[must_use]
    pub fn with_masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    #[must_use]
    pub fn cell_rect(&self, index: usize) -> Rect {
        let len = self.length.clamp(1, MAX_PIN_SLOTS);
        let cell_w = ((self.rect.width() - CELL_GAP * (len - 1) as f32) / len as f32).max(14.0);
        let cell_h = self.rect.height().max(CELL_MIN_HEIGHT);
        Rect::new(
            self.rect.origin.x + index.min(len - 1) as f32 * (cell_w + CELL_GAP),
            self.rect.origin.y,
            cell_w,
            cell_h,
        )
    }
}

#[must_use]
pub fn emit_pin_input(
    node: u64,
    desc: &PinInputDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(13 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    let len = desc.length.clamp(1, MAX_PIN_SLOTS);
    let cell_w = ((desc.rect.width() - CELL_GAP * (len - 1) as f32) / len as f32).max(14.0);
    let cell_h = desc.rect.height().max(CELL_MIN_HEIGHT);

    for idx in 0..MAX_PIN_SLOTS {
        let visible = idx < len;
        let r = Rect::new(
            desc.rect.origin.x + idx.min(len - 1) as f32 * (cell_w + CELL_GAP),
            desc.rect.origin.y,
            cell_w,
            cell_h,
        );
        let mut cell = outlined(
            r,
            CELL_RADIUS,
            if hovered {
                Token::CONTROL_HOVER
            } else {
                Token::CONTROL_FILL
            },
            if state.focused && idx == desc.filled.min(len - 1) {
                Token::PRIMARY
            } else {
                Token::CONTROL_STROKE
            },
            1.0,
            0.0,
            desc.z,
        );
        if !visible {
            cell.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(cell.depth_u16(), 0.0);
        }
        primitives.push(cell);

        let dot_r = Rect::new(
            r.origin.x + (cell_w - 8.0) * 0.5,
            r.origin.y + (cell_h - 8.0) * 0.5,
            8.0,
            8.0,
        );
        let mut dot = surface(dot_r, 4.0, Token::PRIMARY, desc.z + 1);
        if !visible || idx >= desc.filled || (!desc.masked && !label_glyphs.is_empty()) {
            dot.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(dot.depth_u16(), 0.0);
        }
        primitives.push(dot);
    }

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Text)
    });
    let pin_role = if desc.masked {
        Role::PasswordInput
    } else {
        Role::TextInput
    };
    let a11y_label = if desc.label.is_empty() {
        "PIN code".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(pin_role, a11y_label, desc.rect)
        .clickable()
        .disabled(state.disabled)
        .with_size_of_set(len);
    a11y.actions.insert(A11yAction::SetValue);

    let text_input_mode = if !state.disabled {
        unbound_input::TextInputMode::active_with_cursor_area(
            !desc.masked,
            [
                desc.rect.origin.x,
                desc.rect.origin.y,
                desc.rect.size.x,
                desc.rect.size.y,
            ],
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
        for idx in 0..len {
            let r = Rect::new(
                desc.rect.origin.x + idx as f32 * (cell_w + CELL_GAP),
                desc.rect.origin.y,
                cell_w,
                cell_h,
            );
            let key = pin_cell_node(node, idx);
            out.with_sub_control(
                key,
                HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 1, r)
                    .with_cursor(CursorKind::Text),
                {
                    let mut cell_a11y = A11yNode::new(pin_role, format!("Digit {}", idx + 1), r)
                        .clickable()
                        .with_position_in_set(idx + 1, len);
                    cell_a11y.actions.insert(A11yAction::SetValue);
                    cell_a11y
                },
                true,
            );
        }
    }

    out
}
