//! 瀑布流交错布局（`StaggeredLayout`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `StaggeredLayout`：按期望列宽划分等宽列，
//! 依次将不等高卡片落入当前最短列，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 瀑布流卡片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CARD_RADIUS: f32 = 4.0;
/// 卡片文本字号（逻辑像素）。
const CARD_FONT_SIZE: f32 = 12.0;

/// 瀑布流布局中的单个不等高子项。
#[derive(Clone, Debug, PartialEq)]
pub struct StaggeredLayoutItem {
    /// 卡片展示标签。
    pub label: String,
    /// 卡片固有高度（逻辑像素）。
    pub height: f32,
}

impl StaggeredLayoutItem {
    /// 创建一个瀑布流卡片子项。
    #[must_use]
    pub fn new(label: impl Into<String>, height: f32) -> Self {
        Self {
            label: label.into(),
            height: height.max(0.0),
        }
    }
}

/// 瀑布流交错布局的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct StaggeredLayoutDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 期望列宽（逻辑像素，用于推导列数）。
    pub desired_column_width: f32,
    /// 列间距（逻辑像素）。
    pub column_spacing: f32,
    /// 同列卡片垂直间距（逻辑像素）。
    pub row_spacing: f32,
    /// 瀑布流子项列表。
    pub items: Vec<StaggeredLayoutItem>,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl StaggeredLayoutDesc {
    /// 创建指定外框与子项列表的瀑布流布局描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<StaggeredLayoutItem>) -> Self {
        Self {
            rect,
            desired_column_width: 90.0,
            column_spacing: 6.0,
            row_spacing: 6.0,
            items,
            label: "StaggeredLayout".to_owned(),
            z: 710.0,
        }
    }

    /// 设置期望列宽。
    #[must_use]
    pub const fn with_desired_column_width(mut self, width: f32) -> Self {
        self.desired_column_width = width;
        self
    }

    /// 设置列间距与行间距。
    #[must_use]
    pub const fn with_spacing(mut self, column_spacing: f32, row_spacing: f32) -> Self {
        self.column_spacing = column_spacing;
        self.row_spacing = row_spacing;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 WinUI 3 WCT `StaggeredLayout` 对齐的默认样例描述符（4 张不等高卡片）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                StaggeredLayoutItem::new("Card 1", 40.0),
                StaggeredLayoutItem::new("Card 2", 52.0),
                StaggeredLayoutItem::new("Card 3", 44.0),
                StaggeredLayoutItem::new("Card 4", 36.0),
            ],
        )
        .with_desired_column_width(90.0)
        .with_spacing(6.0, 6.0)
    }
}

/// 纯数学求解瀑布流布局中每张卡片的矩形位置。
#[must_use]
pub fn solve_staggered_layout(desc: &StaggeredLayoutDesc) -> Vec<Rect> {
    if desc.items.is_empty() {
        return Vec::new();
    }
    let col_gap = desc.column_spacing.max(0.0);
    let row_gap = desc.row_spacing.max(0.0);
    let total_w = desc.rect.width().max(0.0);
    let desired = desc.desired_column_width.max(1.0);
    let col_count = (((total_w + col_gap) / (desired + col_gap)).floor() as usize).max(1);
    let total_gap = col_gap * col_count.saturating_sub(1) as f32;
    let col_w = ((total_w - total_gap) / col_count as f32).max(0.0);

    let mut col_heights = vec![0.0_f32; col_count];
    let mut out = Vec::with_capacity(desc.items.len());

    for item in &desc.items {
        let mut target_col = 0;
        let mut min_h = col_heights[0];
        for (idx, &h) in col_heights.iter().enumerate().skip(1) {
            if h < min_h {
                min_h = h;
                target_col = idx;
            }
        }

        let x = desc.rect.origin.x + target_col as f32 * (col_w + col_gap);
        let y = desc.rect.origin.y + col_heights[target_col];
        let h = item.height.max(0.0);
        out.push(Rect::new(x, y, col_w, h));
        col_heights[target_col] += h + row_gap;
    }

    out
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射瀑布流布局图元（不含文本字形塑形）。
#[must_use]
pub fn emit_staggered_layout(
    node: u64,
    desc: &StaggeredLayoutDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_staggered_layout_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射瀑布流布局图元，并通过外部字形塑形回调绘制各卡片标签。
#[must_use]
pub fn emit_staggered_layout_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &StaggeredLayoutDesc,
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

    let item_rects = solve_staggered_layout(desc);
    let mut primitives = Vec::with_capacity(item_rects.len() + 1);
    let mut payloads = Vec::new();
    let text_z = base_z.saturating_add(1);

    for (item, rect) in desc.items.iter().zip(item_rects.iter()) {
        primitives.push(outlined(
            *rect,
            CARD_RADIUS,
            card_bg,
            card_border,
            1.0,
            0.0,
            base_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 8.0,
            rect.origin.y + (rect.height() - CARD_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&item.label, origin, CARD_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    primitives.push(focus_ring(
        desc.rect,
        CARD_RADIUS,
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
                    radii: [CARD_RADIUS; 4],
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

    use crate::staggered_layout::{
        emit_staggered_layout, solve_staggered_layout, StaggeredLayoutDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_places_cards_into_shortest_columns() {
        let desc = StaggeredLayoutDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 96.0));
        let rects = solve_staggered_layout(&desc);
        assert_eq!(rects.len(), 4);
        assert_eq!(rects[0].origin.x, 0.0);
        assert_eq!(rects[0].origin.y, 0.0);
        assert_eq!(rects[0].height(), 40.0);
        assert!(rects[1].origin.x > rects[0].origin.x);
        assert_eq!(rects[1].origin.y, 0.0);
        assert_eq!(rects[2].origin.x, rects[0].origin.x);
        assert_eq!(rects[2].origin.y, 46.0);
        assert_eq!(rects[3].origin.x, rects[1].origin.x);
        assert_eq!(rects[3].origin.y, 58.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = StaggeredLayoutDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 96.0));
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
                        counts.push(emit_staggered_layout(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
