//! 流式换行布局（`WrapLayout`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `WrapLayout`：按固定芯片尺寸从左向右排列子项，
//! 超出容器宽度时自动折行，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 子项芯片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ITEM_RADIUS: f32 = 4.0;
/// 芯片文本字号（逻辑像素）。
const ITEM_FONT_SIZE: f32 = 12.0;

/// 流式换行布局的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct WrapLayoutDesc {
    /// 布局容器外框矩形。
    pub rect: Rect,
    /// 水平间距（逻辑像素）。
    pub horizontal_spacing: f32,
    /// 垂直行间距（逻辑像素）。
    pub vertical_spacing: f32,
    /// 单个芯片卡片宽度（逻辑像素）。
    pub item_width: f32,
    /// 单个芯片卡片高度（逻辑像素）。
    pub item_height: f32,
    /// 子项标签列表。
    pub items: Vec<String>,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl WrapLayoutDesc {
    /// 创建指定外框与子项列表的流式换行布局描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<String>) -> Self {
        Self {
            rect,
            horizontal_spacing: 6.0,
            vertical_spacing: 6.0,
            item_width: 60.0,
            item_height: 28.0,
            items,
            label: "WrapLayout".to_owned(),
            z: 710.0,
        }
    }

    /// 设置水平与垂直间距。
    #[must_use]
    pub const fn with_spacing(mut self, horizontal: f32, vertical: f32) -> Self {
        self.horizontal_spacing = horizontal;
        self.vertical_spacing = vertical;
        self
    }

    /// 设置单个芯片卡片尺寸。
    #[must_use]
    pub const fn with_item_size(mut self, width: f32, height: f32) -> Self {
        self.item_width = width;
        self.item_height = height;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 WinUI 3 WCT `WrapLayout` 对齐的默认样例描述符（4 张 `60x28` 芯片卡片）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                "One".to_owned(),
                "Two".to_owned(),
                "Three".to_owned(),
                "Four".to_owned(),
            ],
        )
        .with_spacing(6.0, 6.0)
        .with_item_size(60.0, 28.0)
    }
}

/// 纯数学求解流式换行布局中每个子项的矩形位置。
#[must_use]
pub fn solve_wrap_layout_items(desc: &WrapLayoutDesc) -> Vec<Rect> {
    let h_gap = desc.horizontal_spacing.max(0.0);
    let v_gap = desc.vertical_spacing.max(0.0);
    let item_w = desc.item_width.max(0.0);
    let item_h = desc.item_height.max(0.0);
    let max_w = desc.rect.width().max(0.0);

    let mut out = Vec::with_capacity(desc.items.len());
    let mut cursor_x = 0.0_f32;
    let mut cursor_y = 0.0_f32;

    for _ in &desc.items {
        if cursor_x > 0.0 && cursor_x + item_w > max_w {
            cursor_x = 0.0;
            cursor_y += item_h + v_gap;
        }
        out.push(Rect::new(
            desc.rect.origin.x + cursor_x,
            desc.rect.origin.y + cursor_y,
            item_w,
            item_h,
        ));
        cursor_x += item_w + h_gap;
    }

    out
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射流式换行布局图元（不含文本字形塑形）。
#[must_use]
pub fn emit_wrap_layout(node: u64, desc: &WrapLayoutDesc, state: ControlState) -> WidgetOutput {
    emit_wrap_layout_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射流式换行布局图元，并通过外部字形塑形回调绘制各芯片卡片标签。
#[must_use]
pub fn emit_wrap_layout_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &WrapLayoutDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let card_bg = if disabled {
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
    let card_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let item_rects = solve_wrap_layout_items(desc);
    let mut primitives = Vec::with_capacity(item_rects.len() + 1);
    let mut payloads = Vec::new();
    let text_z = base_z.saturating_add(1);

    for (label, rect) in desc.items.iter().zip(item_rects.iter()) {
        primitives.push(outlined(
            *rect,
            ITEM_RADIUS,
            card_bg,
            card_border,
            1.0,
            0.0,
            base_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 8.0,
            rect.origin.y + (rect.height() - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, ITEM_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    primitives.push(focus_ring(
        desc.rect,
        ITEM_RADIUS,
        Token::FOCUS_RING,
        2.0,
        base_z.saturating_add(4),
        state.focused && !disabled,
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [ITEM_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, desc.label.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::wrap_layout::{emit_wrap_layout, solve_wrap_layout_items, WrapLayoutDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_wraps_fourth_chip_to_second_row() {
        let desc = WrapLayoutDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 76.0));
        let rects = solve_wrap_layout_items(&desc);
        assert_eq!(rects.len(), 4);
        assert_eq!(rects[0].origin.x, 0.0);
        assert_eq!(rects[0].origin.y, 0.0);
        assert_eq!(rects[1].origin.x, 66.0);
        assert_eq!(rects[2].origin.x, 132.0);
        assert_eq!(rects[3].origin.x, 0.0);
        assert_eq!(rects[3].origin.y, 34.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = WrapLayoutDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 76.0));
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
                        counts.push(emit_wrap_layout(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
