//! TreeTable：将层级折叠树与多列表格数据结合的树形表格。
//!
//! 补齐列排序回调、列宽拖拽调整（遵守 `min_width` 与 `resizable` 约束）、
//! 键盘方向键展开/折叠（`ArrowRight` / `ArrowLeft` / `ArrowUp` / `ArrowDown`）与无头几何测试。

use accesskit::Role;
use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::search::SearchField;
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::table::{ColumnSpec, SortDir};
use crate::tree_search_filter::{TreeFilterMode, TreeSearchFilter};
use crate::{ControlState, WidgetOutput};

/// 数据行高度。对齐 WinUI `TableViewRowMinHeightMedium = 32`。
pub const TREE_TABLE_ROW_HEIGHT: f32 = 32.0;
/// 表头高度。对齐 WinUI `TableViewHeaderCellPaddingMedium` 的 32px 行。
pub const TREE_TABLE_HEADER_HEIGHT: f32 = 32.0;
/// 表头文本左侧内边距。
pub const TREE_TABLE_HEADER_PAD_LEFT: f32 = 12.0;
/// 表头文本左右总内边距（左 12px + 右 4px）。
pub const TREE_TABLE_HEADER_PAD_X: f32 = 16.0;
/// 单元格文本右侧内边距。
pub const TREE_TABLE_CELL_PAD_RIGHT: f32 = 8.0;

/// 树形表格中带缩进深度的单行。
#[derive(Clone, Debug, PartialEq)]
pub struct TreeTableRow {
    pub id: u64,
    pub depth: usize,
    pub has_children: bool,
    pub cells: Vec<String>,
}

/// 树形表格描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TreeTableDesc {
    pub rect: Rect,
    pub columns: Vec<ColumnSpec>,
    pub rows: Vec<TreeTableRow>,
    pub radius: f32,
}

impl TreeTableDesc {
    /// 生成树形表格的声明式 FLIP 布局过渡快照（直接使用 [`TreeTableRow::id`] 稳定业务键，
    /// 支持展开/折叠、列排序与树搜索过滤平滑过渡，列宽拖拽期间自动抑制）。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &TreeTableState,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let header_h = TREE_TABLE_HEADER_HEIGHT.min(self.rect.height());
        let body = Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + header_h,
            self.rect.width(),
            (self.rect.height() - header_h).max(0.0),
        );
        let row_h = 32.0_f32;
        let mut items = Vec::with_capacity(self.rows.len());
        let mut visible_idx = 0usize;
        for row in &self.rows {
            if state.search_filter.is_active() && !state.search_filter.is_visible(row.id) {
                continue;
            }
            let y = visible_idx as f32 * row_h;
            visible_idx += 1;
            let local_rect = Rect::new(0.0, y, body.width(), row_h);
            let visible = y < body.height();
            let key = crate::layout_transition::stable_layout_item_key_u64("tree_table", row.id);
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: body,
            scroll_offset: unbound_math::Vec2::ZERO,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::new(
                state.active_resize.is_some(),
                0,
            ),
        }
    }

    #[must_use]
    pub fn new(rect: Rect, columns: Vec<ColumnSpec>) -> Self {
        Self {
            rect,
            columns,
            rows: Vec::new(),
            radius: 4.0, // ControlCornerRadius = 4
        }
    }

    #[must_use]
    pub fn columns(columns: Vec<ColumnSpec>) -> Self {
        Self::new(Rect::ZERO, columns)
    }

    #[must_use]
    pub fn with_rows(mut self, rows: Vec<TreeTableRow>) -> Self {
        self.rows = rows;
        self
    }

    /// 结合状态机中的动态列宽计算每个表头单元格的布局矩形。
    #[must_use]
    pub fn header_cell_rects(&self, state: &TreeTableState) -> Vec<Rect> {
        let h = TREE_TABLE_HEADER_HEIGHT.min(self.rect.height());
        let mut rects = Vec::with_capacity(self.columns.len());
        let mut x = self.rect.origin.x;
        for idx in 0..self.columns.len() {
            let w = state.column_width(idx, &self.columns);
            rects.push(Rect::new(x, self.rect.origin.y, w, h));
            x += w;
        }
        rects
    }

    /// 计算表头文本在给定列宽下扣除左右内边距后的最大可用宽度。
    #[must_use]
    pub fn header_text_width(col_width: f32) -> f32 {
        (col_width - TREE_TABLE_HEADER_PAD_X).max(0.0)
    }

    /// 计算单元格文本的左侧缩进（首列包含展开箭头与层级缩进，其余列为固定左侧内边距）。
    #[must_use]
    pub fn cell_text_indent(col_idx: usize, depth: usize) -> f32 {
        if col_idx == 0 {
            22.0 + depth as f32 * 14.0
        } else {
            12.0
        }
    }

    /// 计算单元格文本在当前列宽下扣除缩进与右侧内边距后的最大可用宽度。
    #[must_use]
    pub fn cell_text_width(col_width: f32, col_idx: usize, depth: usize) -> f32 {
        (col_width - Self::cell_text_indent(col_idx, depth) - TREE_TABLE_CELL_PAD_RIGHT).max(0.0)
    }
}

/// 树形表格交互状态（展开节点、选中行、列排序、列宽拖拽与键盘导航）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeTableState {
    pub expanded: Vec<u64>,
    pub selected: Option<u64>,
    /// 当前排序列索引及方向。
    pub sort_column: Option<(usize, SortDir)>,
    /// 动态调整后的各列宽度缓存（为空时回退到 `ColumnSpec::width`）。
    pub column_widths: Vec<f32>,
    /// 正在拖拽调整列宽的 `(col_idx, start_x, initial_width)`。
    active_resize: Option<(usize, f32, f32)>,
    /// 树形表格检索过滤器（支持祖先桥接裁剪与 `F3`/`Shift+F3` 跳转）。
    pub search_filter: TreeSearchFilter,
}

impl TreeTableState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle_expand(&mut self, id: u64) {
        if let Some(pos) = self.expanded.iter().position(|&x| x == id) {
            self.expanded.remove(pos);
        } else {
            self.expanded.push(id);
        }
    }

    /// 显式展开指定行，若状态发生变化则返回 `true`。
    pub fn expand(&mut self, id: u64) -> bool {
        if self.is_expanded(id) {
            false
        } else {
            self.expanded.push(id);
            true
        }
    }

    /// 显式折叠指定行，若状态发生变化则返回 `true`。
    pub fn collapse(&mut self, id: u64) -> bool {
        if let Some(pos) = self.expanded.iter().position(|&x| x == id) {
            self.expanded.remove(pos);
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn is_expanded(&self, id: u64) -> bool {
        self.expanded.contains(&id)
    }

    /// 切换指定列的排序方向并触发回调；若列不可排序或索引越界则返回 `None`。
    pub fn sort_by<F>(
        &mut self,
        col_idx: usize,
        columns: &[ColumnSpec],
        on_sort: F,
    ) -> Option<(usize, SortDir)>
    where
        F: FnOnce(usize, SortDir),
    {
        let col = columns.get(col_idx)?;
        if !col.sortable {
            return None;
        }
        let next_dir = match self.sort_column {
            Some((idx, dir)) if idx == col_idx => dir.flip(),
            _ => SortDir::Ascending,
        };
        self.sort_column = Some((col_idx, next_dir));
        on_sort(col_idx, next_dir);
        Some((col_idx, next_dir))
    }

    /// 获取指定列当前生效宽度。
    #[must_use]
    pub fn column_width(&self, col_idx: usize, columns: &[ColumnSpec]) -> f32 {
        self.column_widths
            .get(col_idx)
            .copied()
            .or_else(|| columns.get(col_idx).map(|c| c.width))
            .unwrap_or(0.0)
    }

    /// 开始拖拽调整列宽（仅当该列 `resizable == true` 时生效）。
    pub fn begin_resize(&mut self, col_idx: usize, start_x: f32, columns: &[ColumnSpec]) -> bool {
        if !start_x.is_finite() {
            return false;
        }
        let Some(col) = columns.get(col_idx) else {
            return false;
        };
        if !col.resizable {
            return false;
        }
        if self.column_widths.len() < columns.len() {
            self.column_widths = columns
                .iter()
                .map(|c| {
                    let min_w = if c.min_width.is_finite() {
                        c.min_width.max(0.0)
                    } else {
                        0.0
                    };
                    if c.width.is_finite() {
                        c.width.max(min_w)
                    } else {
                        min_w
                    }
                })
                .collect();
        }
        let initial_w = self.column_widths[col_idx];
        self.active_resize = Some((col_idx, start_x, initial_w));
        true
    }

    /// 拖拽过程中更新目标列宽（严格按 `ColumnSpec::min_width` 下限钳制）。
    pub fn update_resize(&mut self, current_x: f32, columns: &[ColumnSpec]) -> Option<f32> {
        if !current_x.is_finite() {
            return None;
        }
        let (col_idx, start_x, initial_w) = self.active_resize?;
        let col = columns.get(col_idx)?;
        let min_w = if col.min_width.is_finite() {
            col.min_width.max(0.0)
        } else {
            0.0
        };
        let candidate = initial_w + (current_x - start_x);
        if !candidate.is_finite() {
            return None;
        }
        let next_w = candidate.max(min_w);
        if col_idx < self.column_widths.len() {
            self.column_widths[col_idx] = next_w;
        }
        Some(next_w)
    }

    /// 结束列宽拖拽。
    pub fn end_resize(&mut self) {
        self.active_resize = None;
    }

    /// 对扁平化树形表格行接入 [`TreeSearchFilter`] 执行过滤或高亮跳转。
    ///
    /// * 搜索非空时保存原始 `expanded` 快照并自动展开命中路径祖先；
    /// * 搜索清空时 100% 无损恢复搜索前 `expanded` 列表；
    /// * [`TreeFilterMode::PruneWithAncestors`] 返回裁剪后的可见行切片，
    ///   [`TreeFilterMode::HighlightJump`] 保留全部行并选中首个命中行。
    pub fn apply_search_filter(&mut self, query: &str, rows: &[TreeTableRow]) -> Vec<TreeTableRow> {
        let mut roots = Vec::new();
        let mut children_map: FxHashMap<u64, Vec<u64>> = FxHashMap::default();
        let mut row_map: FxHashMap<u64, &TreeTableRow> = FxHashMap::default();
        let mut depth_stack: Vec<(usize, u64)> = Vec::new();

        for row in rows {
            row_map.insert(row.id, row);
            while let Some(&(d, _)) = depth_stack.last() {
                if d >= row.depth {
                    depth_stack.pop();
                } else {
                    break;
                }
            }
            if let Some(&(_, parent_id)) = depth_stack.last() {
                children_map.entry(parent_id).or_default().push(row.id);
            } else {
                roots.push(row.id);
            }
            depth_stack.push((row.depth, row.id));
        }

        let current_expanded: FxHashSet<u64> = self.expanded.iter().copied().collect();
        let snapshot = self.search_filter.apply_with_fields(
            query,
            &roots,
            &current_expanded,
            |id| {
                row_map
                    .get(&id)
                    .map(|row| {
                        row.cells
                            .iter()
                            .enumerate()
                            .map(|(idx, cell)| {
                                let weight = if idx == 0 { 100 } else { 60 };
                                SearchField::new(cell.as_str(), weight)
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            },
            |id| children_map.get(&id).cloned().unwrap_or_default(),
        );

        if let Some(restored) = snapshot.restored_expanded {
            self.expanded = restored.into_iter().collect();
            self.expanded.sort_unstable();
            return rows.to_vec();
        }

        if snapshot.active {
            for id in snapshot.auto_expanded {
                self.expand(id);
            }
            return match snapshot.mode {
                TreeFilterMode::PruneWithAncestors => rows
                    .iter()
                    .filter(|row| self.search_filter.is_visible(row.id))
                    .cloned()
                    .collect(),
                TreeFilterMode::HighlightJump => {
                    if let Some(hit) = self.search_filter.active_match() {
                        self.selected = Some(hit);
                    }
                    rows.to_vec()
                }
            };
        }

        rows.to_vec()
    }

    /// 清空树形表格搜索并无损恢复搜索前展开状态。
    pub fn clear_search_filter(&mut self) {
        if let Some(restored) = self.search_filter.clear() {
            self.expanded = restored.into_iter().collect();
            self.expanded.sort_unstable();
        }
    }

    /// 跳转到下一个命中行（`F3`）并更新 `selected`。
    pub fn next_search_match(&mut self) -> Option<u64> {
        let hit = self.search_filter.next_match();
        if let Some(id) = hit {
            self.selected = Some(id);
        }
        hit
    }

    /// 跳转到上一个命中行（`Shift+F3`）并更新 `selected`。
    pub fn prev_search_match(&mut self) -> Option<u64> {
        let hit = self.search_filter.prev_match();
        if let Some(id) = hit {
            self.selected = Some(id);
        }
        hit
    }

    /// 响应树形表格键盘导航与展开/折叠：
    /// - `ArrowDown` / `ArrowUp`：在可见行之间移动选中项；
    /// - `ArrowRight`：若当前行有子节点且折叠则展开，若已展开且下一行深度更深则进入首个子节点；
    /// - `ArrowLeft`：若当前行已展开则折叠，否则回跳至最近的父行；
    /// - `Home` / `End`：跳至首行/末行；
    /// - `Enter` / `Space`：切换当前有子节点行的展开态。
    ///
    /// 处理已解析的命令事件（树表导航、展开折叠、首末行、确认切换）。
    pub fn handle_command(&mut self, id: &unbound_input::CommandId, rows: &[TreeTableRow]) -> bool {
        if rows.is_empty() {
            return false;
        }
        let current_idx = self
            .selected
            .and_then(|row_id| rows.iter().position(|r| r.id == row_id))
            .unwrap_or(0);
        let current = &rows[current_idx];
        let cmd = id.as_str();

        if cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
            let next = (current_idx + 1).min(rows.len() - 1);
            self.selected = Some(rows[next].id);
            true
        } else if cmd == unbound_input::commands::builtin_commands::NAV_UP {
            let prev = current_idx.saturating_sub(1);
            self.selected = Some(rows[prev].id);
            true
        } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
            self.selected = Some(rows[0].id);
            true
        } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
            self.selected = Some(rows[rows.len() - 1].id);
            true
        } else if cmd == unbound_input::commands::builtin_commands::TREE_EXPAND
            || cmd == unbound_input::commands::builtin_commands::NAV_RIGHT
        {
            self.selected = Some(current.id);
            if current.has_children && !self.is_expanded(current.id) {
                self.expand(current.id);
                true
            } else if let Some(next_row) = rows.get(current_idx + 1) {
                if next_row.depth > current.depth {
                    self.selected = Some(next_row.id);
                    return true;
                }
                false
            } else {
                false
            }
        } else if cmd == unbound_input::commands::builtin_commands::TREE_COLLAPSE
            || cmd == unbound_input::commands::builtin_commands::NAV_LEFT
        {
            self.selected = Some(current.id);
            if current.has_children && self.is_expanded(current.id) {
                self.collapse(current.id);
                true
            } else if current.depth > 0 {
                for idx in (0..current_idx).rev() {
                    if rows[idx].depth < current.depth {
                        self.selected = Some(rows[idx].id);
                        return true;
                    }
                }
                false
            } else {
                false
            }
        } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            self.selected = Some(current.id);
            if current.has_children {
                self.toggle_expand(current.id);
                true
            } else {
                false
            }
        } else {
            false
        }
    }

    pub fn handle_key(&mut self, key: &str, rows: &[TreeTableRow]) -> bool {
        if rows.is_empty() {
            return false;
        }
        let current_idx = self
            .selected
            .and_then(|id| rows.iter().position(|r| r.id == id))
            .unwrap_or(0);
        let current = &rows[current_idx];

        match key {
            "ArrowDown" => {
                let next = (current_idx + 1).min(rows.len() - 1);
                self.selected = Some(rows[next].id);
                true
            }
            "ArrowUp" => {
                let prev = current_idx.saturating_sub(1);
                self.selected = Some(rows[prev].id);
                true
            }
            "Home" => {
                self.selected = Some(rows[0].id);
                true
            }
            "End" => {
                self.selected = Some(rows[rows.len() - 1].id);
                true
            }
            "ArrowRight" => {
                self.selected = Some(current.id);
                if current.has_children && !self.is_expanded(current.id) {
                    self.expand(current.id);
                    true
                } else if let Some(next_row) = rows.get(current_idx + 1) {
                    if next_row.depth > current.depth {
                        self.selected = Some(next_row.id);
                        return true;
                    }
                    false
                } else {
                    false
                }
            }
            "ArrowLeft" => {
                self.selected = Some(current.id);
                if current.has_children && self.is_expanded(current.id) {
                    self.collapse(current.id);
                    true
                } else if current.depth > 0 {
                    // 向上回溯最近的父级行（depth < current.depth）。
                    for idx in (0..current_idx).rev() {
                        if rows[idx].depth < current.depth {
                            self.selected = Some(rows[idx].id);
                            return true;
                        }
                    }
                    false
                } else {
                    false
                }
            }
            "Enter" | "Space" => {
                self.selected = Some(current.id);
                if current.has_children {
                    self.toggle_expand(current.id);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

/// 输出树形表格的图元与命中区域。
#[must_use]
pub fn emit_tree_table(
    node: u64,
    desc: &TreeTableDesc,
    state: &TreeTableState,
    control: ControlState,
) -> WidgetOutput {
    emit_tree_table_with_glyphs(node, desc, state, control, &[])
}

/// 输出带文本字形的树形表格图元与命中区域。
#[must_use]
pub fn emit_tree_table_with_glyphs(
    node: u64,
    desc: &TreeTableDesc,
    state: &TreeTableState,
    control: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    let z = 700u16;

    // 1. 表格背景表面（默认透明透出父级底板，保留图元槽位以维持 24 态恒定图元数）
    out.primitives
        .push(surface(rect, desc.radius, Token::NONE, z));

    // 2. 表头背景
    let header_rect = Rect::new(
        rect.origin.x,
        rect.origin.y,
        rect.width(),
        TREE_TABLE_HEADER_HEIGHT.min(rect.height()),
    );
    out.primitives.push(surface(
        header_rect,
        desc.radius,
        Token::NONE, // TabularSurfaceHeaderBackground = SubtleFillColorTransparent
        z + 1,
    ));

    // 3. 表头底部边框线
    let header_line = Rect::new(
        rect.origin.x,
        rect.origin.y + header_rect.height() - 1.0,
        rect.width(),
        1.0,
    );
    out.primitives
        .push(surface(header_line, 0.0, Token::DIVIDER, z + 2)); // TabularSurfaceHeaderSeparator

    // 4. 数据行（最多 4 个可见行以保持结构稳定，高度自适应容器剩余空间）
    let body_h = (rect.height() - header_rect.height()).max(0.0);
    let row_h = TREE_TABLE_ROW_HEIGHT.min(body_h / 4.0);
    for row_idx in 0..4 {
        let y = rect.origin.y + header_rect.height() + row_idx as f32 * row_h;
        let row_rect = Rect::new(rect.origin.x, y, rect.width(), row_h.max(0.0));
        let is_selected = desc
            .rows
            .get(row_idx)
            .is_some_and(|r| state.selected == Some(r.id));
        let row_bg = if is_selected {
            Token::NAV_SELECTED // Fluent 2 选中行浅底（ADR-0127）
        } else if row_idx % 2 == 1 {
            Token::CONTROL_FILL // TabularSurfaceRowBackgroundAlternating（约 4% 白色）
        } else {
            Token::NONE // TabularSurfaceRowBackground = SubtleFillColorTransparent
        };

        out.primitives.push(surface(row_rect, 0.0, row_bg, z + 3));
        // 树表不跟踪单行按压态，传 pressed = false 避免按压非选中行误微缩已选行竖条。
        push_selection_indicator(
            &mut out.primitives,
            row_rect,
            SelectionIndicatorState::new(is_selected, false, control.disabled, false),
            z + 4,
        );
    }

    if !label_glyphs.is_empty() {
        emit_glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            z + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    for (row_idx, row) in desc.rows.iter().take(4).enumerate() {
        if row.has_children {
            let y = rect.origin.y + header_rect.height() + row_idx as f32 * row_h + row_h * 0.5;
            let cx = rect.origin.x + 12.0 + row.depth as f32 * 16.0; // TableView defaultRowIndentSize = 16
            let expanded = state.is_expanded(row.id);
            if expanded {
                curve_stroke(
                    [cx - 3.5, y - 1.5],
                    [cx, y + 2.0],
                    1.5,
                    Token::TEXT_SECONDARY,
                    z + 4,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                curve_stroke(
                    [cx, y + 2.0],
                    [cx + 3.5, y - 1.5],
                    1.5,
                    Token::TEXT_SECONDARY,
                    z + 4,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            } else {
                curve_stroke(
                    [cx - 1.5, y - 3.5],
                    [cx + 2.0, y],
                    1.5,
                    Token::TEXT_SECONDARY,
                    z + 4,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                curve_stroke(
                    [cx + 2.0, y],
                    [cx - 1.5, y + 3.5],
                    1.5,
                    Token::TEXT_SECONDARY,
                    z + 4,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
        }
    }

    // 5. 外边框
    out.primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        if control.focused {
            Token::PRIMARY
        } else {
            Token::DIVIDER // TabularSurfaceOuterBorder = DividerStrokeColorDefault
        },
        1.0,
        0.0,
        z + 4,
    ));

    // 6. 焦点环
    if control.focus_visible && !control.disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, desc.radius));
    }

    out.hit = (!control.disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [desc.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    let mut a11y = A11yNode::new(Role::TreeGrid, "Tree table", rect)
        .disabled(control.disabled)
        .with_focusable(!control.disabled)
        .with_size_of_set(desc.rows.len());
    if let Some((col_idx, dir)) = state.sort_column {
        if let Some(col) = desc.columns.get(col_idx) {
            let dir_label = match dir {
                SortDir::Ascending => "ascending",
                SortDir::Descending => "descending",
            };
            a11y = a11y.with_description(format!("Sorted by {} ({dir_label})", col.title));
        }
    }

    let mut active_row_key = None;
    if !control.disabled {
        let mut col_x = rect.origin.x;
        let col_count = desc.columns.len();
        for (col_idx, col) in desc.columns.iter().enumerate() {
            let col_w = col.width.max(24.0);
            let col_r = Rect::new(col_x, header_rect.origin.y, col_w, header_rect.height());
            let h_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5100 + col_idx as u64);
            let h_label = if col.title.trim().is_empty() {
                format!("Column {}", col_idx + 1)
            } else {
                col.title.clone()
            };
            let mut h_a11y = A11yNode::new(Role::ColumnHeader, h_label, col_r)
                .with_position_in_set(col_idx + 1, col_count);
            if col.sortable {
                h_a11y = h_a11y.clickable();
            }
            if state.sort_column.is_some_and(|(idx, _)| idx == col_idx) {
                let dir_label = match state.sort_column.map(|(_, d)| d) {
                    Some(SortDir::Descending) => "descending",
                    _ => "ascending",
                };
                h_a11y = h_a11y.with_description(format!("Sorted {dir_label}"));
            }
            out.sub_a11y.push((h_key, h_a11y));
            col_x += col_w;
        }

        let row_total = desc.rows.len();
        for (row_idx, row) in desc.rows.iter().take(4).enumerate() {
            let y = rect.origin.y + header_rect.height() + row_idx as f32 * row_h;
            let row_rect = Rect::new(rect.origin.x, y, rect.width(), row_h.max(0.0));
            let row_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5200 + row.id);
            let is_selected = state.selected == Some(row.id);
            if is_selected {
                active_row_key = Some(row_key);
            }
            let row_label = row
                .cells
                .iter()
                .map(String::as_str)
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map_or_else(|| format!("Row {}", row_idx + 1), str::to_owned);
            let mut row_a11y = A11yNode::new(Role::Row, row_label, row_rect)
                .clickable()
                .selected(is_selected)
                .with_level(
                    u32::try_from(row.depth)
                        .unwrap_or(u32::MAX)
                        .saturating_add(1),
                )
                .with_position_in_set(row_idx + 1, row_total);
            if row.has_children {
                let expanded = state.is_expanded(row.id);
                row_a11y = row_a11y.expanded(expanded);
                row_a11y.actions.insert(if expanded {
                    A11yAction::Collapse
                } else {
                    A11yAction::Expand
                });
            }
            out.sub_a11y.push((row_key, row_a11y));
        }
    }
    if let Some(active_key) = active_row_key {
        a11y = a11y.with_active_descendant(active_key);
    }
    out.a11y = Some(a11y);
    out.focusable = !control.disabled;
    if !control.disabled {
        let scope = unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
            .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST);
        out.with_focus_scope(scope, |o| {
            o.push_focus_node(
                unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                    .with_activation(unbound_input::ActivationPolicy::Custom)
                    .with_shortcut_context(unbound_input::commands::builtin_contexts::TREE_VIEW),
            );
        });
    }
    out
}

impl crate::skeleton::SkeletonDerivable for TreeTableDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let columns = self
            .columns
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
            .collect();
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(TREE_TABLE_ROW_HEIGHT);
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: TREE_TABLE_HEADER_HEIGHT,
            row_height,
            leading_checkbox_width: 0.0,
            show_header: viewport.show_header.unwrap_or(true),
            gap: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    fn sample_columns() -> Vec<ColumnSpec> {
        let mut locked = ColumnSpec::new("ID", 64.0);
        locked.resizable = false;
        locked.sortable = false;
        vec![
            ColumnSpec::new("Pass", 180.0),
            ColumnSpec::new("GPU Time", 100.0),
            locked,
        ]
    }

    fn sample_rows() -> Vec<TreeTableRow> {
        vec![
            TreeTableRow {
                id: 1,
                depth: 0,
                has_children: true,
                cells: vec!["ShadowPass".to_owned(), "1.2 ms".to_owned(), "1".to_owned()],
            },
            TreeTableRow {
                id: 2,
                depth: 1,
                has_children: false,
                cells: vec!["Cascade 0".to_owned(), "0.5 ms".to_owned(), "2".to_owned()],
            },
            TreeTableRow {
                id: 3,
                depth: 0,
                has_children: false,
                cells: vec!["GBuffer".to_owned(), "2.1 ms".to_owned(), "3".to_owned()],
            },
        ]
    }

    #[test]
    fn tree_table_sorting_column_resize_and_keyboard_expand_collapse() {
        let cols = sample_columns();
        let rows = sample_rows();
        let mut st = TreeTableState::new();

        // 列排序回调与方向翻转；不可排序列返回 None。
        let mut sort_events = Vec::new();
        assert_eq!(
            st.sort_by(0, &cols, |c, d| sort_events.push((c, d))),
            Some((0, SortDir::Ascending))
        );
        assert_eq!(
            st.sort_by(0, &cols, |c, d| sort_events.push((c, d))),
            Some((0, SortDir::Descending))
        );
        assert_eq!(st.sort_by(2, &cols, |_, _| {}), None);
        assert_eq!(
            sort_events,
            vec![(0, SortDir::Ascending), (0, SortDir::Descending)]
        );

        // 列宽拖拽调整与 min_width 钳制；不可调整列拒绝拖拽。
        assert!(!st.begin_resize(2, 300.0, &cols));
        assert!(st.begin_resize(0, 180.0, &cols));
        assert_eq!(st.update_resize(240.0, &cols), Some(240.0));
        assert_eq!(st.update_resize(0.0, &cols), Some(cols[0].min_width));
        st.end_resize();

        // 键盘方向键展开/进入子节点/回跳父节点/折叠。
        st.selected = Some(1);
        assert!(st.handle_key("ArrowRight", &rows));
        assert!(st.is_expanded(1));
        assert_eq!(st.selected, Some(1));

        // 已展开时再按 ArrowRight 进入首个子节点。
        assert!(st.handle_key("ArrowRight", &rows));
        assert_eq!(st.selected, Some(2));

        // 在子节点按 ArrowLeft 回跳至父节点。
        assert!(st.handle_key("ArrowLeft", &rows));
        assert_eq!(st.selected, Some(1));

        // 在已展开的父节点按 ArrowLeft 执行折叠。
        assert!(st.handle_key("ArrowLeft", &rows));
        assert!(!st.is_expanded(1));
    }

    #[test]
    fn tree_table_headless_geometry() {
        let rect = Rect::new(20.0, 20.0, 480.0, 180.0);
        let desc = TreeTableDesc::new(rect, sample_columns()).with_rows(sample_rows());
        let st = TreeTableState::new();
        let out = emit_tree_table(1, &desc, &st, ControlState::default());
        assert!(!out.primitives.is_empty());

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "TreeTable",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn tree_table_cell_text_width_and_ellipsize_prevent_column_overlap() {
        // 验证表头与各列单元格在不同层级缩进下的可用宽度计算与零下限钳制。
        assert_eq!(TreeTableDesc::header_text_width(120.0), 104.0);
        assert_eq!(TreeTableDesc::header_text_width(10.0), 0.0);
        assert_eq!(TreeTableDesc::cell_text_width(120.0, 0, 0), 90.0);
        assert_eq!(TreeTableDesc::cell_text_width(120.0, 0, 2), 62.0);
        assert_eq!(TreeTableDesc::cell_text_width(120.0, 1, 2), 100.0);
        assert_eq!(TreeTableDesc::cell_text_width(40.0, 0, 3), 0.0);

        // 验证超长单元格文本按可用列宽省略后不超出列宽上限。
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let long_text = "ExtremelyLongRenderPassIdentifierThatMustBeEllipsizedBeforeAdjacentColumn";
        let max_w = TreeTableDesc::cell_text_width(100.0, 0, 1);
        assert_eq!(max_w, 56.0);
        let full_w = text_ctx.measure_line(long_text, 12.5, 400).x;
        let fitted = text_ctx.ellipsize_line(long_text, 12.5, 400, max_w);
        assert!(text_ctx.measure_line(&fitted, 12.5, 400).x <= max_w);
        if full_w > max_w {
            assert!(fitted.ends_with('…'));
            assert!(fitted.len() < long_text.len());
        }
        assert_eq!(text_ctx.ellipsize_line(long_text, 12.5, 400, 0.0), "");
    }

    #[test]
    fn tree_table_search_filter_prunes_and_restores_expanded() {
        let rows = vec![
            TreeTableRow {
                id: 1,
                depth: 0,
                has_children: true,
                cells: vec!["Renderer".into(), "Module".into()],
            },
            TreeTableRow {
                id: 2,
                depth: 1,
                has_children: false,
                cells: vec!["ShadowPass".into(), "Active".into()],
            },
            TreeTableRow {
                id: 3,
                depth: 0,
                has_children: false,
                cells: vec!["Audio".into(), "Idle".into()],
            },
        ];
        let mut st = TreeTableState::new();
        st.expand(3);
        let filtered = st.apply_search_filter("shadow", &rows);
        assert_eq!(
            filtered.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(st.is_expanded(1));

        let restored = st.apply_search_filter("", &rows);
        assert_eq!(restored.len(), 3);
        assert!(!st.is_expanded(1));
        assert!(st.is_expanded(3));
    }

    #[test]
    fn tree_table_emits_constant_selection_indicator_and_nav_selected_with_chevron_clearance() {
        use crate::selection_indicator::{
            SELECTION_INDICATOR_HEIGHT, SELECTION_INDICATOR_INSET_X,
            SELECTION_INDICATOR_OPACITY_DISABLED, SELECTION_INDICATOR_RADIUS,
            SELECTION_INDICATOR_WIDTH,
        };

        let rect = Rect::new(20.0, 20.0, 480.0, 180.0);
        let desc = TreeTableDesc::new(rect, sample_columns()).with_rows(sample_rows());

        let unselected = emit_tree_table(1, &desc, &TreeTableState::new(), ControlState::default());
        let mut st = TreeTableState::new();
        st.selected = Some(1);
        let selected = emit_tree_table(1, &desc, &st, ControlState::default());
        let disabled_selected = emit_tree_table(
            1,
            &desc,
            &st,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
        );

        assert_eq!(
            unselected.primitives.len(),
            selected.primitives.len(),
            "selected and unselected states must keep constant primitive count"
        );
        assert_eq!(selected.primitives.len(), disabled_selected.primitives.len());

        // 选中行底色收敛为 Token::NAV_SELECTED。
        assert!(selected.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::NAV_SELECTED.raw())
                && (p.local_pos[0] - rect.origin.x).abs() < 1e-4
        }));

        // 4 个固定行槽位对应 4 个 PRIMARY 选中指示条，仅选中行可见。
        let indicators: Vec<_> = selected
            .primitives
            .iter()
            .filter(|p| {
                p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[0] - SELECTION_INDICATOR_WIDTH).abs() < 1e-4
                    && (p.radii()[0] - SELECTION_INDICATOR_RADIUS).abs() < 1e-4
            })
            .collect();
        assert_eq!(indicators.len(), 4);
        let visible: Vec<_> = indicators.iter().filter(|p| p.opacity() > 0.5).collect();
        assert_eq!(visible.len(), 1);
        assert!((visible[0].size[1] - SELECTION_INDICATOR_HEIGHT).abs() < 1e-4);
        let pill_right = visible[0].local_pos[0] + visible[0].size[0];
        assert!(
            (visible[0].local_pos[0] - (rect.origin.x + SELECTION_INDICATOR_INSET_X)).abs() < 1e-4
        );

        // 第 0 级展开箭头左缘位于 rect.origin.x + 8.5（cx = x + 12.0，左半宽 3.5），与竖条右缘净空 >= 3.5px。
        let depth0_chevron_left = rect.origin.x + 12.0 - 3.5;
        assert!(
            depth0_chevron_left - pill_right >= 3.5 - 1e-4,
            "depth-0 chevron clearance from indicator is less than 3.5px: {}",
            depth0_chevron_left - pill_right
        );

        // 禁用且选中时指示条不透明度压低至 0.30。
        let disabled_visible: Vec<_> = disabled_selected
            .primitives
            .iter()
            .filter(|p| {
                p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[0] - SELECTION_INDICATOR_WIDTH).abs() < 1e-4
                    && p.opacity() > 0.0
            })
            .collect();
        assert_eq!(disabled_visible.len(), 1);
        assert!(
            (disabled_visible[0].opacity() - SELECTION_INDICATOR_OPACITY_DISABLED).abs() < 0.02
        );
    }
}
