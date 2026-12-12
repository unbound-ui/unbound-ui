//! 等距网格布局面板（`UniformGrid`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `UniformGrid`：按统一行高与列宽排列子项，
//! 支持显式 `rows` / `columns`、`first_column` 偏移以及行列间距求解。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 单元格圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CELL_RADIUS: f32 = 4.0;
/// 单元格文本字号。
const CELL_FONT_SIZE: f32 = 12.0;

/// 等距网格布局面板的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct UniformGridDesc {
    /// 面板外框矩形。
    pub rect: Rect,
    /// 行数（0 表示按项数与列数自动推导）。
    pub rows: usize,
    /// 列数（0 表示按项数与行数自动推导）。
    pub columns: usize,
    /// 首行起始列偏移。
    pub first_column: usize,
    /// 行间距（逻辑像素）。
    pub row_spacing: f32,
    /// 列间距（逻辑像素）。
    pub col_spacing: f32,
    /// 子项标签列表。
    pub items: Vec<String>,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度。
    pub z: f32,
}

impl UniformGridDesc {
    /// 创建指定外框与子项列表的等距网格描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<String>) -> Self {
        Self {
            rect,
            rows: 0,
            columns: 0,
            first_column: 0,
            row_spacing: 6.0,
            col_spacing: 6.0,
            items,
            label: "UniformGrid".to_owned(),
            z: 710.0,
        }
    }

    /// 设置显式行数与列数（传 0 表示自动推导）。
    #[must_use]
    pub const fn with_grid(mut self, rows: usize, columns: usize) -> Self {
        self.rows = rows;
        self.columns = columns;
        self
    }

    /// 设置首行起始列偏移。
    #[must_use]
    pub const fn with_first_column(mut self, first_column: usize) -> Self {
        self.first_column = first_column;
        self
    }

    /// 设置行列间距。
    #[must_use]
    pub const fn with_spacing(mut self, row_spacing: f32, col_spacing: f32) -> Self {
        self.row_spacing = row_spacing;
        self.col_spacing = col_spacing;
        self
    }

    /// 与 WinUI 3 WCT `UniformGrid` 1:1 像素对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                "A".to_owned(),
                "B".to_owned(),
                "C".to_owned(),
                "D".to_owned(),
            ],
        )
        .with_grid(2, 2)
        .with_spacing(6.0, 6.0)
    }
}

/// 推导等距网格的有效行列数 `(rows, cols)`。
#[must_use]
pub fn resolve_uniform_grid_dimensions(
    item_count: usize,
    rows: usize,
    columns: usize,
    first_column: usize,
) -> (usize, usize) {
    let total = item_count + first_column;
    if total == 0 {
        return (rows.max(1), columns.max(1));
    }
    match (rows, columns) {
        (0, 0) => {
            let side = (total as f32).sqrt().ceil() as usize;
            let cols = side.max(1);
            let r = total.div_ceil(cols).max(1);
            (r, cols)
        }
        (r, 0) => (r, total.div_ceil(r).max(1)),
        (0, c) => (total.div_ceil(c).max(1), c),
        (r, c) => (r, c),
    }
}

/// 纯数学求解每个子项在等距网格中的布局矩形。
#[must_use]
pub fn solve_uniform_grid_cells(desc: &UniformGridDesc) -> Vec<Rect> {
    let (rows, cols) = resolve_uniform_grid_dimensions(
        desc.items.len(),
        desc.rows,
        desc.columns,
        desc.first_column,
    );
    let r_gap = desc.row_spacing.max(0.0);
    let c_gap = desc.col_spacing.max(0.0);
    let cell_w = ((desc.rect.width() - c_gap * cols.saturating_sub(1) as f32) / cols as f32)
        .max(0.0);
    let cell_h = ((desc.rect.height() - r_gap * rows.saturating_sub(1) as f32) / rows as f32)
        .max(0.0);

    desc.items
        .iter()
        .enumerate()
        .map(|(idx, _)| {
            let slot = idx + desc.first_column;
            let r = slot / cols;
            let c = slot % cols;
            if r >= rows {
                return Rect::ZERO;
            }
            Rect::new(
                desc.rect.origin.x + c as f32 * (cell_w + c_gap),
                desc.rect.origin.y + r as f32 * (cell_h + r_gap),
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

/// 发射等距网格图元（不含文本字形塑形）。
#[must_use]
pub fn emit_uniform_grid(
    node: u64,
    desc: &UniformGridDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_uniform_grid_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射等距网格图元，并通过外部字形塑形回调绘制单元格标签。
#[must_use]
pub fn emit_uniform_grid_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &UniformGridDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let cell_bg = if disabled {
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
    let cell_border = if disabled {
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

    let rects = solve_uniform_grid_cells(desc);
    let mut primitives = Vec::with_capacity(rects.len() + 1);
    let mut payloads = Vec::new();

    for (item, cell_rect) in desc.items.iter().zip(rects.iter()) {
        primitives.push(outlined(
            *cell_rect,
            CELL_RADIUS,
            cell_bg,
            cell_border,
            1.0,
            0.0,
            base_z.saturating_add(1),
        ));
        if !item.is_empty() && cell_rect.width() > 4.0 && cell_rect.height() > 4.0 {
            let text_w = item.chars().count() as f32 * (CELL_FONT_SIZE * 0.56);
            let tx = cell_rect.origin.x + ((cell_rect.width() - text_w) * 0.5).max(4.0);
            let ty = cell_rect.origin.y + (cell_rect.height() - CELL_FONT_SIZE) * 0.5;
            let quads = shape(item, Vec2::new(tx, ty), CELL_FONT_SIZE);
            emit_glyphs(&quads, text_color, base_z.saturating_add(2), &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CELL_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::Grid, desc.label.clone(), desc.rect)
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
    fn uniform_grid_solves_2x2_cells_symmetrically() {
        let desc = UniformGridDesc::default_parity(Rect::new(0.0, 0.0, 206.0, 86.0));
        let cells = solve_uniform_grid_cells(&desc);
        assert_eq!(cells.len(), 4);
        assert!((cells[0].width() - 100.0).abs() < 0.01);
        assert!((cells[0].height() - 40.0).abs() < 0.01);
        assert!((cells[3].origin.x - 106.0).abs() < 0.01);
        assert!((cells[3].origin.y - 46.0).abs() < 0.01);
    }

    #[test]
    fn uniform_grid_stable_shape_across_states() {
        let desc = UniformGridDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 84.0));
        let base = emit_uniform_grid(1, &desc, ControlState::default()).primitives.len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { phase: PointerPhase::Pressed, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_uniform_grid(1, &desc, st).primitives.len(), base);
        }
    }
}
