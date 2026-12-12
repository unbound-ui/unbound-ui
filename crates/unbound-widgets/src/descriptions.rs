//! 描述列表（Descriptions）：结构化多列只读键值对列表。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, WidgetOutput};

/// 描述行默认高度。对齐 WinUI `TableViewRowMinHeightMedium = 32`。
pub const DESCRIPTION_ROW_HEIGHT: f32 = 32.0;

/// 单条描述项。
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

/// 描述展示列表描述符。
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
            radius: 4.0, // ControlCornerRadius = 4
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

/// 描述列表状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DescriptionsState;

impl DescriptionsState {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

/// 发射描述列表块的图元与命中区域。
#[must_use]
pub fn emit_descriptions(
    node: u64,
    desc: &DescriptionsDesc,
    state: &DescriptionsState,
    control: ControlState,
) -> WidgetOutput {
    emit_descriptions_with_glyphs(node, desc, state, control, &[])
}

/// 发射带文本字形的描述列表块图元与命中区域。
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

    // 1. 外层背景
    out.primitives.push(surface(
        rect,
        desc.radius,
        Token::CARD_BG, // CardBackgroundFillColorDefault
        z,
    ));

    // 2. 按实际条目数与列数动态绘制行分隔线（严格限制在容器高度内，绝不越界）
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
            Token::DIVIDER, // DividerStrokeColorDefault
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

    // 3. 外层边框
    out.primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        if control.focused {
            Token::FOCUS_RING
        } else {
            Token::CARD_BORDER // CardStrokeColorDefault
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
