//! 虚拟化等距单元格网格布局（`UniformGridLayout`）。
//!
//! 对齐 WinUI 3 `UniformGridLayout`：依据最小项宽高与最小行列间距求解等距网格，
//! 使所有单元格共享一致尺寸，并在 24 态下维持恒定图元数。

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
/// 单元格圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CELL_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 4.0;
/// 单元格标签字号（逻辑像素）。
const CELL_FONT_SIZE: f32 = 12.0;

/// 等距单元格网格布局描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct UniformGridLayoutDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 网格子项标签列表。
    pub items: Vec<String>,
    /// 单个单元格的最小宽度（逻辑像素）。
    pub min_item_width: f32,
    /// 单个单元格的最小高度（逻辑像素）。
    pub min_item_height: f32,
    /// 最小行间距（逻辑像素）。
    pub min_row_spacing: f32,
    /// 最小列间距（逻辑像素）。
    pub min_column_spacing: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl UniformGridLayoutDesc {
    /// 创建等距单元格网格布局描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            items: Vec::new(),
            min_item_width: 60.0,
            min_item_height: 36.0,
            min_row_spacing: 6.0,
            min_column_spacing: 6.0,
            z: 100.0,
        }
    }

    /// 设置子项标签列表。
    #[must_use]
    pub fn with_items(mut self, items: Vec<String>) -> Self {
        self.items = items;
        self
    }

    /// 设置单元格最小宽度与最小高度。
    #[must_use]
    pub fn with_min_item_size(mut self, width: f32, height: f32) -> Self {
        self.min_item_width = width.max(1.0);
        self.min_item_height = height.max(1.0);
        self
    }

    /// 设置最小行间距与最小列间距。
    #[must_use]
    pub fn with_spacing(mut self, row_spacing: f32, column_spacing: f32) -> Self {
        self.min_row_spacing = row_spacing.max(0.0);
        self.min_column_spacing = column_spacing.max(0.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（适配 `200x84`，4 项 `"1".."4"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
            .with_min_item_size(60.0, 36.0)
            .with_spacing(6.0, 6.0)
            .with_items(vec![
                "1".to_owned(),
                "2".to_owned(),
                "3".to_owned(),
                "4".to_owned(),
            ])
    }
}

/// 纯数学求解等距单元格网格中每个子项的布局矩形。
#[must_use]
pub fn solve_uniform_grid_layout(desc: &UniformGridLayoutDesc) -> Vec<Rect> {
    let count = desc.items.len();
    if count == 0 {
        return Vec::new();
    }

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);

    let min_w = desc.min_item_width.max(1.0);
    let min_h = desc.min_item_height.max(1.0);
    let col_gap = desc.min_column_spacing.max(0.0);
    let row_gap = desc.min_row_spacing.max(0.0);

    let cols = (((inner_w + col_gap) / (min_w + col_gap)).floor() as usize).max(1);
    let rows = count.div_ceil(cols).max(1);

    let total_col_gap = col_gap * cols.saturating_sub(1) as f32;
    let total_row_gap = row_gap * rows.saturating_sub(1) as f32;
    let cell_w = ((inner_w - total_col_gap) / cols as f32).max(0.0);
    let cell_h = if rows > 0 && inner_h > total_row_gap {
        ((inner_h - total_row_gap) / rows as f32).min(min_h)
    } else {
        0.0
    };

    (0..count)
        .map(|idx| {
            let row = idx / cols;
            let col = idx % cols;
            Rect::new(
                inner_x + col as f32 * (cell_w + col_gap),
                inner_y + row as f32 * (cell_h + row_gap),
                cell_w,
                cell_h,
            )
        })
        .collect()
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射等距单元格网格布局图元（不含文本字形塑形）。
#[must_use]
pub fn emit_uniform_grid_layout(
    node: u64,
    desc: &UniformGridLayoutDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_uniform_grid_layout_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射等距单元格网格布局图元，并通过外部字形塑形回调绘制单元格标签。
#[must_use]
pub fn emit_uniform_grid_layout_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &UniformGridLayoutDesc,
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

    let cell_bg = if disabled {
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
    let cell_border = if disabled {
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

    let rects = solve_uniform_grid_layout(desc);
    let mut primitives = Vec::with_capacity(2 + rects.len());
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

    let cell_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (label, rect) in desc.items.iter().zip(rects.iter()) {
        primitives.push(outlined(
            *rect,
            CELL_RADIUS,
            cell_bg,
            cell_border,
            1.0,
            0.0,
            cell_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 8.0,
            rect.origin.y + (rect.height() - CELL_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, CELL_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    primitives.push(focus_ring(
        desc.rect,
        PANEL_RADIUS,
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
                    radii: [PANEL_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, "UniformGridLayout", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::uniform_grid_layout::{
        emit_uniform_grid_layout, solve_uniform_grid_layout, UniformGridLayoutDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn solve_uniform_grid_layout_produces_uniform_cells() {
        let desc = UniformGridLayoutDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 84.0));
        let rects = solve_uniform_grid_layout(&desc);
        assert_eq!(rects.len(), 4);
        assert!(rects.windows(2).all(|w| w[0].width() == w[1].width()));
        assert!(rects.windows(2).all(|w| w[0].height() == w[1].height()));
        assert!(rects[3].origin.y > rects[0].origin.y);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = UniformGridLayoutDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 84.0));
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
                        counts.push(emit_uniform_grid_layout(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
