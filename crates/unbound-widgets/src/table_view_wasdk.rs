//! WASDK 实验性可编辑表格视图（`TableViewWasdk`）。
//!
//! 对齐 Windows App SDK 实验性 `TableView`：提供列标题栏、可编辑数据行、
//! 单元格分隔线与当前激活单元格高亮，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 表格外框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const TABLE_RADIUS: f32 = 4.0;
/// 单元格与分隔线直角圆角半径（`0.0`）。
const CELL_RADIUS: f32 = 0.0;
/// 表头行高度（逻辑像素）。
const HEADER_HEIGHT: f32 = 26.0;
/// 文本字号（逻辑像素）。
const CELL_FONT_SIZE: f32 = 12.0;

/// WASDK 实验性可编辑表格视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TableViewWasdkDesc {
    /// 表格外框矩形。
    pub rect: Rect,
    /// 列标题列表。
    pub columns: Vec<String>,
    /// 数据行列表（每行包含与列对应的单元格文本）。
    pub rows: Vec<Vec<String>>,
    /// 当前选中行索引（0-based）。
    pub selected_row: usize,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl TableViewWasdkDesc {
    /// 创建 WASDK 实验性可编辑表格视图描述符。
    #[must_use]
    pub fn new(rect: Rect, columns: Vec<String>, rows: Vec<Vec<String>>) -> Self {
        Self {
            rect,
            columns,
            rows,
            selected_row: 0,
            z: 100.0,
        }
    }

    /// 设置当前选中行索引。
    #[must_use]
    pub fn with_selected_row(mut self, selected_row: usize) -> Self {
        self.selected_row = selected_row;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（3 列 × 3 行可编辑表格）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec!["Key".to_owned(), "Value".to_owned(), "Status".to_owned()],
            vec![
                vec!["Alpha".to_owned(), "120".to_owned(), "Ready".to_owned()],
                vec!["Beta".to_owned(), "245".to_owned(), "Active".to_owned()],
                vec!["Gamma".to_owned(), "89".to_owned(), "Idle".to_owned()],
            ],
        )
        .with_selected_row(0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射 WASDK 实验性可编辑表格视图图元（不含文本字形塑形）。
#[must_use]
pub fn emit_table_view_wasdk(
    node: u64,
    desc: &TableViewWasdkDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_table_view_wasdk_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射 WASDK 实验性可编辑表格视图图元，并通过外部字形塑形回调绘制表头与单元格文本。
#[must_use]
pub fn emit_table_view_wasdk_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TableViewWasdkDesc,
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
    let header_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let text_primary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let text_secondary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let col_count = desc.columns.len().max(1);
    let row_count = desc.rows.len();
    let mut primitives = Vec::with_capacity(4 + row_count * 2 + col_count);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        TABLE_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + 1.0;
    let inner_y = desc.rect.origin.y + 1.0;
    let inner_w = (desc.rect.width() - 2.0).max(0.0);
    let inner_h = (desc.rect.height() - 2.0).max(0.0);
    let header_h = HEADER_HEIGHT.min(inner_h);
    let col_w = inner_w / col_count as f32;
    let layer_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    // 表头背景与底部分隔线。
    primitives.push(surface(
        Rect::new(inner_x, inner_y, inner_w, header_h),
        CELL_RADIUS,
        header_bg,
        layer_z,
    ));
    primitives.push(surface(
        Rect::new(inner_x, inner_y + header_h, inner_w, 1.0),
        CELL_RADIUS,
        divider_color,
        layer_z,
    ));

    for (col_idx, header) in desc.columns.iter().enumerate() {
        let cell_x = inner_x + col_idx as f32 * col_w;
        if col_idx > 0 {
            primitives.push(surface(
                Rect::new(cell_x, inner_y, 1.0, inner_h),
                CELL_RADIUS,
                divider_color,
                layer_z,
            ));
        }
        let origin = Vec2::new(
            cell_x + 8.0,
            inner_y + (header_h - CELL_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(header, origin, CELL_FONT_SIZE);
        emit_glyphs(
            &quads,
            text_secondary,
            text_z,
            &mut primitives,
            &mut payloads,
        );
    }

    let body_y = inner_y + header_h + 1.0;
    let body_h = (inner_h - header_h - 1.0).max(0.0);
    let row_h = if row_count > 0 {
        body_h / row_count as f32
    } else {
        0.0
    };
    let active_row = if row_count > 0 {
        desc.selected_row.min(row_count - 1)
    } else {
        0
    };

    for (row_idx, row) in desc.rows.iter().enumerate() {
        let ry = body_y + row_idx as f32 * row_h;
        let is_selected = row_idx == active_row;
        let row_bg = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if is_selected {
            Token::PRIMARY_SOFT
        } else if pressed {
            Token::PRESSED
        } else if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CARD_BG
        };
        primitives.push(surface(
            Rect::new(inner_x, ry, inner_w, row_h),
            CELL_RADIUS,
            row_bg,
            layer_z,
        ));
        if row_idx > 0 {
            primitives.push(surface(
                Rect::new(inner_x, ry, inner_w, 1.0),
                CELL_RADIUS,
                divider_color,
                layer_z,
            ));
        }
        for (col_idx, cell) in row.iter().take(col_count).enumerate() {
            let cx = inner_x + col_idx as f32 * col_w;
            let origin = Vec2::new(
                cx + 8.0,
                ry + (row_h - CELL_FONT_SIZE).max(0.0) * 0.5,
            );
            let quads = shape(cell, origin, CELL_FONT_SIZE);
            emit_glyphs(&quads, text_primary, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, TABLE_RADIUS));

    let mut table_a11y = A11yNode::new(Role::Table, "Table view", desc.rect)
        .disabled(disabled)
        .with_focusable(!disabled)
        .with_size_of_set(desc.rows.len());
    let mut sub_a11y = Vec::new();
    if !disabled {
        for (col_idx, title) in desc.columns.iter().take(col_count).enumerate() {
            let cx = inner_x + col_idx as f32 * col_w;
            let header_r = Rect::new(cx, inner_y, col_w, header_h);
            let h_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5400 + col_idx as u64);
            let h_label = if title.trim().is_empty() {
                format!("Column {}", col_idx + 1)
            } else {
                title.clone()
            };
            sub_a11y.push((
                h_key,
                A11yNode::new(Role::ColumnHeader, h_label, header_r)
                    .with_position_in_set(col_idx + 1, col_count),
            ));
        }
        let total_rows = desc.rows.len();
        for (row_idx, row) in desc.rows.iter().enumerate() {
            let ry = body_y + row_idx as f32 * row_h;
            let row_r = Rect::new(inner_x, ry, inner_w, row_h);
            let row_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5500 + row_idx as u64);
            if row_idx == 0 {
                table_a11y = table_a11y.with_active_descendant(row_key);
            }
            let row_label = row
                .iter()
                .map(String::as_str)
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map_or_else(|| format!("Row {}", row_idx + 1), str::to_owned);
            sub_a11y.push((
                row_key,
                A11yNode::new(Role::Row, row_label, row_r)
                    .clickable()
                    .with_position_in_set(row_idx + 1, total_rows),
            ));
        }
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [TABLE_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(table_a11y),
        sub_a11y: sub_a11y.into(),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::table_view_wasdk::{emit_table_view_wasdk, TableViewWasdkDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_three_columns_and_three_rows() {
        let desc = TableViewWasdkDesc::default_parity(Rect::new(0.0, 0.0, 280.0, 132.0));
        assert_eq!(desc.columns.len(), 3);
        assert_eq!(desc.rows.len(), 3);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TableViewWasdkDesc::default_parity(Rect::new(0.0, 0.0, 280.0, 132.0));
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
                        counts.push(emit_table_view_wasdk(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
