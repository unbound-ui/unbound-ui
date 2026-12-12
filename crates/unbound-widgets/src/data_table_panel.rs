//! 卡片网格数据表（`DataTablePanel`）。
//!
//! 对齐 WCT Labs `DataTable`：提供按列权重分配宽度的表头行、分隔线与数据行单元格，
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

/// 表格外框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const TABLE_RADIUS: f32 = 4.0;
/// 内部行与分隔线直角圆角半径（`0.0`）。
const CELL_RADIUS: f32 = 0.0;
/// 表头行高度（逻辑像素）。
const HEADER_HEIGHT: f32 = 26.0;
/// 单元格字号（逻辑像素）。
const CELL_FONT_SIZE: f32 = 12.0;

/// 数据表列定义。
#[derive(Clone, Debug, PartialEq)]
pub struct DataTableColumn {
    /// 列标题文本。
    pub header: String,
    /// 列宽权重（大于 0）。
    pub width_weight: f32,
}

impl DataTableColumn {
    /// 创建一个数据表列定义。
    #[must_use]
    pub fn new(header: impl Into<String>, width_weight: f32) -> Self {
        Self {
            header: header.into(),
            width_weight: width_weight.max(0.1),
        }
    }
}

/// 卡片网格数据表的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct DataTablePanelDesc {
    /// 表格外框矩形。
    pub rect: Rect,
    /// 列定义列表。
    pub columns: Vec<DataTableColumn>,
    /// 数据行列表。
    pub rows: Vec<Vec<String>>,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl DataTablePanelDesc {
    /// 创建指定外框、列定义与数据行的数据表描述符。
    #[must_use]
    pub fn new(rect: Rect, columns: Vec<DataTableColumn>, rows: Vec<Vec<String>>) -> Self {
        Self {
            rect,
            columns,
            rows,
            label: "DataTablePanel".to_owned(),
            z: 710.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 求解每列的 `(origin_x, width)` 水平布局区间。
    #[must_use]
    pub fn column_spans(&self) -> Vec<(f32, f32)> {
        if self.columns.is_empty() {
            return Vec::new();
        }
        let inner_x = self.rect.origin.x + 1.0;
        let inner_w = (self.rect.width() - 2.0).max(0.0);
        let total_weight: f32 = self
            .columns
            .iter()
            .map(|col| col.width_weight.max(0.1))
            .sum();
        let mut cursor = inner_x;
        let mut out = Vec::with_capacity(self.columns.len());
        for col in &self.columns {
            let w = inner_w * (col.width_weight.max(0.1) / total_weight);
            out.push((cursor, w));
            cursor += w;
        }
        out
    }

    /// 与 WCT Labs `DataTable` 对齐的默认样例描述符（2 列 × 2 行）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                DataTableColumn::new("Name", 1.0),
                DataTableColumn::new("Role", 1.0),
            ],
            vec![
                vec!["Alice".to_owned(), "Admin".to_owned()],
                vec!["Bob".to_owned(), "Editor".to_owned()],
            ],
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射卡片网格数据表图元（不含文本字形塑形）。
#[must_use]
pub fn emit_data_table_panel(
    node: u64,
    desc: &DataTablePanelDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_data_table_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射卡片网格数据表图元，并通过外部字形塑形回调绘制表头与数据单元格文本。
#[must_use]
pub fn emit_data_table_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &DataTablePanelDesc,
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

    let spans = desc.column_spans();
    let row_count = desc.rows.len();
    let mut primitives = Vec::with_capacity(4 + spans.len() + row_count * 2);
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
    let layer_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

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

    for (idx, (col, &(col_x, _))) in desc.columns.iter().zip(spans.iter()).enumerate() {
        if idx > 0 {
            primitives.push(surface(
                Rect::new(col_x, inner_y, 1.0, inner_h),
                CELL_RADIUS,
                divider_color,
                layer_z,
            ));
        }
        let origin = Vec2::new(
            col_x + 8.0,
            inner_y + (header_h - CELL_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&col.header, origin, CELL_FONT_SIZE);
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

    for (row_idx, row) in desc.rows.iter().enumerate() {
        let ry = body_y + row_idx as f32 * row_h;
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
        for (cell, &(col_x, _)) in row.iter().zip(spans.iter()) {
            let origin = Vec2::new(col_x + 8.0, ry + (row_h - CELL_FONT_SIZE).max(0.0) * 0.5);
            let quads = shape(cell, origin, CELL_FONT_SIZE);
            emit_glyphs(&quads, text_primary, text_z, &mut primitives, &mut payloads);
        }
    }

    primitives.push(focus_ring(
        desc.rect,
        TABLE_RADIUS,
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
                    radii: [TABLE_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Table, desc.label.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::data_table_panel::{emit_data_table_panel, DataTablePanelDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_splits_two_equal_columns() {
        let desc = DataTablePanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 88.0));
        let spans = desc.column_spans();
        assert_eq!(spans.len(), 2);
        assert_eq!(desc.rows.len(), 2);
        assert!((spans[0].1 - spans[1].1).abs() < 0.01);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = DataTablePanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 88.0));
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
                        counts.push(emit_data_table_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
