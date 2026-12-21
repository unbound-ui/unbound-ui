//! 支持多列排序、列宽拖拽钳制、全拼/双拼实时过滤与底部汇总行的泛型数据表格（`GenericDataTable`）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher};
use unbound_theme::Token;
use unbound_workspace::{
    DragGuardCancelReason, DragGuardPhase, DragGuardProfile, DragGuardSession,
    DragGuardVisualState, DragPayload, DragSessionArbitrator, DragTypeId, DropCommitVerdict,
    DropContext, DropResponse, DropSafetyClass, DropTarget, DropTargetId,
    resolve_file_drop_effect,
};

use crate::marquee::{MarqueeMode, MarqueeSession, rects_strictly_intersect};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::scroll::{ScrollBarDesc, ScrollPointerEvent, emit_scrollbar};
use crate::search_box::SearchBoxState;
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::{ControlState, PointerPhase, WidgetOutput};

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

/// 列排序方向。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

impl SortDirection {
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// 泛型数据表列定义。
#[derive(Clone, Debug, PartialEq)]
pub struct DataColumnSpec {
    pub id: String,
    pub title: String,
    pub width: f32,
    pub min_width: f32,
    pub sortable: bool,
    pub resizable: bool,
}

impl DataColumnSpec {
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>, width: f32) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            width: width.max(40.0),
            min_width: 48.0,
            sortable: true,
            resizable: true,
        }
    }
}

/// 虚拟化数据表交互事件。
#[derive(Clone, Debug, PartialEq)]
pub enum DataTableEvent {
    /// 点击列头触发排序变化。
    Sorted {
        column: usize,
        direction: Option<SortDirection>,
    },
    /// 拖拽列分隔线更新了列宽。
    ColumnResized { column: usize, width: f32 },
    /// 行选中集合发生变化。
    SelectionChanged { selected_rows: Vec<usize> },
}

/// 虚拟化数据表键盘导航动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DataTableKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    SelectAll,
}

/// 泛型数据表行检索命中明细（含综合得分与各列字符高亮区间）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataTableRowMatch {
    /// 原始数据行索引。
    pub row_index: usize,
    /// [`SearchMatcher`] 计算的综合匹配得分（空查询时为 `0`）。
    pub score: u32,
    /// 各命中列的高亮字符半开区间 `(col_index, Vec<(start_char, end_char)>)`。
    pub cell_ranges: Vec<(usize, Vec<(usize, usize)>)>,
}

/// 泛型数据表交互状态（管理排序列、列宽调整、选中行集合、框选、虚拟滚动偏移与 [`SearchBoxState`] 统一检索）。
#[derive(Clone, Debug, Default)]
pub struct GenericDataTableState {
    pub sort_column: Option<(usize, SortDirection)>,
    pub selected_rows: Vec<usize>,
    pub focused_row: Option<usize>,
    pub selection_anchor: Option<usize>,
    pub scroll_offset_y: f32,
    /// 内嵌通用搜索框状态（驱动 [`SearchMatcher`] 过滤与 IME 输入）。
    pub search_box: SearchBoxState,
    scrollbar_hovered: bool,
    scrollbar_drag: Option<(f32, f32)>,
    column_drag: Option<(usize, f32, f32)>,
    marquee_session: MarqueeSession,
    marquee_baseline_selection: Option<Vec<usize>>,
    /// 数据表行载荷防误触拖拽守卫（滚动条与列宽拖拽仍走 0ms 直接操纵通道）。
    drag_guard: DragGuardSession,
    /// 当前拖拽悬停命中的数据行索引。
    pub drop_target_row: Option<usize>,
}

impl GenericDataTableState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// 只读访问数据表行载荷防误触拖拽守卫。
    #[must_use]
    pub const fn drag_guard(&self) -> &DragGuardSession {
        &self.drag_guard
    }

    /// 可变访问数据表行载荷防误触拖拽守卫。
    pub fn drag_guard_mut(&mut self) -> &mut DragGuardSession {
        &mut self.drag_guard
    }

    /// 在数据表选中行上按下指针时启动 `DataPayload` 防误触拖拽守卫。
    pub fn begin_row_drag_press(
        &mut self,
        row_id: u64,
        container_id: Option<DropTargetId>,
        pointer: Vec2,
        now_ms: u64,
        click_count: u8,
    ) -> DragGuardPhase {
        self.drag_guard.begin_pointer_down(
            DragGuardProfile::DataPayload,
            [f64::from(pointer.x), f64::from(pointer.y)],
            now_ms,
            click_count,
            Some(DropTargetId::new(row_id)),
            container_id,
        )
    }

    /// 推进数据表行载荷拖拽指针并同步目标行悬停驻留计时。
    pub fn update_row_drag_pointer(
        &mut self,
        pointer: Vec2,
        target_row: Option<(usize, DropTargetId)>,
        response: &DropResponse,
        now_ms: u64,
    ) -> DragGuardPhase {
        let phase = self
            .drag_guard
            .on_pointer_move([f64::from(pointer.x), f64::from(pointer.y)], now_ms);
        if !self.drag_guard.is_dragging() {
            self.drop_target_row = None;
            return phase;
        }
        self.drop_target_row = target_row.map(|(row, _)| row);
        self.drag_guard
            .update_hover(target_row.map(|(_, tid)| tid), response, now_ms);
        phase
    }

    /// 在数据表行拖拽松手时经 [`DragGuardSession::evaluate_release`] 裁决提交或取消。
    pub fn evaluate_row_drop_release(
        &mut self,
        release_pos: Vec2,
        target_id: Option<DropTargetId>,
        response: &DropResponse,
        now_ms: u64,
    ) -> DropCommitVerdict {
        self.drop_target_row = None;
        self.drag_guard.evaluate_release(
            [f64::from(release_pos.x), f64::from(release_pos.y)],
            target_id,
            response,
            now_ms,
        )
    }

    /// 原子取消数据表行载荷拖拽会话与可选进程级仲裁锁。
    pub fn cancel_row_drag(
        &mut self,
        arbitrator: Option<&mut DragSessionArbitrator>,
    ) -> DragGuardCancelReason {
        self.drop_target_row = None;
        if let Some(arb) = arbitrator {
            let _ = self.drag_guard.cancel_with_arbitrator(arb);
            DragGuardCancelReason::ExplicitCancel
        } else {
            self.drag_guard.cancel()
        }
    }

    /// 查询当前数据表行拖拽投射给 HUD 的守卫视觉状态。
    #[must_use]
    pub fn drag_guard_visual_state(&self, now_ms: u64) -> Option<DragGuardVisualState> {
        self.drag_guard.visual_state(now_ms)
    }


    /// 切换指定列的排序状态（升序 -> 降序 -> 取消排序）。
    pub fn cycle_sort(&mut self, col_idx: usize) {
        self.sort_column = match self.sort_column {
            Some((idx, SortDirection::Ascending)) if idx == col_idx => {
                Some((col_idx, SortDirection::Descending))
            }
            Some((idx, SortDirection::Descending)) if idx == col_idx => None,
            _ => Some((col_idx, SortDirection::Ascending)),
        };
    }

    /// 拖拽调整指定列的宽度。
    pub fn resize_column(columns: &mut [DataColumnSpec], col_idx: usize, delta_x: f32) {
        if let Some(col) = columns.get_mut(col_idx) {
            if col.resizable {
                col.width = (col.width + delta_x).max(col.min_width);
            }
        }
    }

    /// 返回当前过滤查询文本。
    #[must_use]
    pub fn filter_query(&self) -> &str {
        self.search_box.query()
    }

    /// 设置过滤查询文本并失效查询缓存。
    pub fn set_filter_query(&mut self, query: impl Into<String>) {
        self.search_box.edit.set_text(query);
        self.search_box.cache.invalidate();
    }

    /// 从外部 [`SearchBoxState`] 同步过滤查询文本（`SearchBox` InlineFilter 驱动入口）。
    pub fn sync_from_search_box(&mut self, search: &SearchBoxState) {
        self.search_box.edit = search.edit.clone();
        self.search_box.cache.invalidate();
    }

    /// 使用外部 [`SearchBoxState`] 直接驱动过滤与排序，返回可见的原始行索引序列。
    #[must_use]
    pub fn resolve_visible_indices_with_search_box(
        &self,
        rows: &[Vec<String>],
        search: &SearchBoxState,
    ) -> Vec<usize> {
        self.resolve_visible_matches_for_query(rows, search.query(), SearchConfig::new())
            .into_iter()
            .map(|m| m.row_index)
            .collect()
    }

    /// 对给定行数据执行 [`SearchMatcher`]（多词 AND / 全拼 / 双拼 / 连接符容错）过滤与排序，返回可见的原始行索引序列。
    #[must_use]
    pub fn resolve_visible_indices(&self, rows: &[Vec<String>]) -> Vec<usize> {
        self.resolve_visible_matches(rows)
            .into_iter()
            .map(|m| m.row_index)
            .collect()
    }

    /// 对给定行数据执行 [`SearchMatcher`] 过滤与排序，返回带得分与各列高亮区间的命中明细。
    #[must_use]
    pub fn resolve_visible_matches(&self, rows: &[Vec<String>]) -> Vec<DataTableRowMatch> {
        self.resolve_visible_matches_with_config(rows, SearchConfig::new())
    }

    /// 使用指定 [`SearchConfig`] 对给定行数据执行 [`SearchMatcher`] 过滤与排序。
    #[must_use]
    pub fn resolve_visible_matches_with_config(
        &self,
        rows: &[Vec<String>],
        config: SearchConfig,
    ) -> Vec<DataTableRowMatch> {
        self.resolve_visible_matches_for_query(rows, self.search_box.query(), config)
    }

    fn resolve_visible_matches_for_query(
        &self,
        rows: &[Vec<String>],
        query: &str,
        config: SearchConfig,
    ) -> Vec<DataTableRowMatch> {
        let q = query.trim();
        let matcher = SearchMatcher::with_config(config);
        let mut matches: Vec<DataTableRowMatch> = rows
            .iter()
            .enumerate()
            .filter_map(|(row_idx, row)| {
                if q.is_empty() {
                    return Some(DataTableRowMatch {
                        row_index: row_idx,
                        score: 0,
                        cell_ranges: Vec::new(),
                    });
                }
                let fields: Vec<SearchField<'_>> =
                    row.iter().map(|cell| SearchField::new(cell, 100)).collect();
                let outcome = matcher.match_fields(&fields, q)?;
                let cell_ranges = outcome
                    .field_matches
                    .into_iter()
                    .map(|fm| (fm.field_index, fm.char_ranges))
                    .collect();
                Some(DataTableRowMatch {
                    row_index: row_idx,
                    score: outcome.score,
                    cell_ranges,
                })
            })
            .collect();

        if let Some((col_idx, dir)) = self.sort_column {
            matches.sort_by(|a, b| {
                let va = rows[a.row_index].get(col_idx).map_or("", String::as_str);
                let vb = rows[b.row_index].get(col_idx).map_or("", String::as_str);
                let ord = va.cmp(vb);
                match dir {
                    SortDirection::Ascending => ord,
                    SortDirection::Descending => ord.reverse(),
                }
            });
        } else if !q.is_empty() {
            matches.sort_by(|a, b| {
                b.score
                    .cmp(&a.score)
                    .then_with(|| a.row_index.cmp(&b.row_index))
            });
        }
        matches
    }

    /// 将当前过滤与排序后的可见行导出为 RFC 4180 兼容的 CSV 字符串。
    #[must_use]
    pub fn export_csv(&self, columns: &[DataColumnSpec], rows: &[Vec<String>]) -> String {
        let mut out = String::new();
        let header: Vec<String> = columns.iter().map(|c| c.title.clone()).collect();
        out.push_str(&header.join(","));
        out.push('\n');
        for idx in self.resolve_visible_indices(rows) {
            if let Some(row) = rows.get(idx) {
                let escaped: Vec<String> = row
                    .iter()
                    .map(|cell| {
                        if cell.contains(',') || cell.contains('"') || cell.contains('\n') {
                            format!("\"{}\"", cell.replace('"', "\"\""))
                        } else {
                            cell.clone()
                        }
                    })
                    .collect();
                out.push_str(&escaped.join(","));
                out.push('\n');
            }
        }
        out
    }

    /// 计算当前滚动偏移对应的首个可视行逻辑索引。
    #[must_use]
    pub fn first_row_index(&self, row_height: f32, visible_len: usize, slots: usize) -> usize {
        let max_first = visible_len.saturating_sub(slots);
        ((self.scroll_offset_y / row_height.max(1.0))
            .floor()
            .max(0.0) as usize)
            .min(max_first)
    }

    /// 键盘上下行导航（支持 Shift 范围多选、Home/End、PageUp/PageDown 与 Ctrl+A 全选）。
    pub fn move_focus(&mut self, visible_len: usize, delta: isize) {
        if visible_len == 0 {
            self.focused_row = None;
            self.selection_anchor = None;
            return;
        }
        let cur = self.focused_row.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, (visible_len - 1) as isize) as usize;
        self.focused_row = Some(next);
        self.selection_anchor = Some(next);
        self.selected_rows = vec![next];
    }

    /// 滚动指定垂直像素增量并钳制在合法内容范围内。
    pub fn scroll_by(&mut self, desc: &GenericDataTableDesc, delta_y: f32, visible_len: usize) {
        let max_scroll = (desc.content_height(visible_len) - desc.body_rect().size.y).max(0.0);
        self.scroll_offset_y = (self.scroll_offset_y + delta_y).clamp(0.0, max_scroll);
    }

    /// 确保目标可视行落在视口内，必要时自动调整 `scroll_offset_y`。
    pub fn reveal_row(&mut self, desc: &GenericDataTableDesc, row: usize, visible_len: usize) {
        if visible_len == 0 {
            return;
        }
        let row_top = row as f32 * desc.row_height;
        let row_bottom = row_top + desc.row_height;
        let view_h = desc.body_rect().size.y.max(desc.row_height);
        if row_top < self.scroll_offset_y {
            self.scroll_offset_y = row_top;
        } else if row_bottom > self.scroll_offset_y + view_h {
            self.scroll_offset_y = row_bottom - view_h;
        }
        let max_scroll = (desc.content_height(visible_len) - view_h).max(0.0);
        self.scroll_offset_y = self.scroll_offset_y.clamp(0.0, max_scroll);
    }

    /// 将视口坐标转换为数据区内容坐标（考虑垂直滚动偏移 `scroll_offset_y`）。
    #[inline]
    fn to_content_point(&self, desc: &GenericDataTableDesc, viewport_pos: Vec2) -> Vec2 {
        let body = desc.body_rect();
        Vec2::new(
            viewport_pos.x - body.origin.x,
            viewport_pos.y - body.origin.y + self.scroll_offset_y,
        )
    }

    /// 只读访问底层内容坐标框选会话状态机。
    #[must_use]
    pub const fn marquee_session(&self) -> &MarqueeSession {
        &self.marquee_session
    }

    /// 当前是否处于活跃框选态（已跨越起拖死区）。
    #[must_use]
    pub const fn is_marquee_active(&self) -> bool {
        self.marquee_session.is_active()
    }

    /// 当前是否处于框选待激活态（已按下但未跨越起拖死区）。
    #[must_use]
    pub const fn is_marquee_pending(&self) -> bool {
        self.marquee_session.is_pending()
    }

    /// 当前框选在内容坐标系中的规范化矩形（非活跃态返回 `None`）。
    #[must_use]
    pub fn marquee_content_rect(&self) -> Option<Rect> {
        self.marquee_session.content_rect()
    }

    /// 当前框选在内容坐标系中的规范化矩形（[`Self::marquee_content_rect`] 兼容别名）。
    #[must_use]
    pub fn marquee_rect(&self) -> Option<Rect> {
        self.marquee_session.content_rect()
    }

    /// 将当前活跃框选投影到数据区视口坐标系并严格裁剪在 `desc.body_rect()` 内。
    #[must_use]
    pub fn marquee_viewport_rect(&self, desc: &GenericDataTableDesc) -> Option<Rect> {
        self.marquee_session
            .viewport_rect(desc.body_rect(), Vec2::new(0.0, self.scroll_offset_y))
    }

    /// 显式开启一次框选会话（记录起拖基线选集快照与内容坐标锚点，供空白区或显式框选入口调用）。
    pub fn begin_marquee(
        &mut self,
        desc: &GenericDataTableDesc,
        viewport_pos: Vec2,
        mode: MarqueeMode,
    ) {
        self.marquee_baseline_selection = Some(self.selected_rows.clone());
        let content_pos = self.to_content_point(desc, viewport_pos);
        self.marquee_session
            .begin_pending(viewport_pos, content_pos, mode);
    }

    /// 取消当前框选会话并无损回滚至起拖前的基线选集；若选中行集合发生恢复变化则返回事件。
    pub fn cancel_marquee(&mut self) -> Option<DataTableEvent> {
        let was_in_marquee = !self.marquee_session.is_idle();
        self.marquee_session.cancel();
        let baseline = self.marquee_baseline_selection.take();
        if let Some(prev) = baseline {
            if prev != self.selected_rows {
                self.selected_rows = prev;
                return Some(DataTableEvent::SelectionChanged {
                    selected_rows: self.selected_rows.clone(),
                });
            }
        }
        let _ = was_in_marquee;
        None
    }

    /// 按当前活跃框选的内容坐标矩形、模式与起拖基线快照重算选中行集合。
    fn recompute_marquee_selection(
        &mut self,
        desc: &GenericDataTableDesc,
        visible_len: usize,
    ) -> Option<DataTableEvent> {
        let mrect = self.marquee_session.content_rect()?;
        let mode = self.marquee_session.mode().unwrap_or(MarqueeMode::Replace);
        let body = desc.body_rect();
        let row_h = desc.row_height.max(1.0);
        let mut hit_rows = Vec::new();
        if visible_len > 0 && body.size.x > 0.0 && mrect.size.x > 0.0 && mrect.size.y > 0.0 {
            let first = (mrect.origin.y.max(0.0) / row_h).floor() as usize;
            let last = ((mrect.max().y.max(0.0) / row_h).ceil() as usize).min(visible_len);
            for row_idx in first.min(visible_len)..last {
                let row_rect = Rect::new(0.0, row_idx as f32 * row_h, body.size.x, row_h);
                if rects_strictly_intersect(mrect, row_rect) {
                    hit_rows.push(row_idx);
                }
            }
        }

        let baseline = self.marquee_baseline_selection.as_deref().unwrap_or(&[]);
        let next_sel: Vec<usize> = match mode {
            MarqueeMode::Replace => hit_rows,
            MarqueeMode::Add => {
                let mut merged = baseline.to_vec();
                for idx in hit_rows {
                    if !merged.contains(&idx) {
                        merged.push(idx);
                    }
                }
                merged.sort_unstable();
                merged
            }
            MarqueeMode::Toggle => {
                let mut toggled = baseline.to_vec();
                for idx in hit_rows {
                    if let Some(pos) = toggled.iter().position(|&r| r == idx) {
                        toggled.remove(pos);
                    } else {
                        toggled.push(idx);
                    }
                }
                toggled.sort_unstable();
                toggled
            }
            MarqueeMode::Subtract => baseline
                .iter()
                .copied()
                .filter(|idx| !hit_rows.contains(idx))
                .collect(),
        };

        if next_sel != self.selected_rows {
            self.selected_rows = next_sel;
            Some(DataTableEvent::SelectionChanged {
                selected_rows: self.selected_rows.clone(),
            })
        } else {
            None
        }
    }

    /// 指针静止时实时更新框选修饰键模式并刷新预览选集。
    pub fn update_marquee_modifiers(
        &mut self,
        desc: &GenericDataTableDesc,
        alt: bool,
        ctrl: bool,
        shift: bool,
    ) -> Option<DataTableEvent> {
        let mode = MarqueeMode::from_modifiers(alt, ctrl, shift);
        if self.marquee_session.update_modifiers(mode) && self.marquee_session.is_active() {
            let visible_len = self.resolve_visible_indices(&desc.rows).len();
            return self.recompute_marquee_selection(desc, visible_len);
        }
        None
    }

    /// 在滚动偏移更新后（如边缘自动滚动）同步框选终点内容坐标并重算选集。
    pub fn sync_marquee_after_scroll(
        &mut self,
        desc: &GenericDataTableDesc,
        pointer_viewport: Vec2,
    ) -> Option<DataTableEvent> {
        if !self.marquee_session.is_active() {
            return None;
        }
        let content_pos = self.to_content_point(desc, pointer_viewport);
        if self.marquee_session.update_content_point(content_pos) {
            let visible_len = self.resolve_visible_indices(&desc.rows).len();
            return self.recompute_marquee_selection(desc, visible_len);
        }
        None
    }

    /// 处理指针按下：支持表头列分隔线拖拽、表头点击排序、Ctrl/Shift 行多选与空白区框选。
    pub fn handle_pointer_press(
        &mut self,
        desc: &mut GenericDataTableDesc,
        pos: Vec2,
        ctrl: bool,
        shift: bool,
    ) -> Option<DataTableEvent> {
        self.handle_pointer_press_with_modifiers(desc, pos, false, ctrl, shift)
    }

    /// 处理带完整修饰键（`Alt` / `Ctrl` / `Shift`）的指针按下。
    ///
    /// 普通左键点中数据行时仅选中该行、绝不误启框选；仅在数据区空白处按下时进入框选待激活态。
    pub fn handle_pointer_press_with_modifiers(
        &mut self,
        desc: &mut GenericDataTableDesc,
        pos: Vec2,
        alt: bool,
        ctrl: bool,
        shift: bool,
    ) -> Option<DataTableEvent> {
        let visible_len = self.resolve_visible_indices(&desc.rows).len();
        if self.reduce_scrollbar_pointer(desc, visible_len, ScrollPointerEvent::Press(pos)) {
            return None;
        }
        if let Some(col_idx) = desc.hit_test_column_divider(pos, 5.0) {
            if desc.columns[col_idx].resizable {
                self.column_drag = Some((col_idx, pos.x, desc.columns[col_idx].width));
                return None;
            }
        }
        if let Some(col_idx) = desc.hit_test_header_column(pos) {
            if desc.columns[col_idx].sortable {
                self.cycle_sort(col_idx);
                return Some(DataTableEvent::Sorted {
                    column: col_idx,
                    direction: self.sort_column.map(|(_, d)| d),
                });
            }
            return None;
        }
        if let Some(row_idx) = desc.hit_test_row(self, pos, visible_len) {
            self.marquee_session.cancel();
            self.marquee_baseline_selection = None;
            if shift {
                let anchor = self.selection_anchor.unwrap_or(row_idx);
                let (lo, hi) = if anchor <= row_idx {
                    (anchor, row_idx)
                } else {
                    (row_idx, anchor)
                };
                self.selected_rows = (lo..=hi).collect();
                self.focused_row = Some(row_idx);
            } else if ctrl {
                if let Some(pos_in_sel) = self.selected_rows.iter().position(|&r| r == row_idx) {
                    self.selected_rows.remove(pos_in_sel);
                } else {
                    self.selected_rows.push(row_idx);
                    self.selected_rows.sort_unstable();
                }
                self.focused_row = Some(row_idx);
                self.selection_anchor = Some(row_idx);
            } else {
                self.selected_rows = vec![row_idx];
                self.focused_row = Some(row_idx);
                self.selection_anchor = Some(row_idx);
            }
            return Some(DataTableEvent::SelectionChanged {
                selected_rows: self.selected_rows.clone(),
            });
        }
        if desc.body_rect().contains_point(pos) {
            let mode = MarqueeMode::from_modifiers(alt, ctrl, shift);
            self.begin_marquee(desc, pos, mode);
        }
        None
    }

    /// 处理指针移动：更新列宽拖拽、滚动条拖拽或框选多行范围（沿用当前框选会话模式）。
    pub fn handle_pointer_move(
        &mut self,
        desc: &mut GenericDataTableDesc,
        pos: Vec2,
    ) -> Option<DataTableEvent> {
        let mode = self.marquee_session.mode().unwrap_or(MarqueeMode::Replace);
        self.handle_pointer_move_with_mode(desc, pos, mode)
    }

    /// 处理带实时修饰键（`Alt` / `Ctrl` / `Shift`）的指针移动。
    pub fn handle_pointer_move_with_modifiers(
        &mut self,
        desc: &mut GenericDataTableDesc,
        pos: Vec2,
        alt: bool,
        ctrl: bool,
        shift: bool,
    ) -> Option<DataTableEvent> {
        let mode = MarqueeMode::from_modifiers(alt, ctrl, shift);
        self.handle_pointer_move_with_mode(desc, pos, mode)
    }

    fn handle_pointer_move_with_mode(
        &mut self,
        desc: &mut GenericDataTableDesc,
        pos: Vec2,
        mode: MarqueeMode,
    ) -> Option<DataTableEvent> {
        let visible_len = self.resolve_visible_indices(&desc.rows).len();
        if self.reduce_scrollbar_pointer(desc, visible_len, ScrollPointerEvent::Drag(pos)) {
            return None;
        }
        if let Some((col_idx, start_x, start_w)) = self.column_drag {
            if let Some(col) = desc.columns.get_mut(col_idx) {
                col.width = (start_w + (pos.x - start_x)).max(col.min_width);
                return Some(DataTableEvent::ColumnResized {
                    column: col_idx,
                    width: col.width,
                });
            }
        }
        if !self.marquee_session.is_idle() {
            let content_pos = self.to_content_point(desc, pos);
            if self.marquee_session.update_pointer(pos, content_pos, mode)
                && self.marquee_session.is_active()
            {
                return self.recompute_marquee_selection(desc, visible_len);
            }
        }
        None
    }

    /// 处理指针释放：结束列宽拖拽、滚动条拖拽或提交框选会话。
    ///
    /// 若在空白区按下后未跨越起拖死区且处于 `Replace` 模式，则清空当前选集。
    pub fn handle_pointer_release(
        &mut self,
        desc: &GenericDataTableDesc,
    ) -> Option<DataTableEvent> {
        let visible_len = self.resolve_visible_indices(&desc.rows).len();
        self.reduce_scrollbar_pointer(desc, visible_len, ScrollPointerEvent::Release);
        self.column_drag = None;
        let was_pending_replace = self.marquee_session.is_pending()
            && self.marquee_session.mode() == Some(MarqueeMode::Replace);
        let _ = self.marquee_session.commit();
        self.marquee_baseline_selection = None;
        if was_pending_replace && !self.selected_rows.is_empty() {
            self.selected_rows.clear();
            return Some(DataTableEvent::SelectionChanged {
                selected_rows: Vec::new(),
            });
        }
        None
    }

    /// 处理键盘导航与多选（`Up`/`Down`/`PageUp`/`PageDown`/`Home`/`End`/`SelectAll`）。
    pub fn handle_key(
        &mut self,
        desc: &GenericDataTableDesc,
        key: DataTableKey,
        _ctrl: bool,
        shift: bool,
    ) -> Option<DataTableEvent> {
        let visible_len = self.resolve_visible_indices(&desc.rows).len();
        if visible_len == 0 {
            return None;
        }
        if key == DataTableKey::SelectAll {
            self.selected_rows = (0..visible_len).collect();
            self.focused_row = Some(visible_len - 1);
            return Some(DataTableEvent::SelectionChanged {
                selected_rows: self.selected_rows.clone(),
            });
        }
        let cur = self.focused_row.unwrap_or(0);
        let page = desc.visible_row_slots.max(1);
        let next = match key {
            DataTableKey::Up => cur.saturating_sub(1),
            DataTableKey::Down => (cur + 1).min(visible_len - 1),
            DataTableKey::PageUp => cur.saturating_sub(page),
            DataTableKey::PageDown => (cur + page).min(visible_len - 1),
            DataTableKey::Home => 0,
            DataTableKey::End => visible_len - 1,
            DataTableKey::SelectAll => unreachable!(),
        };
        self.focused_row = Some(next);
        if shift {
            let anchor = self.selection_anchor.unwrap_or(cur);
            self.selection_anchor = Some(anchor);
            let (lo, hi) = if anchor <= next {
                (anchor, next)
            } else {
                (next, anchor)
            };
            self.selected_rows = (lo..=hi).collect();
        } else {
            self.selection_anchor = Some(next);
            self.selected_rows = vec![next];
        }
        self.reveal_row(desc, next, visible_len);
        Some(DataTableEvent::SelectionChanged {
            selected_rows: self.selected_rows.clone(),
        })
    }

    /// 更新垂直叠加滚动条热区悬停状态。
    pub fn set_scrollbar_hovered(&mut self, hovered: bool) {
        self.scrollbar_hovered = hovered;
    }

    /// 当前是否正在拖拽垂直叠加滚动条滑块。
    #[must_use]
    pub fn is_dragging_scrollbar(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    /// 构造表格数据区（不含表头与底部汇总栏）对应的垂直按需叠加滚动条描述符。
    #[must_use]
    pub fn scrollbar_desc(&self, desc: &GenericDataTableDesc, visible_len: usize) -> ScrollBarDesc {
        let mut bar = ScrollBarDesc::vertical(
            desc.body_rect(),
            desc.content_height(visible_len),
            desc.effective_scroll_offset_y(self),
        );
        bar.z = desc.z.saturating_add(5);
        bar.layer = LAYER;
        bar.hovered = self.scrollbar_hovered;
        bar.dragging = self.scrollbar_drag.is_some();
        bar
    }

    /// 归约作用于数据区垂直叠加滚动条的指针手势（滑块拖拽与点击轨道翻页）。
    pub fn reduce_scrollbar_pointer(
        &mut self,
        desc: &GenericDataTableDesc,
        visible_len: usize,
        event: ScrollPointerEvent,
    ) -> bool {
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.scrollbar_desc(desc, visible_len);
                if !bar.is_overflowing() {
                    return false;
                }
                if bar.thumb_rect().contains_point(pos) {
                    self.scrollbar_drag = Some((pos.y, self.scroll_offset_y));
                    return true;
                }
                if let Some(next_y) = bar.jump_offset_for_track_click(pos) {
                    self.scroll_offset_y = next_y;
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.scrollbar_drag else {
                    return false;
                };
                let bar = self.scrollbar_desc(desc, visible_len);
                if !bar.is_overflowing() {
                    return false;
                }
                self.scroll_offset_y = bar.offset_for_drag(start_offset, start_pointer, pos.y);
                true
            }
            ScrollPointerEvent::Release => self.scrollbar_drag.take().is_some(),
        }
    }
}

/// 泛型数据表渲染描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct GenericDataTableDesc {
    pub rect: Rect,
    pub columns: Vec<DataColumnSpec>,
    pub rows: Vec<Vec<String>>,
    pub summary_text: String,
    pub visible_row_slots: usize,
    pub row_height: f32,
    pub show_summary_footer: bool,
    pub z: u16,
    /// 外部全量可见行数（宿主仅传入窗口切片时用于推导完整滚动内容高度与滚动条比例）。
    pub total_row_count: Option<usize>,
    /// 外部虚拟窗口模式下 `rows[0]` 对应的全局逻辑行索引。
    pub row_window_start: usize,
    /// 外部注入的垂直滚动偏移（例如运行时 `ScrollState` 单一真源），优先生效于 `state.scroll_offset_y`。
    pub external_scroll_offset_y: Option<f32>,
}

impl GenericDataTableDesc {
    /// 使用显式稳定行业务键生成泛型数据表的声明式 FLIP 布局过渡快照
    /// （支持列排序、内嵌搜索过滤平滑过渡，并在滚动/列宽拖拽/框选期间自动抑制）。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        state: &GenericDataTableState,
        row_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let body = self.body_rect();
        let scroll_y = state.scroll_offset_y;
        let scroll_offset = unbound_math::Vec2::new(0.0, scroll_y);
        let fallback_keys = if row_keys.len() < self.rows.len() {
            crate::layout_transition::stable_layout_row_keys_from_cells(
                "generic_data_table",
                &self.rows,
            )
        } else {
            Vec::new()
        };
        let visible_indices = state.resolve_visible_indices(&self.rows);
        let row_h = self.row_height.max(1.0);
        let mut items = Vec::with_capacity(visible_indices.len());
        for (visual_pos, orig_idx) in visible_indices.into_iter().enumerate() {
            let logical_row = self.row_window_start + visual_pos;
            let content_y = logical_row as f32 * row_h;
            let screen_y = body.origin.y + content_y - scroll_y;
            let visible = screen_y + row_h > body.origin.y && screen_y < body.max().y;
            let local_rect = Rect::new(0.0, content_y, body.width(), row_h);
            let Some(key) = row_keys
                .get(orig_idx)
                .copied()
                .or_else(|| fallback_keys.get(orig_idx).copied())
            else {
                continue;
            };
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible));
        }
        let suppressed = state.column_drag.is_some()
            || state.scrollbar_drag.is_some()
            || state.marquee_session.is_active();
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: body,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::new(suppressed, 0),
        }
    }

    /// 基于稳定行内容键生成泛型数据表的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &GenericDataTableState,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(state, &[])
    }

    #[must_use]
    pub fn new(rect: Rect, columns: Vec<DataColumnSpec>, visible_row_slots: usize) -> Self {
        Self {
            rect,
            columns,
            rows: Vec::new(),
            summary_text: String::new(),
            visible_row_slots: visible_row_slots.max(1),
            // 对齐 WinUI `TableViewRowMinHeightMedium = 32`。
            row_height: 32.0,
            show_summary_footer: true,
            z: 10,
            total_row_count: None,
            row_window_start: 0,
            external_scroll_offset_y: None,
        }
    }

    /// 创建无 Rect 的声明式泛型数据表描述符。
    #[must_use]
    pub fn table(columns: Vec<DataColumnSpec>, visible_row_slots: usize) -> Self {
        Self::new(Rect::ZERO, columns, visible_row_slots)
    }

    /// 绑定表格行数据矩阵。
    #[must_use]
    pub fn with_rows(mut self, rows: Vec<Vec<String>>) -> Self {
        self.rows = rows;
        self
    }

    /// 绑定底部汇总栏文本。
    #[must_use]
    pub fn with_summary(mut self, summary_text: impl Into<String>) -> Self {
        self.summary_text = summary_text.into();
        self
    }

    /// 控制是否显示底部汇总统计栏。
    #[must_use]
    pub fn with_footer(mut self, show_summary_footer: bool) -> Self {
        self.show_summary_footer = show_summary_footer;
        self
    }

    /// 声明外部虚拟窗口契约：`total_row_count` 为全量可见行数，`row_window_start` 为当前 `rows` 切片首行逻辑索引。
    #[must_use]
    pub fn with_virtual_window(mut self, total_row_count: usize, row_window_start: usize) -> Self {
        self.total_row_count = Some(total_row_count);
        self.row_window_start = row_window_start;
        self
    }

    /// 注入外部垂直滚动偏移（例如来自运行时 `ScrollState` 单一真源），驱动首行定位与滚动条状态。
    #[must_use]
    pub fn with_scroll_offset_y(mut self, offset_y: f32) -> Self {
        self.external_scroll_offset_y = Some(offset_y.max(0.0));
        self
    }

    /// 解析当前生效的垂直滚动偏移（外部注入优先于控件内部状态）。
    #[must_use]
    pub fn effective_scroll_offset_y(&self, state: &GenericDataTableState) -> f32 {
        self.external_scroll_offset_y
            .unwrap_or(state.scroll_offset_y)
            .max(0.0)
    }

    /// 解析表格全量可见行数（外部虚拟窗口模式优先使用 `total_row_count`）。
    #[must_use]
    pub fn effective_visible_len(&self, state: &GenericDataTableState) -> usize {
        self.total_row_count
            .unwrap_or_else(|| state.resolve_visible_indices(&self.rows).len())
    }

    /// 基于生效滚动偏移计算当前首个可视行逻辑索引。
    #[must_use]
    pub fn effective_first_row_index(
        &self,
        state: &GenericDataTableState,
        visible_len: usize,
    ) -> usize {
        let max_first = visible_len.saturating_sub(self.visible_row_slots);
        ((self.effective_scroll_offset_y(state) / self.row_height.max(1.0))
            .floor()
            .max(0.0) as usize)
            .min(max_first)
    }

    /// 当表格容器宽度大于列宽总和时按比例拉伸各列宽度，填满整张表格。
    #[must_use]
    pub fn effective_column_widths(&self, table_width: f32) -> Vec<f32> {
        let sum: f32 = self.columns.iter().map(|c| c.width.max(c.min_width)).sum();
        if sum > 0.0 && table_width > sum {
            let scale = table_width / sum;
            self.columns
                .iter()
                .map(|c| c.width.max(c.min_width) * scale)
                .collect()
        } else {
            self.columns
                .iter()
                .map(|c| c.width.max(c.min_width))
                .collect()
        }
    }

    /// 表头栏矩形（固定 32px 高）。
    #[must_use]
    pub fn header_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 1.0,
            self.rect.origin.y + 1.0,
            (self.rect.size.x - 2.0).max(1.0),
            32.0,
        )
    }

    /// 表头下方、汇总栏上方的数据区视口矩形（绝不覆盖表头与底部汇总栏）。
    #[must_use]
    pub fn body_rect(&self) -> Rect {
        let top = self.header_rect().max().y;
        let bottom = if self.show_summary_footer {
            self.rect.max().y - 28.0
        } else {
            self.rect.max().y - 1.0
        };
        Rect::new(
            self.rect.origin.x + 1.0,
            top,
            (self.rect.size.x - 2.0).max(0.0),
            (bottom - top).max(0.0),
        )
    }

    /// 可见数据行的总内容高度（逻辑像素）。
    #[must_use]
    pub fn content_height(&self, visible_len: usize) -> f32 {
        visible_len as f32 * self.row_height
    }

    /// 计算各列表头矩形（按有效列宽排列）。
    #[must_use]
    pub fn header_column_rects(&self) -> Vec<Rect> {
        let header = self.header_rect();
        let widths = self.effective_column_widths(self.rect.size.x);
        let mut x = self.rect.origin.x;
        widths
            .into_iter()
            .map(|w| {
                let r = Rect::new(x, header.origin.y, w, header.size.y);
                x += w;
                r
            })
            .collect()
    }

    /// 命中测试：判断 `pos` 是否落在表头列分隔线拖拽热区内。
    #[must_use]
    pub fn hit_test_column_divider(&self, pos: Vec2, tolerance: f32) -> Option<usize> {
        let header = self.header_rect();
        if pos.y < header.origin.y || pos.y > header.max().y {
            return None;
        }
        let widths = self.effective_column_widths(self.rect.size.x);
        let mut x = self.rect.origin.x;
        for (idx, &w) in widths.iter().enumerate() {
            x += w;
            if (pos.x - x).abs() <= tolerance {
                return Some(idx);
            }
        }
        None
    }

    /// 命中测试：判断 `pos` 是否落在某个表头列标题内。
    #[must_use]
    pub fn hit_test_header_column(&self, pos: Vec2) -> Option<usize> {
        self.header_column_rects()
            .into_iter()
            .position(|r| r.contains_point(pos))
    }

    /// 命中测试：判断 `pos` 是否落在某个可见数据行内，返回过滤/排序后的逻辑行索引。
    #[must_use]
    pub fn hit_test_row(
        &self,
        state: &GenericDataTableState,
        pos: Vec2,
        visible_len: usize,
    ) -> Option<usize> {
        let body = self.body_rect();
        if !body.contains_point(pos) || visible_len == 0 {
            return None;
        }
        let first_row = self.effective_first_row_index(state, visible_len);
        let slot = ((pos.y - body.origin.y) / self.row_height.max(1.0)).floor() as usize;
        if slot >= self.visible_row_slots {
            return None;
        }
        let logical = first_row + slot;
        (logical < visible_len).then_some(logical)
    }
}

/// 发射泛型数据表（保持 24 态恒定图元数）。
#[must_use]
pub fn emit_generic_data_table(
    node: u64,
    desc: &GenericDataTableDesc,
    state: &GenericDataTableState,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives =
        Vec::with_capacity(4 + desc.columns.len() + desc.visible_row_slots * 3 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());
    let r = desc.rect;
    let z = desc.z;

    let outer_border = if !control.disabled && control.phase == PointerPhase::Hovered {
        Token::OUTLINE_STRONG
    } else {
        Token::CARD_BORDER
    };
    // 表格外框圆角对齐 WinUI `ControlCornerRadius = 4`；外框填充透明透出父级底板，保留 1px 描边。
    primitives.push(outlined(r, 4.0, Token::NONE, outer_border, 1.0, 0.0, z));

    // 表头栏：高度对齐 WinUI `TableViewRowMinHeightMedium = 32`，
    // 圆角对齐 `TableViewHeaderSingleCornerRadius = 4`。
    let header_r = Rect::new(
        r.origin.x + 1.0,
        r.origin.y + 1.0,
        (r.size.x - 2.0).max(1.0),
        32.0, // TableViewHeaderCellPaddingMedium 上下各 6，行高合计 32
    );
    primitives.push(surface(header_r, 4.0, Token::HEADER_BG, z + 1));

    // 列分隔把手线
    let col_widths = desc.effective_column_widths(r.size.x);
    let mut col_x = r.origin.x;
    for &col_w in &col_widths {
        col_x += col_w;
        let sep_r = Rect::new(col_x.min(r.max().x - 2.0), r.origin.y + 6.0, 1.0, 20.0);
        primitives.push(surface(sep_r, 0.0, Token::DIVIDER, z + 2));
    }

    let visible_len = desc.effective_visible_len(state);
    let first_row = desc.effective_first_row_index(state, visible_len);

    // 悬停行：表格整体悬停时高亮当前焦点行，对应 WinUI
    // `ListViewItemBackgroundPointerOver` = `SubtleFillColorSecondary`（HOVER 令牌）。
    let hovered_row = if !control.disabled && control.phase == PointerPhase::Hovered {
        state.focused_row
    } else {
        None
    };

    // 复用行槽位几何与选中判定，避免行底板循环与指示条循环重复计算。
    let row_slot_geom = |slot_idx: usize| {
        let logical_idx = first_row + slot_idx;
        let ry = header_r.max().y + slot_idx as f32 * desc.row_height;
        let row_r = Rect::new(
            r.origin.x + 2.0,
            ry,
            (r.size.x - 4.0).max(1.0),
            desc.row_height,
        );
        let is_selected = logical_idx < visible_len && state.selected_rows.contains(&logical_idx);
        (logical_idx, row_r, is_selected)
    };

    // 固定数量的虚拟化可视行槽位（保证 24 态恒定图元数）
    for slot_idx in 0..desc.visible_row_slots {
        let (logical_idx, row_r, is_selected) = row_slot_geom(slot_idx);
        let fill = if is_selected {
            Token::NAV_SELECTED
        } else if hovered_row == Some(logical_idx) {
            Token::HOVER
        } else if slot_idx % 2 == 1 {
            Token::SURFACE_SUNKEN
        } else {
            // 偶数行透明透出父级底板，与奇数行 `SURFACE_SUNKEN` 形成清晰斑马纹并消除自嵌套同色叠压。
            Token::NONE
        };
        primitives.push(surface(row_r, 4.0, fill, z + 1));
        // 行底格线：1px `DIVIDER`，对应 WinUI `TabularSurfaceGridLine`。
        primitives.push(surface(
            Rect::new(row_r.origin.x, row_r.max().y - 1.0, row_r.size.x, 1.0),
            0.0,
            Token::DIVIDER,
            z + 2,
        ));
    }
    // 恒定选中指示条槽位（紧随行底与格线之后发射，保持既有行背景槽位索引稳定）
    for slot_idx in 0..desc.visible_row_slots {
        let (_, row_r, is_selected) = row_slot_geom(slot_idx);
        // 表格状态不跟踪单行按压态，传 pressed = false 避免按压非选中行误微缩已选行竖条。
        push_selection_indicator(
            &mut primitives,
            row_r,
            SelectionIndicatorState::new(is_selected, false, control.disabled, false),
            z + 2,
        );
    }

    // 底部汇总统计栏（Summary Footer）
    if desc.show_summary_footer {
        let footer_r = Rect::new(
            r.origin.x + 1.0,
            r.max().y - 28.0,
            (r.size.x - 2.0).max(1.0),
            27.0,
        );
        primitives.push(outlined(
            footer_r,
            4.0, // ControlCornerRadius = 4，与表格外框同档
            Token::SURFACE_RAISED,
            Token::DIVIDER,
            1.0,
            0.0,
            z + 2,
        ));
    }

    emit_glyphs(
        glyphs,
        Token::TEXT_PRIMARY,
        z + 3,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, 8.0));

    // 框选拖拽时将内容坐标选区投影并裁剪至数据区视口后叠加绘制。
    if let Some(mrect) = state.marquee_viewport_rect(desc) {
        if mrect.size.x > 1.0 && mrect.size.y > 1.0 {
            primitives.push(outlined(
                mrect,
                2.0,
                Token::SELECTION,
                Token::ACCENT,
                1.0,
                0.0,
                z + 3,
            ));
        }
    }

    // 按需叠加垂直滚动条：宿主在数据区 `body_rect()` 内，绝不覆盖表头与底部汇总栏。
    let mut bar = state.scrollbar_desc(desc, visible_len);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let bar_out = emit_scrollbar(node, &bar);
    primitives.extend(bar_out.output.primitives);

    let mut table_a11y = A11yNode::new(Role::Table, "Data Table", r)
        .disabled(control.disabled)
        .with_focusable(!control.disabled)
        .with_size_of_set(visible_len);
    let mut sub_a11y = Vec::new();
    if !control.disabled {
        let mut h_x = r.origin.x;
        let col_total = desc.columns.len();
        for (col_idx, (col, &col_w)) in desc.columns.iter().zip(col_widths.iter()).enumerate() {
            let h_r = Rect::new(h_x, header_r.origin.y, col_w, header_r.size.y);
            let h_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5600 + col_idx as u64);
            let h_label = if col.title.trim().is_empty() {
                format!("Column {}", col_idx + 1)
            } else {
                col.title.clone()
            };
            sub_a11y.push((
                h_key,
                A11yNode::new(Role::ColumnHeader, h_label, h_r)
                    .clickable()
                    .with_position_in_set(col_idx + 1, col_total),
            ));
            h_x += col_w;
        }
        for slot_idx in 0..desc.visible_row_slots {
            let logical_idx = first_row + slot_idx;
            if logical_idx >= visible_len {
                break;
            }
            let ry = header_r.max().y + slot_idx as f32 * desc.row_height;
            let row_r = Rect::new(
                r.origin.x + 2.0,
                ry,
                (r.size.x - 4.0).max(1.0),
                desc.row_height,
            );
            let row_key = node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x5700 + logical_idx as u64);
            let is_selected = state.selected_rows.contains(&logical_idx);
            if state.focused_row == Some(logical_idx)
                || (state.focused_row.is_none() && is_selected)
            {
                table_a11y = table_a11y.with_active_descendant(row_key);
            }
            sub_a11y.push((
                row_key,
                A11yNode::new(Role::Row, format!("Row {}", logical_idx + 1), row_r)
                    .clickable()
                    .selected(is_selected)
                    .with_position_in_set(logical_idx + 1, visible_len),
            ));
        }
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!control.disabled)
            .then(|| HitRegion::new(node, LAYER, u32::from(z), r).with_cursor(CursorKind::Pointer)),
        a11y: Some(table_a11y),
        sub_a11y: sub_a11y.into(),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out.scroll_areas
        .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
            node,
            &bar,
            crate::scroll::ScrollPersistence::Ephemeral,
        ));
    if !control.disabled {
        for hit in bar_out.hits {
            out.sub_hits.push(hit);
        }
    }
    out
}


const DATA_TABLE_ACCEPTED_TYPES: &[DragTypeId] = &[DragTypeId::Files];

/// 泛型数据表行/容器标准 [`DropTarget`] 协商适配器。
#[derive(Clone, Debug, PartialEq)]
pub struct DataTableDropTarget {
    /// 目标行或容器稳定标识。
    pub target_id: DropTargetId,
    /// 目标展示名称（英文）。
    pub label: String,
    /// 高亮矩形。
    pub highlight_rect: Option<Rect>,
    /// 落点安全分级（默认 [`DropSafetyClass::Mutating`]）。
    pub safety: DropSafetyClass,
    /// 是否只读禁止投放。
    pub read_only: bool,
}

impl DataTableDropTarget {
    /// 创建数据表投放目标（默认 [`DropSafetyClass::Mutating`]）。
    #[must_use]
    pub fn new(target_id: DropTargetId, label: impl Into<String>) -> Self {
        Self {
            target_id,
            label: label.into(),
            highlight_rect: None,
            safety: DropSafetyClass::Mutating,
            read_only: false,
        }
    }
}

impl DropTarget for DataTableDropTarget {
    fn accepted_types(&self) -> &[DragTypeId] {
        DATA_TABLE_ACCEPTED_TYPES
    }

    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse {
        if payload.files().is_none_or(<[std::path::PathBuf]>::is_empty) {
            return DropResponse::Ignore;
        }
        if self.read_only {
            return DropResponse::Reject {
                reason: "Target table is read-only".to_owned(),
            };
        }
        let effect = resolve_file_drop_effect(ctx.modifiers, ctx.same_volume);
        DropResponse::Accept {
            effect,
            target_label: self.label.clone(),
            highlight_rect: self
                .highlight_rect
                .map(|r| [r.origin.x, r.origin.y, r.size.x, r.size.y]),
            safety: self.safety,
        }
    }
}

impl crate::skeleton::SkeletonDerivable for GenericDataTableDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let columns = self
            .columns
            .iter()
            .enumerate()
            .map(|(idx, col)| {
                let hint = if idx == 0 {
                    crate::skeleton::ColumnSkeletonHint::IconAndLabel
                } else {
                    crate::skeleton::ColumnSkeletonHint::TextLeft
                };
                crate::skeleton::SkeletonColumnSpec::new(col.width, hint)
            })
            .collect();
        let row_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.row_height);
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: 32.0,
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

    #[test]
    fn generic_data_table_sorts_resizes_and_filters_with_pinyin_and_shuangpin() {
        let mut cols = vec![
            DataColumnSpec::new("name", "Name", 160.0),
            DataColumnSpec::new("type", "Type", 100.0),
        ];
        let rows = vec![
            vec!["着色器_Uber.spv".into(), "SPV".into()], // lang-ok: pinyin/shuangpin matching sample
            vec!["材质球_PBR.mat".into(), "MAT".into()], // lang-ok: pinyin/shuangpin matching sample
            vec!["角色网格.glb".into(), "GLTF".into()], // lang-ok: pinyin/shuangpin matching sample
        ];

        let mut state = GenericDataTableState::new();
        state.set_filter_query("zsq"); // 全拼首字母匹配 "着色器"
        assert_eq!(state.resolve_visible_indices(&rows), vec![0]);

        state.set_filter_query("voseqi"); // 小鹤双拼匹配 "着色器"
        assert_eq!(state.resolve_visible_indices(&rows), vec![0]);

        state.set_filter_query("cdviqq"); // 小鹤双拼匹配 "材质球"
        assert_eq!(state.resolve_visible_indices(&rows), vec![1]);

        // 多词 AND + 连接符容错 + 高亮区间 + SearchBoxState 驱动入口
        let mut ext_search = SearchBoxState::new();
        ext_search.edit.set_text("zsq uberspv");
        assert_eq!(
            state.resolve_visible_indices_with_search_box(&rows, &ext_search),
            vec![0]
        );
        state.sync_from_search_box(&ext_search);
        let matches = state.resolve_visible_matches(&rows);
        assert_eq!(matches.len(), 1);
        assert!(!matches[0].cell_ranges.is_empty());

        state.set_filter_query("");
        state.cycle_sort(1); // 按 Type 升序：GLTF (2), MAT (1), SPV (0)
        assert_eq!(state.resolve_visible_indices(&rows), vec![2, 1, 0]);

        GenericDataTableState::resize_column(&mut cols, 0, -500.0);
        assert_eq!(cols[0].width, cols[0].min_width);
    }

    #[test]
    fn generic_data_table_overlay_scrollbar_stays_in_body_rect_and_emits_only_on_overflow() {
        use crate::scroll::{
            SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH, ScrollbarAxis, scrollbar_thumb_node,
            scrollbar_track_node,
        };
        use unbound_math::Vec2;

        let cols = vec![
            DataColumnSpec::new("id", "ID", 80.0),
            DataColumnSpec::new("name", "Name", 160.0),
        ];
        let rect = Rect::new(0.0, 0.0, 320.0, 200.0);
        let node = 42u64;
        let thumb_node = scrollbar_thumb_node(node, ScrollbarAxis::Vertical);
        let track_node = scrollbar_track_node(node, ScrollbarAxis::Vertical);

        // 未溢出：2 行（64px <= body 139px）不发射滚动条图元与命中区。
        let short_rows = vec![
            vec!["1".into(), "Alpha".into()],
            vec!["2".into(), "Beta".into()],
        ];
        let short_desc = GenericDataTableDesc::new(rect, cols.clone(), 4).with_rows(short_rows);
        let short_state = GenericDataTableState::new();
        let short_out = emit_generic_data_table(
            node,
            &short_desc,
            &short_state,
            ControlState::default(),
            &[],
        );
        assert!(short_out.sub_hits.is_empty());

        // 溢出：12 行（384px > body 139px）在数据区发射 2 个稳定槽位与轨道/滑块命中区。
        let tall_rows: Vec<Vec<String>> = (0..12)
            .map(|i| vec![format!("{i}"), format!("Row {i}")])
            .collect();
        let tall_desc = GenericDataTableDesc::new(rect, cols, 4).with_rows(tall_rows);
        let mut tall_state = GenericDataTableState::new();
        let idle_out =
            emit_generic_data_table(node, &tall_desc, &tall_state, ControlState::default(), &[]);
        assert_eq!(idle_out.primitives.len(), short_out.primitives.len() + 2);
        let track_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == track_node)
            .expect("generic data table track hit");
        let thumb_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == thumb_node)
            .expect("generic data table thumb hit");
        assert!(track_hit.bounds.origin.y >= tall_desc.header_rect().max().y);
        assert!(tall_desc.body_rect().contains_rect(&track_hit.bounds));
        assert!(tall_desc.body_rect().contains_rect(&thumb_hit.bounds));

        let n = idle_out.primitives.len();
        assert_eq!(idle_out.primitives[n - 2].opacity(), 0.0);
        assert!((idle_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);

        // 悬停展开为 6px 粗滑块与半透明轨道胶囊，图元总数恒定。
        tall_state.set_scrollbar_hovered(true);
        let hovered_out =
            emit_generic_data_table(node, &tall_desc, &tall_state, ControlState::default(), &[]);
        assert_eq!(hovered_out.primitives.len(), n);
        assert!(hovered_out.primitives[n - 2].opacity() > 0.0);
        assert!((hovered_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);

        // 点击轨道翻页与拖拽滑块。
        let track_click = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.max().y - 4.0);
        assert!(tall_state.reduce_scrollbar_pointer(
            &tall_desc,
            12,
            ScrollPointerEvent::Press(track_click)
        ));
        assert!(tall_state.scroll_offset_y > 0.0);

        let cur_thumb = tall_state.scrollbar_desc(&tall_desc, 12).thumb_rect();
        let drag_start = cur_thumb.center();
        assert!(tall_state.reduce_scrollbar_pointer(
            &tall_desc,
            12,
            ScrollPointerEvent::Press(drag_start)
        ));
        assert!(tall_state.is_dragging_scrollbar());
        assert!(tall_state.reduce_scrollbar_pointer(
            &tall_desc,
            12,
            ScrollPointerEvent::Drag(Vec2::new(drag_start.x, drag_start.y + 30.0))
        ));
        assert!(tall_state.reduce_scrollbar_pointer(&tall_desc, 12, ScrollPointerEvent::Release));
        assert!(!tall_state.is_dragging_scrollbar());
    }

    #[test]
    fn generic_data_table_virtualizes_10k_rows_and_supports_header_sort_resize_and_multiselect() {
        let cols = vec![
            DataColumnSpec::new("id", "ID", 100.0),
            DataColumnSpec::new("name", "Name", 200.0),
        ];
        let rows: Vec<Vec<String>> = (0..10_000)
            .map(|i| vec![format!("{i:05}"), format!("Item {i}")])
            .collect();
        let mut desc =
            GenericDataTableDesc::new(Rect::new(0.0, 0.0, 400.0, 360.0), cols, 10).with_rows(rows);
        let mut state = GenericDataTableState::new();

        // 万级数据仅发射可视行槽位图元，不随总行数膨胀。
        let out = emit_generic_data_table(99, &desc, &state, ControlState::default(), &[]);
        assert!(out.primitives.len() < 40);

        // 点击第 0 列表头触发升序排序。
        let col0_center = desc.header_column_rects()[0].center();
        assert_eq!(
            state.handle_pointer_press(&mut desc, col0_center, false, false),
            Some(DataTableEvent::Sorted {
                column: 0,
                direction: Some(SortDirection::Ascending),
            })
        );

        // 拖拽列分隔线调整列宽。
        let divider_x = desc.header_column_rects()[0].max().x;
        let divider_pos = Vec2::new(divider_x, desc.header_rect().center().y);
        state.handle_pointer_press(&mut desc, divider_pos, false, false);
        assert!(matches!(
            state.handle_pointer_move(&mut desc, Vec2::new(divider_pos.x + 24.0, divider_pos.y)),
            Some(DataTableEvent::ColumnResized { column: 0, .. })
        ));
        state.handle_pointer_release(&desc);

        // 键盘 Shift 多选与 PageDown / End 虚拟滚动。
        state.handle_key(&desc, DataTableKey::Home, false, false);
        state.handle_key(&desc, DataTableKey::Down, false, true);
        assert_eq!(state.selected_rows, vec![0, 1]);
        state.handle_key(&desc, DataTableKey::End, false, false);
        assert_eq!(state.focused_row, Some(9999));
        assert!(state.scroll_offset_y > 0.0);
    }

    #[test]
    fn generic_data_table_row_click_does_not_start_marquee_and_blank_marquee_tracks_scroll_modifiers_and_cancel()
     {
        let cols = vec![
            DataColumnSpec::new("id", "ID", 100.0),
            DataColumnSpec::new("name", "Name", 200.0),
        ];
        // 3 行数据（96px），表体高 299px，下方留有充足空白区。
        let rows: Vec<Vec<String>> = (0..3)
            .map(|i| vec![format!("{i}"), format!("Row {i}")])
            .collect();
        let mut desc =
            GenericDataTableDesc::new(Rect::new(0.0, 0.0, 400.0, 360.0), cols, 10).with_rows(rows);
        let mut state = GenericDataTableState::new();
        let body = desc.body_rect();

        // 1. 普通左键点中第 0 行后移动：只选中第 0 行，绝不误启框选。
        let row0_pos = Vec2::new(body.origin.x + 20.0, body.origin.y + 16.0);
        assert_eq!(
            state.handle_pointer_press(&mut desc, row0_pos, false, false),
            Some(DataTableEvent::SelectionChanged {
                selected_rows: vec![0],
            })
        );
        assert!(!state.is_marquee_pending());
        assert!(!state.is_marquee_active());
        assert_eq!(
            state.handle_pointer_move(
                &mut desc,
                Vec2::new(body.origin.x + 80.0, body.origin.y + 80.0)
            ),
            None
        );
        assert!(!state.is_marquee_active());
        assert_eq!(state.selected_rows, vec![0]);
        state.handle_pointer_release(&desc);

        // 2. 空白区按下 + Shift(Add) 框选第 1、2 行 -> 保留基线 [0]，合并为 [0, 1, 2]。
        let blank_pos = Vec2::new(body.origin.x + 20.0, body.origin.y + 140.0);
        state.handle_pointer_press_with_modifiers(&mut desc, blank_pos, false, false, true);
        assert!(state.is_marquee_pending());
        let drag_to_row1 = Vec2::new(body.origin.x + 120.0, body.origin.y + 40.0);
        assert_eq!(
            state.handle_pointer_move_with_modifiers(&mut desc, drag_to_row1, false, false, true),
            Some(DataTableEvent::SelectionChanged {
                selected_rows: vec![0, 1, 2],
            })
        );
        assert!(state.is_marquee_active());

        // 3. 指针静止时切为 Alt(Subtract) 模式 -> 基线 [0] 不受 [1, 2] 影响，结果回落至 [0]。
        assert_eq!(
            state.update_marquee_modifiers(&desc, true, false, false),
            Some(DataTableEvent::SelectionChanged {
                selected_rows: vec![0],
            })
        );

        // 4. 切为 Ctrl(Toggle) 并覆盖第 0..=2 行 -> 基线 [0] 反选后为 [1, 2]。
        assert_eq!(
            state.handle_pointer_move_with_modifiers(
                &mut desc,
                Vec2::new(body.origin.x + 120.0, body.origin.y + 10.0),
                false,
                true,
                false,
            ),
            Some(DataTableEvent::SelectionChanged {
                selected_rows: vec![1, 2],
            })
        );

        // 5. cancel_marquee() 无损回滚至起拖基线 [0]。
        assert_eq!(
            state.cancel_marquee(),
            Some(DataTableEvent::SelectionChanged {
                selected_rows: vec![0],
            })
        );
        assert_eq!(state.selected_rows, vec![0]);
        assert!(!state.is_marquee_active());
        assert!(!state.is_marquee_pending());

        // 6. 显式框选 + 滚动期间锚点采用内容坐标，滚动后视口投影随 scroll_offset_y 同步上移不漂移。
        let tall_rows: Vec<Vec<String>> = (0..30)
            .map(|i| vec![format!("{i}"), format!("Row {i}")])
            .collect();
        let tall_desc =
            GenericDataTableDesc::new(Rect::new(0.0, 0.0, 400.0, 360.0), desc.columns.clone(), 10)
                .with_rows(tall_rows);
        let anchor_vp = Vec2::new(body.origin.x + 10.0, body.origin.y + 80.0);
        state.begin_marquee(&tall_desc, anchor_vp, MarqueeMode::Replace);
        let drag_vp = Vec2::new(body.origin.x + 100.0, body.origin.y + 120.0);
        let mut tall_desc_mut = tall_desc.clone();
        let _ = state.handle_pointer_move(&mut tall_desc_mut, drag_vp);
        let before_content = state.marquee_content_rect().expect("active content rect");
        let before_vp = state
            .marquee_viewport_rect(&tall_desc)
            .expect("active vp rect");
        state.scroll_by(&tall_desc, 64.0, 30);
        let _ = state.sync_marquee_after_scroll(&tall_desc, drag_vp);
        let after_content = state
            .marquee_content_rect()
            .expect("content rect after scroll");
        let after_vp = state
            .marquee_viewport_rect(&tall_desc)
            .expect("vp rect after scroll");
        assert!((after_content.origin.y - before_content.origin.y).abs() < 1e-3);
        assert!(after_content.max().y > before_content.max().y + 60.0);
        assert!((after_vp.origin.y - (before_vp.origin.y - 64.0)).abs() < 1e-3);
    }

    #[test]
    fn generic_data_table_virtual_window_and_external_scroll_offset_drive_scroll_area_and_rows() {
        let cols = vec![
            DataColumnSpec::new("id", "ID", 80.0),
            DataColumnSpec::new("name", "Name", 160.0),
        ];
        // 仅向描述符提供 40..56 的窗口切片，但全量行数为 2000
        let sliced_rows: Vec<Vec<String>> = (40..56)
            .map(|i| vec![format!("{i}"), format!("Row_{i:04}")])
            .collect();
        let rect = Rect::new(0.0, 0.0, 400.0, 320.0);
        let scroll_y = 40.0 * 32.0;
        let desc = GenericDataTableDesc::new(rect, cols, 8)
            .with_rows(sliced_rows)
            .with_virtual_window(2_000, 40)
            .with_scroll_offset_y(scroll_y);

        // 控件内部 state.scroll_offset_y 保持 0.0，验证外部偏移完全生效
        let state = GenericDataTableState::new();
        assert_eq!(desc.effective_visible_len(&state), 2_000);
        assert_eq!(desc.effective_first_row_index(&state, 2_000), 40);

        let bar = state.scrollbar_desc(&desc, 2_000);
        assert!((bar.content_extent - 2_000.0 * 32.0).abs() < 0.5);
        assert!((bar.scroll_offset - scroll_y).abs() < 0.5);
        assert!(bar.is_overflowing());

        let out = emit_generic_data_table(77, &desc, &state, ControlState::default(), &[]);
        assert_eq!(out.scroll_areas.len(), 1);
        assert!(
            (out.scroll_areas[0].content_size.y - 2_000.0 * 32.0).abs() < 0.5,
            "ScrollableArea content height must reflect total_row_count"
        );

        let body = desc.body_rect();
        let hit = desc.hit_test_row(
            &state,
            Vec2::new(body.origin.x + 20.0, body.origin.y + 8.0),
            2_000,
        );
        assert_eq!(hit, Some(40), "First slot must hit logical row 40");
    }

    #[test]
    fn generic_data_table_emits_constant_selection_indicator_and_nav_selected() {
        use crate::selection_indicator::{
            SELECTION_INDICATOR_HEIGHT, SELECTION_INDICATOR_INSET_X,
            SELECTION_INDICATOR_OPACITY_DISABLED, SELECTION_INDICATOR_RADIUS,
            SELECTION_INDICATOR_WIDTH,
        };

        let cols = vec![
            DataColumnSpec::new("id", "ID", 80.0),
            DataColumnSpec::new("name", "Name", 160.0),
        ];
        let rows = vec![
            vec!["1".into(), "Alpha".into()],
            vec!["2".into(), "Beta".into()],
            vec!["3".into(), "Gamma".into()],
        ];
        let rect = Rect::new(10.0, 20.0, 320.0, 200.0);
        let desc = GenericDataTableDesc::new(rect, cols, 4).with_rows(rows);

        let empty_state = GenericDataTableState::new();
        let mut selected_state = GenericDataTableState::new();
        selected_state.selected_rows.push(1);
        selected_state.focused_row = Some(2);

        let unselected_out =
            emit_generic_data_table(88, &desc, &empty_state, ControlState::default(), &[]);
        let selected_out = emit_generic_data_table(
            88,
            &desc,
            &selected_state,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
        );
        let disabled_out = emit_generic_data_table(
            88,
            &desc,
            &selected_state,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
        );

        assert_eq!(
            unselected_out.primitives.len(),
            selected_out.primitives.len(),
            "selected and unselected states must keep constant primitive count"
        );
        assert_eq!(selected_out.primitives.len(), disabled_out.primitives.len());

        // 选中行底色由 Token::SELECTION 收敛为 Token::NAV_SELECTED。
        assert!(
            selected_out
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::NAV_SELECTED.raw()))
        );
        assert!(
            !selected_out
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::SELECTION.raw()))
        );

        // 4 个可见行槽位各自发射 1 个恒定指示条槽位，仅选中行可见（纯悬停焦点行不点亮）。
        let indicators: Vec<_> = selected_out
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
        let expected_x = rect.origin.x + 2.0 + SELECTION_INDICATOR_INSET_X;
        assert!((visible[0].local_pos[0] - expected_x).abs() < 1e-4);

        let disabled_visible: Vec<_> = disabled_out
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
