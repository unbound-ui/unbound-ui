//! 网格布局面板（`GridPanel`）。
//!
//! 对齐 WinUI 3 `Grid` 面板：支持 `Auto`、`Pixel` 与 `Star` 三种行列轨道尺寸，
//! 支持跨行/跨列单元格（`row_span` / `col_span`）与行列间距求解。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 面板外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 单元格圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CELL_RADIUS: f32 = 4.0;
/// 面板内边距。
const PANEL_PADDING: f32 = 4.0;
/// 单元格文本字号。
const CELL_FONT_SIZE: f32 = 12.0;
/// `Auto` 行轨道默认高度。
const AUTO_ROW_HEIGHT: f32 = 28.0;
/// `Auto` 列轨道默认宽度。
const AUTO_COL_WIDTH: f32 = 56.0;

/// 网格行或列轨道的尺寸模式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridTrack {
    /// 按默认内容尺寸自动分配。
    Auto,
    /// 固定逻辑像素尺寸。
    Pixel(f32),
    /// 按权重分配剩余可用空间。
    Star(f32),
}

/// 网格单元格描述符。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridCell {
    /// 起始行索引（0-based）。
    pub row: usize,
    /// 起始列索引（0-based）。
    pub col: usize,
    /// 跨越的行数（最小为 1）。
    pub row_span: usize,
    /// 跨越的列数（最小为 1）。
    pub col_span: usize,
    /// 单元格展示标签。
    pub label: String,
}

impl GridCell {
    /// 创建网格单元格，自动将跨行/跨列数钳制为至少 1。
    #[must_use]
    pub fn new(
        row: usize,
        col: usize,
        row_span: usize,
        col_span: usize,
        label: impl Into<String>,
    ) -> Self {
        Self {
            row,
            col,
            row_span: row_span.max(1),
            col_span: col_span.max(1),
            label: label.into(),
        }
    }
}

/// 网格布局面板的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct GridPanelDesc {
    /// 面板外框矩形。
    pub rect: Rect,
    /// 行轨道定义列表。
    pub rows: Vec<GridTrack>,
    /// 列轨道定义列表。
    pub columns: Vec<GridTrack>,
    /// 行间距（逻辑像素）。
    pub row_spacing: f32,
    /// 列间距（逻辑像素）。
    pub col_spacing: f32,
    /// 网格内的单元格列表。
    pub cells: Vec<GridCell>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl GridPanelDesc {
    /// 创建空的网格布局面板描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            rows: Vec::new(),
            columns: Vec::new(),
            row_spacing: 0.0,
            col_spacing: 0.0,
            cells: Vec::new(),
            z: 100.0,
        }
    }

    /// 设置行轨道定义。
    #[must_use]
    pub fn with_rows(mut self, rows: Vec<GridTrack>) -> Self {
        self.rows = rows;
        self
    }

    /// 设置列轨道定义。
    #[must_use]
    pub fn with_columns(mut self, columns: Vec<GridTrack>) -> Self {
        self.columns = columns;
        self
    }

    /// 设置行间距。
    #[must_use]
    pub fn with_row_spacing(mut self, spacing: f32) -> Self {
        self.row_spacing = spacing.max(0.0);
        self
    }

    /// 设置列间距。
    #[must_use]
    pub fn with_col_spacing(mut self, spacing: f32) -> Self {
        self.col_spacing = spacing.max(0.0);
        self
    }

    /// 同时设置行间距与列间距。
    #[must_use]
    pub fn with_spacing(mut self, row_spacing: f32, col_spacing: f32) -> Self {
        self.row_spacing = row_spacing.max(0.0);
        self.col_spacing = col_spacing.max(0.0);
        self
    }

    /// 替换全部单元格列表。
    #[must_use]
    pub fn with_cells(mut self, cells: Vec<GridCell>) -> Self {
        self.cells = cells;
        self
    }

    /// 追加单个单元格。
    #[must_use]
    pub fn add_cell(mut self, cell: GridCell) -> Self {
        self.cells.push(cell);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（2 行 × 3 列，4 个跨格单元格）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
            .with_rows(vec![GridTrack::Auto, GridTrack::Star(1.0)])
            .with_columns(vec![
                GridTrack::Pixel(48.0),
                GridTrack::Star(1.0),
                GridTrack::Auto,
            ])
            .with_spacing(4.0, 4.0)
            .with_cells(vec![
                GridCell::new(0, 0, 1, 1, "A"),
                GridCell::new(0, 1, 1, 2, "Span 2"),
                GridCell::new(1, 0, 1, 2, "Main"),
                GridCell::new(1, 2, 1, 1, "End"),
            ])
    }
}

/// 求解单轴轨道的起点偏移与长度列表。
fn solve_axis_tracks(
    tracks: &[GridTrack],
    available: f32,
    spacing: f32,
    default_auto: f32,
) -> Vec<(f32, f32)> {
    if tracks.is_empty() {
        return Vec::new();
    }
    let gap = spacing.max(0.0);
    let total_gap = gap * tracks.len().saturating_sub(1) as f32;
    let usable = (available - total_gap).max(0.0);

    let mut fixed_sum = 0.0_f32;
    let mut star_sum = 0.0_f32;
    for track in tracks {
        match *track {
            GridTrack::Auto => fixed_sum += default_auto.max(0.0),
            GridTrack::Pixel(px) => fixed_sum += px.max(0.0),
            GridTrack::Star(weight) => star_sum += weight.max(0.0),
        }
    }

    let fixed_scale = if fixed_sum > usable && fixed_sum > 0.0 {
        usable / fixed_sum
    } else {
        1.0
    };
    let remaining = (usable - fixed_sum * fixed_scale).max(0.0);

    let mut out = Vec::with_capacity(tracks.len());
    let mut cursor = 0.0_f32;
    for track in tracks {
        let len = match *track {
            GridTrack::Auto => default_auto.max(0.0) * fixed_scale,
            GridTrack::Pixel(px) => px.max(0.0) * fixed_scale,
            GridTrack::Star(weight) => {
                if star_sum > 0.0 {
                    remaining * (weight.max(0.0) / star_sum)
                } else {
                    0.0
                }
            }
        };
        out.push((cursor, len));
        cursor += len + gap;
    }
    out
}

/// 纯数学求解网格面板中每个单元格的布局矩形。
#[must_use]
pub fn solve_grid_cells(desc: &GridPanelDesc) -> Vec<Rect> {
    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);

    let row_tracks = solve_axis_tracks(&desc.rows, inner_h, desc.row_spacing, AUTO_ROW_HEIGHT);
    let col_tracks = solve_axis_tracks(&desc.columns, inner_w, desc.col_spacing, AUTO_COL_WIDTH);

    desc.cells
        .iter()
        .map(|cell| {
            if cell.row >= row_tracks.len() || cell.col >= col_tracks.len() {
                return Rect::ZERO;
            }
            let row_end = (cell.row + cell.row_span.max(1))
                .min(row_tracks.len())
                .saturating_sub(1);
            let col_end = (cell.col + cell.col_span.max(1))
                .min(col_tracks.len())
                .saturating_sub(1);

            let (x0, _) = col_tracks[cell.col];
            let (x1, w1) = col_tracks[col_end];
            let (y0, _) = row_tracks[cell.row];
            let (y1, h1) = row_tracks[row_end];

            Rect::new(
                inner_x + x0,
                inner_y + y0,
                (x1 + w1 - x0).max(0.0),
                (y1 + h1 - y0).max(0.0),
            )
        })
        .collect()
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射网格布局面板图元（不含文本字形塑形）。
#[must_use]
pub fn emit_grid_panel(node: u64, desc: &GridPanelDesc, state: ControlState) -> WidgetOutput {
    emit_grid_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射网格布局面板图元，并通过外部字形塑形回调绘制单元格标签。
#[must_use]
pub fn emit_grid_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &GridPanelDesc,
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

    let cell_rects = solve_grid_cells(desc);
    let mut primitives = Vec::with_capacity(2 + cell_rects.len());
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
    for (cell, rect) in desc.cells.iter().zip(cell_rects.iter()) {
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
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - CELL_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&cell.label, origin, CELL_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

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
        a11y: Some(A11yNode::new(Role::Group, "GridPanel", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::grid_panel::{emit_grid_panel, solve_grid_cells, GridPanelDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_solves_four_spanned_cells() {
        let desc = GridPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 120.0));
        let rects = solve_grid_cells(&desc);
        assert_eq!(rects.len(), 4);
        assert_eq!(rects[0].width(), 48.0);
        assert!(rects[1].width() > rects[0].width());
        assert!(rects[1].origin.x > rects[0].origin.x);
        assert!(rects[2].origin.y > rects[0].origin.y);
        assert_eq!(rects[2].origin.x, rects[0].origin.x);
        assert!(rects[3].origin.x > rects[2].origin.x);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = GridPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 120.0));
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
                        counts.push(emit_grid_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
