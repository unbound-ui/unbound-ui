//! 非选择列表容器（`ItemsControl`）。
//!
//! 对齐 WinUI 3 `ItemsControl`：以简洁的圆角卡片容器承载一组不可选条目行，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CONTAINER_RADIUS: f32 = 4.0;
/// 列表行内圆角半径（对齐直角行条 `0.0`）。
const ROW_RADIUS: f32 = 0.0;
/// 容器内边距（逻辑像素）。
const CONTAINER_PADDING: f32 = 4.0;
/// 条目文本水平缩进（逻辑像素）。
const ROW_TEXT_INSET: f32 = 10.0;
/// 条目文本字号（逻辑像素）。
const ITEM_FONT_SIZE: f32 = 14.0;
/// 默认单行高度（逻辑像素）。
const DEFAULT_ROW_HEIGHT: f32 = 30.0;

/// 非选择列表容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ItemsControlDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 条目文本列表。
    pub items: Vec<String>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ItemsControlDesc {
    /// 创建非选择列表容器描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<String>) -> Self {
        Self {
            rect,
            items,
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（3 行不可选条目）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                "Item 1".to_owned(),
                "Item 2".to_owned(),
                "Item 3".to_owned(),
            ],
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射非选择列表容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_items_control(
    node: u64,
    desc: &ItemsControlDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_items_control_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射非选择列表容器图元，并通过外部字形塑形回调绘制条目文本。
#[must_use]
pub fn emit_items_control_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ItemsControlDesc,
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
    let row_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let item_count = desc.items.len();
    let divider_count = item_count.saturating_sub(1);
    let mut primitives = Vec::with_capacity(2 + item_count + divider_count);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CONTAINER_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + CONTAINER_PADDING;
    let inner_y = desc.rect.origin.y + CONTAINER_PADDING;
    let inner_w = (desc.rect.width() - CONTAINER_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - CONTAINER_PADDING * 2.0).max(0.0);
    let row_h = if item_count > 0 && inner_h > 0.0 {
        (inner_h / item_count as f32).min(DEFAULT_ROW_HEIGHT)
    } else {
        DEFAULT_ROW_HEIGHT
    };

    let row_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (index, label) in desc.items.iter().enumerate() {
        let row_y = inner_y + index as f32 * row_h;
        let row_rect = Rect::new(inner_x, row_y, inner_w, row_h);
        primitives.push(surface(row_rect, ROW_RADIUS, row_bg, row_z));

        if index > 0 {
            let div_rect = Rect::new(inner_x, row_y, inner_w, 1.0);
            primitives.push(surface(div_rect, ROW_RADIUS, divider_color, row_z));
        }

        let origin = Vec2::new(
            inner_x + ROW_TEXT_INSET,
            row_y + (row_h - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, ITEM_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    primitives.push(focus_ring(
        desc.rect,
        CONTAINER_RADIUS,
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
                    radii: [CONTAINER_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::List, "ItemsControl", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::items_control::{emit_items_control, ItemsControlDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_three_items() {
        let desc = ItemsControlDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 108.0));
        assert_eq!(desc.items, vec!["Item 1", "Item 2", "Item 3"]);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ItemsControlDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 108.0));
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
                        counts.push(emit_items_control(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
