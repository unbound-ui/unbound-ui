
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const CONTAINER_RADIUS: f32 = 6.0;
const HEADER_HEIGHT: f32 = 24.0;
const HEADER_FONT_SIZE: f32 = 13.0;
const ITEM_FONT_SIZE: f32 = 13.0;
const ROW_HEIGHT: f32 = 22.0;

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderedItemsControlDesc {
    pub rect: Rect,
    pub header: String,
    pub items: Vec<String>,
    pub chrome: bool,
    pub label: String,
    pub z: f32,
}

impl HeaderedItemsControlDesc {
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>, items: Vec<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            items,
            chrome: false,
            label: "HeaderedItemsControl".to_owned(),
            z: 714.0,
        }
    }

    #[must_use]
    pub const fn with_chrome(mut self, chrome: bool) -> Self {
        self.chrome = chrome;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            "Section",
            vec![
                "Item 1".to_owned(),
                "Item 2".to_owned(),
                "Item 3".to_owned(),
            ],
        )
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_headered_items_control(
    node: u64,
    desc: &HeaderedItemsControlDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_headered_items_control_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_headered_items_control_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &HeaderedItemsControlDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if !desc.chrome {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let border = if !desc.chrome {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let header_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let item_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CONTAINER_RADIUS,
        bg,
        border,
        if desc.chrome { 1.0 } else { 0.0 },
        0.0,
        base_z,
    ));

    let pad_x = if desc.chrome { 10.0 } else { 0.0 };
    let pad_y = if desc.chrome { 6.0 } else { 0.0 };

    if !desc.header.is_empty() {
        let hx = desc.rect.origin.x + pad_x;
        let hy = desc.rect.origin.y + pad_y;
        let quads = shape(&desc.header, Vec2::new(hx, hy), HEADER_FONT_SIZE);
        emit_glyphs(&quads, header_color, base_z.saturating_add(1), &mut primitives, &mut payloads);
    }

    let list_top = desc.rect.origin.y + pad_y + HEADER_HEIGHT;
    let max_y = desc.rect.origin.y + desc.rect.height() - pad_y;
    for (idx, item) in desc.items.iter().enumerate() {
        let y = list_top + idx as f32 * ROW_HEIGHT;
        if y + ITEM_FONT_SIZE > max_y + 2.0 {
            break;
        }
        if !item.is_empty() {
            let quads = shape(item, Vec2::new(desc.rect.origin.x + pad_x, y), ITEM_FONT_SIZE);
            emit_glyphs(&quads, item_color, base_z.saturating_add(1), &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CONTAINER_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::List, desc.label.clone(), desc.rect)
            .with_description(desc.header.clone())
            .disabled(disabled),
    );

    WidgetOutput {
        primitives,
        payloads,
        clips: Vec::new(),
        hit,
        a11y,
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headered_items_control_stable_shape() {
        let desc = HeaderedItemsControlDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 96.0));
        let base = emit_headered_items_control(1, &desc, ControlState::default())
            .primitives
            .len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(
                emit_headered_items_control(1, &desc, st).primitives.len(),
                base
            );
        }
    }
}
