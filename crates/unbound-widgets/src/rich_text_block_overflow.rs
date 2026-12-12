//! 富文本溢出列容器（`RichTextBlockOverflow`）。
//!
//! 对齐 WinUI 3 `RichTextBlockOverflow`：承接主 `RichTextBlock` 溢出的文本流，
//! 以双列排版方式呈现主列与溢出列，保持 24 态恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部文本列圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const COLUMN_RADIUS: f32 = 4.0;
/// 外框内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 列内水平文字留白（逻辑像素）。
const COLUMN_TEXT_INSET: f32 = 8.0;
/// 列文本字号（对齐 WinUI `Body = 14.0`）。
const COLUMN_FONT_SIZE: f32 = 14.0;

/// 富文本溢出列描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RichTextBlockOverflowDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 主列（左列）文本。
    pub primary_text: String,
    /// 溢出列（右列）文本。
    pub overflow_text: String,
    /// 主列与溢出列之间的水平间距（逻辑像素）。
    pub gap: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl RichTextBlockOverflowDesc {
    /// 创建富文本溢出列描述符。
    #[must_use]
    pub fn new(
        rect: Rect,
        primary_text: impl Into<String>,
        overflow_text: impl Into<String>,
    ) -> Self {
        Self {
            rect,
            primary_text: primary_text.into(),
            overflow_text: overflow_text.into(),
            gap: 8.0,
            z: 100.0,
        }
    }

    /// 设置双列之间的水平间距。
    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算主列与溢出列的布局矩形。
    #[must_use]
    pub fn column_rects(&self) -> (Rect, Rect) {
        let gap = self.gap.max(0.0);
        let inner_x = self.rect.origin.x + PANEL_PADDING;
        let inner_y = self.rect.origin.y + PANEL_PADDING;
        let inner_w = (self.rect.width() - PANEL_PADDING * 2.0).max(0.0);
        let inner_h = (self.rect.height() - PANEL_PADDING * 2.0).max(0.0);
        let col_w = ((inner_w - gap) * 0.5).max(0.0);

        let left = Rect::new(inner_x, inner_y, col_w, inner_h);
        let right = Rect::new(inner_x + col_w + gap, inner_y, col_w, inner_h);
        (left, right)
    }

    /// 构造标准对等展示示例（左列 `"Column 1 flow"`，右列 `"Overflow column"`，间距 `8.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Column 1 flow", "Overflow column").with_gap(8.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射富文本溢出列图元（不含文本字形塑形）。
#[must_use]
pub fn emit_rich_text_block_overflow(
    node: u64,
    desc: &RichTextBlockOverflowDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_rich_text_block_overflow_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射富文本溢出列图元，并通过外部字形塑形回调绘制双列文本。
#[must_use]
pub fn emit_rich_text_block_overflow_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &RichTextBlockOverflowDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let panel_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };

    let col_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let col_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let (left_rect, right_rect) = desc.column_rects();
    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let col_z = base_z.saturating_add(1);
    primitives.push(outlined(
        left_rect,
        COLUMN_RADIUS,
        col_bg,
        col_border,
        1.0,
        0.0,
        col_z,
    ));
    primitives.push(outlined(
        right_rect,
        COLUMN_RADIUS,
        col_bg,
        col_border,
        1.0,
        0.0,
        col_z,
    ));

    let text_z = base_z.saturating_add(2);
    let left_origin = Vec2::new(
        left_rect.origin.x + COLUMN_TEXT_INSET,
        left_rect.origin.y + (left_rect.height() - COLUMN_FONT_SIZE).max(0.0) * 0.5,
    );
    let left_quads = shape(&desc.primary_text, left_origin, COLUMN_FONT_SIZE);
    emit_glyphs(&left_quads, text_color, text_z, &mut primitives, &mut payloads);

    let right_origin = Vec2::new(
        right_rect.origin.x + COLUMN_TEXT_INSET,
        right_rect.origin.y + (right_rect.height() - COLUMN_FONT_SIZE).max(0.0) * 0.5,
    );
    let right_quads = shape(&desc.overflow_text, right_origin, COLUMN_FONT_SIZE);
    emit_glyphs(
        &right_quads,
        text_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        PANEL_RADIUS,
        Token::FOCUS_RING,
        2.0,
        base_z.saturating_add(3),
        state.focused && !disabled,
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Group, "RichTextBlockOverflow", desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::rich_text_block_overflow::{
        emit_rich_text_block_overflow, RichTextBlockOverflowDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn column_rects_split_with_configured_gap() {
        let desc = RichTextBlockOverflowDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 80.0));
        let (left, right) = desc.column_rects();
        assert_eq!(left.width(), right.width());
        assert_eq!(right.origin.x - (left.origin.x + left.width()), 8.0);
        assert_eq!(desc.primary_text, "Column 1 flow");
        assert_eq!(desc.overflow_text, "Overflow column");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = RichTextBlockOverflowDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 80.0));
        let mut counts = Vec::with_capacity(24);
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
                            emit_rich_text_block_overflow(1, &desc, state)
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
