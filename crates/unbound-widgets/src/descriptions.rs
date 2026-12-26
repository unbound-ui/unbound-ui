
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, WidgetOutput};

pub const DESCRIPTION_ROW_HEIGHT: f32 = 32.0;

#[derive(Clone, Debug, PartialEq)]
pub struct DescriptionItem {
    pub label: String,
    pub value: String,
}

impl DescriptionItem {
    #[must_use]
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DescriptionsDesc {
    pub rect: Rect,
    pub title: String,
    pub items: Vec<DescriptionItem>,
    pub columns: usize,
    pub radius: f32,
}

impl DescriptionsDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            items: Vec::new(),
            columns: 2,
            radius: 4.0,
        }
    }

    #[must_use]
    pub fn title(title: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, title)
    }

    #[must_use]
    pub fn columns(mut self, cols: usize) -> Self {
        self.columns = cols.max(1);
        self
    }

    #[must_use]
    pub fn item(mut self, label: impl Into<String>, value: impl Into<String>) -> Self {
        self.items.push(DescriptionItem::new(label, value));
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DescriptionsState;

impl DescriptionsState {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

#[must_use]
pub fn emit_descriptions(
    node: u64,
    desc: &DescriptionsDesc,
    state: &DescriptionsState,
    control: ControlState,
) -> WidgetOutput {
    emit_descriptions_with_glyphs(node, desc, state, control, &[])
}

#[must_use]
pub fn emit_descriptions_with_glyphs(
    node: u64,
    desc: &DescriptionsDesc,
    _state: &DescriptionsState,
    control: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    let z = 700u16;

    out.primitives.push(surface(
        rect,
        desc.radius,
        Token::CARD_BG,
        z,
    ));

    let cols = desc.columns.max(1);
    let data_rows = desc.items.len().div_ceil(cols).max(1);
    let max_visible_rows = ((rect.height() / DESCRIPTION_ROW_HEIGHT).floor() as usize).max(1);
    let visible_dividers = data_rows.min(max_visible_rows.saturating_sub(1));
    let row_h = DESCRIPTION_ROW_HEIGHT.min(rect.height().max(1.0));
    for r_idx in 0..visible_dividers {
        let y = rect.origin.y + (r_idx + 1) as f32 * row_h;
        if y >= rect.max().y - 1.0 {
            break;
        }
        let line_rect = Rect::new(rect.origin.x, y, rect.width(), 1.0);
        out.primitives.push(surface(
            line_rect,
            0.0,
            Token::DIVIDER,
            z + 1,
        ));
    }

    if !label_glyphs.is_empty() {
        emit_glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            z + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    out.primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        if control.focused {
            Token::FOCUS_RING
        } else {
            Token::CARD_BORDER
        },
        1.0,
        0.0,
        z + 4,
    ));

    out.hit = (!control.disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [desc.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    out.a11y = Some(
        A11yNode::new(Role::DescriptionList, desc.title.clone(), rect).disabled(control.disabled),
    );
    out
}
