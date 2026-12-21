//! 可编辑虚拟化数据表格（DataGrid / Spreadsheet），支持单元格选中、多命中区域与行内编辑。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchMatcher, SearchOutcome};
use unbound_theme::Token;

use crate::primitive::{glyphs, instance, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::table::ColumnSpec;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, TextInputOutcome, reduce_text_input,
};
use crate::{ControlState, PointerPhase, WidgetOutput};

const GRID_COLS: usize = 3;
const GRID_ROWS: usize = 3;

/// [`DataGridDesc`] 单元格 `(row, col)` 的确定性子节点键。
#[must_use]
pub const fn cell_node(base: u64, row: usize, col: usize) -> u64 {
    base ^ (((row as u64 + 1) << 16) | (col as u64 + 1))
}

/// [`DataGridDesc`] 的交互状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataGridState {
    /// 当前激活的 `(row, col)` 单元格。
    pub active_cell: (usize, usize),
    /// 当前激活单元格是否处于行内编辑模式。
    pub editing: bool,
    /// 编辑中的草稿单元格文本。
    pub edit_buffer: String,
}

impl DataGridState {
    /// 选中 `(row, col)` 并退出当前编辑状态。
    pub fn select_cell(&mut self, row: usize, col: usize) {
        self.active_cell = (row, col);
        self.editing = false;
    }

    /// 按 `(dr, dc)` 移动激活单元格，并限制在 `0..rows` 与 `0..cols` 内。
    pub fn move_cell(&mut self, dr: isize, dc: isize, rows: usize, cols: usize) {
        if rows == 0 || cols == 0 {
            return;
        }
        let r = (self.active_cell.0 as isize + dr).clamp(0, rows as isize - 1) as usize;
        let c = (self.active_cell.1 as isize + dc).clamp(0, cols as isize - 1) as usize;
        self.active_cell = (r, c);
    }

    /// 以 `initial` 文本开始行内编辑。
    pub fn begin_edit(&mut self, row: usize, col: usize, initial: impl Into<String>) {
        self.active_cell = (row, col);
        self.editing = true;
        self.edit_buffer = initial.into();
    }

    /// 提交行内编辑并返回 `(row, col, value)`。
    pub fn commit_edit(&mut self) -> Option<(usize, usize, String)> {
        if !self.editing {
            return None;
        }
        self.editing = false;
        Some((
            self.active_cell.0,
            self.active_cell.1,
            core::mem::take(&mut self.edit_buffer),
        ))
    }

    /// 使用 [`TextEditState`] 启动单元格行内编辑（支持完整 IME 组合区间与撤销栈）。
    pub fn begin_edit_with_text_state(
        &mut self,
        row: usize,
        col: usize,
        text_state: &mut TextEditState,
        initial: impl Into<String>,
    ) {
        let initial = initial.into();
        self.begin_edit(row, col, initial.clone());
        *text_state = TextEditState::with_text(initial);
    }

    /// 将 [`TextEditState`] 的编辑结果同步回 `edit_buffer` 并提交单元格编辑。
    pub fn commit_edit_with_text_state(
        &mut self,
        text_state: &mut TextEditState,
    ) -> Option<(usize, usize, String)> {
        if !self.editing {
            return None;
        }
        self.edit_buffer = text_state.text().to_owned();
        *text_state = TextEditState::new();
        self.commit_edit()
    }

    /// 使用 [`SearchMatcher`] 跳转到下一个匹配的单元格，返回命中详情。
    pub fn find_next_cell(
        &mut self,
        desc: &DataGridDesc,
        query: &str,
        matcher: &SearchMatcher,
    ) -> Option<DataGridCellMatch> {
        let hits = desc.find_cells(query, matcher);
        if hits.is_empty() {
            return None;
        }
        let next = hits
            .iter()
            .find(|h| (h.row, h.col) > self.active_cell)
            .or_else(|| hits.first())?
            .clone();
        self.select_cell(next.row, next.col);
        Some(next)
    }

    /// 使用 [`SearchMatcher`] 跳转到上一个匹配的单元格，返回命中详情。
    pub fn find_prev_cell(
        &mut self,
        desc: &DataGridDesc,
        query: &str,
        matcher: &SearchMatcher,
    ) -> Option<DataGridCellMatch> {
        let hits = desc.find_cells(query, matcher);
        if hits.is_empty() {
            return None;
        }
        let prev = hits
            .iter()
            .rfind(|h| (h.row, h.col) < self.active_cell)
            .or_else(|| hits.last())?
            .clone();
        self.select_cell(prev.row, prev.col);
        Some(prev)
    }
}

/// 单元格内容检索命中详情。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataGridCellMatch {
    /// 逻辑行索引（已加上 `row_offset`）。
    pub row: usize,
    /// 列索引。
    pub col: usize,
    /// 单元格文本内容。
    pub text: String,
    /// [`SearchMatcher`] 匹配结果（含高亮字符区间）。
    pub outcome: SearchOutcome,
}

/// 收口 `DataGrid` 行内编辑与单元格查找的 [`TextEditState`] 会话适配器。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataGridEditor {
    /// 单元格行内编辑器状态（含 IME 组合态与撤销栈）。
    pub edit: TextEditState,
    /// 单元格查找输入框状态。
    pub find_edit: TextEditState,
}

impl DataGridEditor {
    /// 创建编辑器会话。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 将输入事件路由到当前激活单元格的 [`TextEditState`]，并同步更新 `state.edit_buffer`。
    pub fn reduce_cell_input(
        &mut self,
        desc: &DataGridDesc,
        state: &mut DataGridState,
        event: &TextInputEvent,
    ) -> TextInputOutcome {
        let cell_rect = desc.cell_rect(state.active_cell.0, state.active_cell.1);
        let input_desc = TextInputDesc::new(cell_rect);
        let outcome = reduce_text_input(&input_desc, &mut self.edit, event);
        if outcome.changed {
            state.edit_buffer = self.edit.text().to_owned();
        }
        outcome
    }
}

/// [`DataGrid`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct DataGridDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 当前激活的 `(row, col)` 单元格。
    pub active_cell: (usize, usize),
    /// 是否处于行内编辑状态。
    pub editing: bool,
    /// 可选列定义列表。
    pub columns: Vec<ColumnSpec>,
    /// 可见单元格文本矩阵 `[row][col]`。
    pub cells: Vec<Vec<String>>,
    /// 可见窗口的起始逻辑行索引。
    pub row_offset: usize,
    /// 可选左侧选中指示槽宽度（WinUI `TableView` 网格模式约 17px；默认 `0.0` 沿用等分单元格布局）。
    pub gutter_width: f32,
    /// 可选固定表头行高（与 `row_height` 同时生效时启用 WinUI `TableView` 全网格线排版）。
    pub header_height: Option<f32>,
    /// 可选固定数据行高（WinUI `TableView` 默认约 41px）。
    pub row_height: Option<f32>,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl DataGridDesc {
    /// 使用显式稳定行业务键生成数据网格的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        scroll_y: f32,
        row_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let row_count = self.visible_rows();
        let fallback_keys = if row_keys.len() < row_count {
            crate::layout_transition::stable_layout_row_keys_from_cells("data_grid", &self.cells)
        } else {
            Vec::new()
        };
        let scroll_offset = unbound_math::Vec2::new(0.0, scroll_y);
        let mut items = Vec::with_capacity(row_count);
        for row in 0..row_count {
            let first_cell = self.cell_rect(row, 0);
            let row_rect = Rect::new(
                self.rect.origin.x,
                first_cell.origin.y,
                self.rect.width(),
                first_cell.height(),
            );
            let visible = row_rect.max().y > self.rect.origin.y && row_rect.origin.y < self.rect.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                row_rect,
                self.rect.origin,
                scroll_offset,
            );
            // 严禁回退行视觉下标作为 FLIP 键：无显式键且无单元格内容时跳过不参与 FLIP。
            let Some(key) = row_keys
                .get(row)
                .copied()
                .or_else(|| fallback_keys.get(row).copied())
            else {
                continue;
            };
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 基于稳定单元格内容键生成数据网格的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        scroll_y: f32,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(scroll_y, &[])
    }

    /// 创建数据表格描述符。
    #[must_use]
    pub fn new(rect: Rect, active_cell: (usize, usize), editing: bool) -> Self {
        Self {
            rect,
            active_cell,
            editing,
            columns: Vec::new(),
            cells: Vec::new(),
            row_offset: 0,
            gutter_width: 0.0,
            header_height: None,
            row_height: None,
            label: "Data Grid".to_owned(),
            z: 600,
        }
    }

    /// 附加列定义。
    #[must_use]
    pub fn with_columns(mut self, columns: Vec<ColumnSpec>) -> Self {
        self.columns = columns;
        self
    }

    /// 附加可见单元格文本矩阵。
    #[must_use]
    pub fn with_cells(mut self, cells: Vec<Vec<String>>) -> Self {
        self.cells = cells;
        self
    }

    /// 设置逻辑起始行偏移量。
    #[must_use]
    pub fn with_row_offset(mut self, offset: usize) -> Self {
        self.row_offset = offset;
        self
    }

    /// 可见列数。
    #[must_use]
    pub fn visible_cols(&self) -> usize {
        if self.columns.is_empty() {
            GRID_COLS
        } else {
            self.columns.len()
        }
    }

    /// 使用 [`SearchMatcher`] 在当前单元格矩阵中检索匹配单元格（按行优先顺序）。
    #[must_use]
    pub fn find_cells(&self, query: &str, matcher: &SearchMatcher) -> Vec<DataGridCellMatch> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for (r, row) in self.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if let Some(outcome) = matcher.match_text(cell, query) {
                    hits.push(DataGridCellMatch {
                        row: r + self.row_offset,
                        col: c,
                        text: cell.clone(),
                        outcome,
                    });
                }
            }
        }
        hits
    }

    /// 可见行数。
    #[must_use]
    pub fn visible_rows(&self) -> usize {
        if self.cells.is_empty() {
            GRID_ROWS
        } else {
            self.cells.len()
        }
    }

    /// 是否启用了固定表头与行高的 WinUI 表格网格排版。
    #[must_use]
    fn uses_tabular_metrics(&self) -> bool {
        self.header_height.is_some() || self.row_height.is_some() || self.gutter_width > 0.0
    }

    /// 计算 `(row, col)` 对应的单元格矩形。
    #[must_use]
    pub fn cell_rect(&self, row: usize, col: usize) -> Rect {
        if self.uses_tabular_metrics() {
            let header_h = self.header_height.unwrap_or(32.0);
            let row_h = self.row_height.unwrap_or(41.0);
            let col_x = self.rect.origin.x
                + self.gutter_width
                + self.columns.iter().take(col).map(|c| c.width).sum::<f32>();
            let default_w = ((self.rect.width() - self.gutter_width)
                / self.visible_cols().max(1) as f32)
                .max(16.0);
            let raw_w = self.columns.get(col).map_or(default_w, |c| c.width);
            let max_w = (self.rect.max().x - col_x).max(0.0);
            let w = raw_w.min(max_w);
            let (y, raw_h) = if row == 0 {
                (self.rect.origin.y, header_h)
            } else {
                (
                    self.rect.origin.y + header_h + (row - 1) as f32 * row_h,
                    row_h,
                )
            };
            let max_h = (self.rect.max().y - y).max(0.0);
            return Rect::new(col_x, y, w, raw_h.min(max_h));
        }

        let cols = self.visible_cols().max(1);
        let rows = self.visible_rows().max(1);
        let pad = 4.0;
        let cw = ((self.rect.width() - pad * 2.0) / cols as f32).max(16.0);
        let ch = ((self.rect.height() - pad * 2.0) / rows as f32).max(14.0);
        Rect::new(
            self.rect.origin.x + pad + col as f32 * cw,
            self.rect.origin.y + pad + row as f32 * ch,
            (cw - 1.0).max(8.0), // 1px 网格线
            (ch - 1.0).max(8.0),
        )
    }
}

/// 实心线段图元。
fn grid_line(rect: Rect, color: Token, z: u16) -> GpuPrimitiveInstance {
    instance(
        rect,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    )
}

/// 发射固定形状的数据表格，包含逐单元格子命中区域与无障碍节点。
#[must_use]
pub fn emit_data_grid(
    node: u64,
    desc: &DataGridDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let rows = desc.visible_rows();
    let cols = desc.visible_cols();
    let mut primitives = Vec::with_capacity(4 + rows * cols + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;

    if desc.uses_tabular_metrics() {
        let header_h = desc.header_height.unwrap_or(32.0);
        let row_h = desc.row_height.unwrap_or(41.0);
        // 外框 1px 细描边，底色透明以透出窗口画布。
        primitives.push(outlined(
            desc.rect,
            0.0,
            Token::NONE,
            if hovered || state.focused {
                Token::FOCUS_RING
            } else {
                Token::CONTROL_STROKE
            },
            1.0,
            0.0,
            desc.z,
        ));
        // 表头背景条（SubtleFillColorSecondary）。
        primitives.push(surface(
            Rect::new(
                desc.rect.origin.x + 1.0,
                desc.rect.origin.y + 1.0,
                (desc.rect.width() - 2.0).max(0.0),
                (header_h - 1.0).max(0.0),
            ),
            0.0,
            Token::HOVER,
            desc.z,
        ));
        // 水平网格线（表头底线 + 各数据行底线）。
        primitives.push(grid_line(
            Rect::new(
                desc.rect.origin.x + 1.0,
                desc.rect.origin.y + header_h,
                (desc.rect.width() - 2.0).max(0.0),
                1.0,
            ),
            Token::DIVIDER,
            desc.z + 1,
        ));
        for r in 1..rows {
            let line_y = desc.rect.origin.y + header_h + r as f32 * row_h;
            if line_y < desc.rect.max().y - 1.0 {
                primitives.push(grid_line(
                    Rect::new(
                        desc.rect.origin.x + 1.0,
                        line_y,
                        (desc.rect.width() - 2.0).max(0.0),
                        1.0,
                    ),
                    Token::DIVIDER,
                    desc.z + 1,
                ));
            }
        }
        // 垂直网格线（左指示槽分隔线 + 列分隔线，贯穿表头与全部数据行）。
        if desc.gutter_width > 0.0 {
            let gx = desc.rect.origin.x + desc.gutter_width;
            if gx < desc.rect.max().x - 1.0 {
                primitives.push(grid_line(
                    Rect::new(
                        gx,
                        desc.rect.origin.y + 1.0,
                        1.0,
                        (desc.rect.height() - 2.0).max(0.0),
                    ),
                    Token::DIVIDER,
                    desc.z + 1,
                ));
            }
        }
        let mut x = desc.rect.origin.x + desc.gutter_width;
        for c in 0..cols {
            let default_w =
                ((desc.rect.width() - desc.gutter_width) / cols.max(1) as f32).max(16.0);
            let w = desc.columns.get(c).map_or(default_w, |col| col.width);
            x += w;
            if x < desc.rect.max().x - 1.0 {
                primitives.push(grid_line(
                    Rect::new(
                        x,
                        desc.rect.origin.y + 1.0,
                        1.0,
                        (desc.rect.height() - 2.0).max(0.0),
                    ),
                    Token::DIVIDER,
                    desc.z + 1,
                ));
            }
        }
        // 仅在聚焦或行内编辑态高亮激活单元格边框，非聚焦静息态不绘蓝色粗边框。
        if (state.focused || desc.editing) && !state.disabled {
            let (ar, ac) = desc.active_cell;
            if ar >= desc.row_offset {
                let vis_r = ar - desc.row_offset;
                if vis_r < rows && ac < cols {
                    let cell_r = desc.cell_rect(vis_r, ac);
                    primitives.push(outlined(
                        cell_r,
                        0.0,
                        Token::NONE,
                        Token::PRIMARY,
                        if desc.editing { 1.5 } else { 1.0 },
                        0.0,
                        desc.z + 2,
                    ));
                }
            }
        }
    } else {
        primitives.push(outlined(
            desc.rect,
            4.0,            // ControlCornerRadius = 4
            Token::CARD_BG, // CardBackgroundFillColorDefault
            if hovered || state.focused {
                Token::FOCUS_RING
            } else {
                Token::CARD_BORDER // CardStrokeColorDefault
            },
            1.0,
            0.0,
            desc.z,
        ));

        for r in 0..rows {
            for c in 0..cols {
                let cell_r = desc.cell_rect(r, c);
                let is_active = desc.active_cell == (r + desc.row_offset, c);
                let show_active = is_active && (state.focused || desc.editing) && !state.disabled;
                let fill = if show_active || hovered || r == 0 {
                    Token::HOVER
                } else {
                    Token::NONE
                };
                primitives.push(outlined(
                    cell_r,
                    0.0,
                    fill,
                    if show_active {
                        Token::PRIMARY
                    } else {
                        Token::DIVIDER
                    },
                    if show_active && desc.editing {
                        1.5
                    } else {
                        1.0
                    },
                    0.0,
                    desc.z + 1,
                ));
            }
        }
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, if desc.uses_tabular_metrics() {
            0.0
        } else {
            4.0
        }));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let grid_label = if desc.label.trim().is_empty() {
        "Data grid".to_owned()
    } else {
        desc.label.clone()
    };
    let total_cells = rows.saturating_mul(cols);
    let mut a11y = A11yNode::new(Role::Grid, grid_label, desc.rect)
        .disabled(state.disabled)
        .with_focusable(!state.disabled)
        .with_size_of_set(total_cells);
    if !state.disabled && rows > 0 && cols > 0 {
        a11y = a11y.with_active_descendant(cell_node(
            node,
            desc.active_cell.0,
            desc.active_cell.1,
        ));
    }

    let text_input_mode = if !state.disabled && desc.editing {
        let cell_r = desc.cell_rect(
            desc.active_cell.0.saturating_sub(desc.row_offset),
            desc.active_cell.1,
        );
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [
                cell_r.origin.x,
                cell_r.origin.y,
                cell_r.size.x,
                cell_r.size.y,
            ],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        text_input_mode,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }

    if !state.disabled {
        for r in 0..rows {
            for c in 0..cols {
                let cell_r = desc.cell_rect(r, c);
                let logical_r = r + desc.row_offset;
                let cell_key = cell_node(node, logical_r, c);
                let text = desc
                    .cells
                    .get(r)
                    .and_then(|row| row.get(c))
                    .cloned()
                    .unwrap_or_else(|| format!("R{}C{}", logical_r + 1, c + 1));
                let cell_label = if text.trim().is_empty() {
                    format!("Row {} Column {}", logical_r + 1, c + 1)
                } else {
                    text
                };
                let mut cell_a11y = A11yNode::new(Role::Cell, cell_label, cell_r)
                    .clickable()
                    .with_position_in_set(r * cols + c + 1, total_cells);
                cell_a11y.selected = desc.active_cell == (logical_r, c);
                out.with_sub_control(
                    cell_key,
                    HitRegion::new(cell_key, CONTROL_LAYER, u32::from(desc.z) + 1, cell_r)
                        .with_cursor(CursorKind::Pointer),
                    cell_a11y,
                    false,
                );
            }
        }
    }

    out
}

impl crate::skeleton::SkeletonDerivable for DataGridDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let columns = if !self.columns.is_empty() {
            self.columns
                .iter()
                .enumerate()
                .map(|(idx, col)| {
                    let hint = match col.align {
                        crate::table::AlignX::End => crate::skeleton::ColumnSkeletonHint::TextRight,
                        crate::table::AlignX::Start | crate::table::AlignX::Center => {
                            if idx == 0 {
                                crate::skeleton::ColumnSkeletonHint::IconAndLabel
                            } else {
                                crate::skeleton::ColumnSkeletonHint::TextLeft
                            }
                        }
                    };
                    crate::skeleton::SkeletonColumnSpec::new(col.width, hint)
                })
                .collect()
        } else if viewport.width.is_finite() && viewport.width > 0.0 {
            let gutter = if self.gutter_width.is_finite() && self.gutter_width > 0.0 {
                self.gutter_width
            } else {
                0.0
            };
            let usable_w = (viewport.width - gutter).max(0.0);
            let col_w = (usable_w / GRID_COLS as f32).max(1.0);
            (0..GRID_COLS)
                .map(|_| crate::skeleton::SkeletonColumnSpec::text_left(col_w))
                .collect()
        } else {
            Vec::new()
        };
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| self.row_height.unwrap_or(41.0));
        let leading_checkbox_width = if self.gutter_width.is_finite() && self.gutter_width > 0.0 {
            self.gutter_width
        } else {
            0.0
        };
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: self.header_height.unwrap_or(32.0),
            row_height,
            leading_checkbox_width,
            show_header: viewport.show_header.unwrap_or(true),
            gap: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;
    use unbound_text::search::SearchMatcher;

    use crate::data_grid::{DataGridDesc, DataGridEditor, DataGridState};
    use crate::text_input::TextInputEvent;

    #[test]
    fn data_grid_text_edit_state_and_cell_search_work_together() {
        let desc =
            DataGridDesc::new(Rect::new(0.0, 0.0, 300.0, 120.0), (0, 0), false).with_cells(vec![
                vec!["Alpha".into(), "Beta".into()],
                vec!["Gamma".into(), "Delta".into()],
            ]);
        let mut state = DataGridState::default();
        let mut editor = DataGridEditor::new();
        state.begin_edit_with_text_state(0, 1, &mut editor.edit, "Be");
        let outcome =
            editor.reduce_cell_input(&desc, &mut state, &TextInputEvent::Insert("ta2".into()));
        assert!(outcome.changed);
        assert_eq!(state.edit_buffer, "Beta2");

        let committed = state.commit_edit_with_text_state(&mut editor.edit);
        assert_eq!(committed, Some((0, 1, "Beta2".into())));

        let matcher = SearchMatcher::new();
        let hit = state
            .find_next_cell(&desc, "del", &matcher)
            .expect("should find Delta");
        assert_eq!((hit.row, hit.col), (1, 1));
        assert_eq!(state.active_cell, (1, 1));
    }
}
