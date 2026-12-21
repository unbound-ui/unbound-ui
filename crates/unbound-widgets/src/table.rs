//! 虚拟化数据表格：描述符、行窗口、选区与输出器。
//!
//! 表格从不持有数据模型。[`TableDesc`] 描述列定义与固定行节奏；
//! [`TableState`] 持有滚动偏移、排序键与选中行集合。调用方将*可见*行连同塑形字形传给 [`emit_table`]，
//! 因此即使十万行数据集每帧也仅输出十几个行背景。
//!
//!
//!
//! 排序是一个*请求*而非原地变更：[`TableState::sort_by`] 翻转排序方向并返回它，
//! 由应用程序在下一帧前重排自身模型，从而避免行标识跟踪问题。
//!

use std::ops::Range;

use accesskit::Role;
use rustc_hash::FxHashSet;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, instance, outlined, surface};
use crate::scroll::{
    ScrollBarDesc, ScrollPointerEvent, ScrollState, ScrollViewDesc, emit_scrollbar,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 单元格内容的水平对齐方式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlignX {
    /// 前导对齐（左对齐）。
    #[default]
    Start,
    /// 居中对齐。
    Center,
    /// 末尾对齐（右对齐）。
    End,
}

impl AlignX {
    /// `width` 宽单元格在 `span` 宽列内的 x 偏移。
    #[must_use]
    pub fn offset(self, span: f32, width: f32) -> f32 {
        match self {
            Self::Start => 0.0,
            Self::Center => ((span - width) * 0.5).max(0.0),
            Self::End => (span - width).max(0.0),
        }
    }
}

/// 单列的排序方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDir {
    /// 升序（最小优先）。
    Ascending,
    /// 降序（最大优先）。
    Descending,
}

impl SortDir {
    /// 相反的排序方向。
    #[must_use]
    pub fn flip(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// 单列的布局策略。
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnSpec {
    /// 表头文本。
    pub title: String,
    /// 首选宽度。
    pub width: f32,
    /// 调整列宽时的最小允许宽度。
    pub min_width: f32,
    /// 用户是否可拖拽右边缘调整列宽。
    pub resizable: bool,
    /// 点击表头是否切换排序。
    pub sortable: bool,
    /// 列是否固定在左侧前导边缘。
    pub frozen: bool,
    /// 单元格对齐方式。
    pub align: AlignX,
}

impl ColumnSpec {
    /// 创建宽度为 `width`、可调整宽度且可排序的列。
    #[must_use]
    pub fn new(title: impl Into<String>, width: f32) -> Self {
        Self {
            title: title.into(),
            width: width.max(1.0),
            min_width: 48.0,
            resizable: true,
            sortable: true,
            frozen: false,
            align: AlignX::Start,
        }
    }

    /// 设置为右对齐（常用于数字）。
    #[must_use]
    pub fn right_aligned(mut self) -> Self {
        self.align = AlignX::End;
        self
    }

    /// 冻结在左侧前导边缘。
    #[must_use]
    pub fn frozen(mut self) -> Self {
        self.frozen = true;
        self
    }

    /// 设置自定义最小宽度。
    #[must_use]
    pub fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = min_width.max(1.0);
        self
    }
}

/// 表格的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TableDesc {
    /// 整个表格矩形（包含表头）。
    pub rect: Rect,
    /// 无障碍名称。
    pub label: String,
    /// 按视觉顺序排列的列列表。
    pub columns: Vec<ColumnSpec>,
    /// 表头高度。
    pub header_height: f32,
    /// 统一行高。
    pub row_height: f32,
    /// 是否启用斑马纹交替行背景。
    pub striped: bool,
    /// 可选左侧选中指示槽宽度（WinUI `TableView` 约 17px；默认 `0.0`）。
    pub gutter_width: f32,
    /// 是否绘制外框 1px 细描边与 WinUI 风格表头底色及列分隔线（默认 `false` 保持旧布局兼容）。
    pub show_border: bool,
    /// 可选显式稳定行业务键（与行索引一一对应，用于 `UiWidget` 运行时 FLIP 追踪）。
    pub row_keys: Vec<u64>,
    /// 绘制顺序键。
    pub z: u16,
}

impl TableDesc {
    /// 使用显式稳定行业务键生成虚拟化表格的声明式 FLIP 布局过渡快照
    /// （仅采样可见 [`RowWindow`]，自动携带滚动偏移防止滚动误触 FLIP）。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        state: &TableState,
        row_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let body = self.body_rect();
        let scroll_y = state.offset();
        let scroll_offset = unbound_math::Vec2::new(0.0, scroll_y);
        let row_count = state.row_count().max(row_keys.len());
        let window = state.window(self, row_count);
        let mut items = Vec::with_capacity(window.len());
        for row_idx in window.iter() {
            let screen_rect = self.row_rect(row_idx, scroll_y);
            let visible =
                screen_rect.max().y > body.origin.y && screen_rect.origin.y < body.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_rect,
                body.origin,
                scroll_offset,
            );
            // 严禁回退行视觉下标作为 FLIP 键：缺少稳定业务键的行显式跳过不参与 FLIP。
            let Some(&key) = row_keys.get(row_idx) else {
                continue;
            };
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: body,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 使用描述符内置稳定行业务键生成虚拟化表格的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &TableState,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(state, &self.row_keys)
    }

    /// 创建带 32 px 表头与 32 px 行高的表格。
    #[must_use]
    pub fn new(rect: Rect, columns: Vec<ColumnSpec>) -> Self {
        Self {
            rect,
            label: String::new(),
            columns,
            header_height: 32.0, // TableViewHeaderCellPaddingMedium（32px 行）
            row_height: 32.0,    // TableViewRowMinHeightMedium = 32
            striped: true,
            gutter_width: 0.0,
            show_border: false,
            row_keys: Vec::new(),
            z: 640,
        }
    }

    /// 绑定跨帧稳定的行业务键，供运行时 FLIP 布局过渡消费。
    #[must_use]
    pub fn with_row_keys(mut self, row_keys: Vec<u64>) -> Self {
        self.row_keys = row_keys;
        self
    }

    /// 设置无障碍名称。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 所有列的总宽度。
    #[must_use]
    pub fn total_width(&self) -> f32 {
        self.columns.iter().map(|column| column.width).sum()
    }

    /// 表头区域矩形。
    #[must_use]
    pub fn header_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.size.x,
            self.header_height,
        )
    }

    /// 表头下方的主体区域矩形。
    #[must_use]
    pub fn body_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + self.header_height,
            self.rect.size.x,
            (self.rect.size.y - self.header_height).max(0.0),
        )
    }

    /// 可用于显示行内容的可见高度。
    #[must_use]
    pub fn body_height(&self) -> f32 {
        self.body_rect().size.y
    }

    /// 主体区域可容纳的行数。
    #[must_use]
    pub fn visible_row_count(&self) -> usize {
        let rows = self.body_height() / self.row_height.max(1.0);
        rows.floor().max(0.0) as usize
    }

    /// 指定列相对于表格前导边缘的 x 偏移。
    #[must_use]
    pub fn column_x(&self, index: usize) -> f32 {
        self.gutter_width
            + self
                .columns
                .iter()
                .take(index)
                .map(|column| column.width)
                .sum::<f32>()
    }

    /// 单个表头单元格矩形。
    #[must_use]
    pub fn column_rect(&self, index: usize) -> Option<Rect> {
        let column = self.columns.get(index)?;
        Some(Rect::new(
            self.rect.origin.x + self.column_x(index),
            self.rect.origin.y,
            column.width,
            self.header_height,
        ))
    }

    /// 用户拖拽以调整第 `index` 列宽度的分隔条矩形。
    #[must_use]
    pub fn resize_handle(&self, index: usize) -> Option<Rect> {
        let column = self.columns.get(index)?;
        if !column.resizable {
            return None;
        }
        Some(Rect::new(
            self.rect.origin.x + self.column_x(index) + column.width - 3.0,
            self.rect.origin.y,
            6.0,
            self.rect.size.y,
        ))
    }

    /// 最后一个冻结列右边缘的 x 坐标。
    #[must_use]
    pub fn frozen_edge(&self) -> Option<f32> {
        self.columns
            .iter()
            .position(|column| !column.frozen)
            .map(|first_scrolling| self.column_x(first_scrolling))
            .filter(|_| self.columns.first().is_some_and(|column| column.frozen))
    }

    /// 计入 `scroll` 像素偏移后，指定行在主体区域中的矩形。
    #[must_use]
    pub fn row_rect(&self, row: usize, scroll: f32) -> Rect {
        let body = self.body_rect();
        Rect::new(
            body.origin.x,
            body.origin.y + row as f32 * self.row_height - scroll,
            body.size.x,
            self.row_height,
        )
    }
}

/// 当前处于视口内的行索引范围。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowWindow {
    /// 首个可见行（包含）。
    pub first: usize,
    /// 末尾可见行（不包含）。
    pub last: usize,
}

impl RowWindow {
    /// 窗口内的行数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.last.saturating_sub(self.first)
    }

    /// 窗口是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 迭代行索引。
    pub fn iter(&self) -> Range<usize> {
        self.first..self.last
    }
}

/// 表格的可变状态。
#[derive(Clone, Debug, Default)]
pub struct TableState {
    scroll: ScrollState,
    sort: Option<(usize, SortDir)>,
    selected: FxHashSet<usize>,
    widths: Vec<f32>,
    resizing: Option<(usize, f32, f32)>,
    total_rows: usize,
    scrollbar_hovered: bool,
    scrollbar_drag: Option<(f32, f32)>,
}

impl TableState {
    /// 创建未排序、无选区的初始表格状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 滚动状态引用。
    #[must_use]
    pub fn scroll(&self) -> &ScrollState {
        &self.scroll
    }

    /// 垂直滚动偏移量。
    #[must_use]
    pub fn offset(&self) -> f32 {
        self.scroll.offset().y
    }

    /// 记录总数据行数（供虚拟化场景仅传入可见行窗口时准确计算滚动条比例）。
    pub fn set_row_count(&mut self, row_count: usize) {
        self.total_rows = row_count;
    }

    /// 返回最近记录的总数据行数。
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.total_rows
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

    /// 构造严格限定在 `TableDesc::body_rect()` 内的垂直按需叠加滚动条描述符（绝不覆盖表头）。
    #[must_use]
    pub fn scrollbar_desc(&self, desc: &TableDesc, row_count: usize) -> ScrollBarDesc {
        let content = row_count as f32 * desc.row_height;
        let mut bar = ScrollBarDesc::vertical(desc.body_rect(), content, self.offset());
        bar.z = desc.z.saturating_add(6);
        bar.layer = CONTROL_LAYER;
        bar.hovered = self.scrollbar_hovered;
        bar.dragging = self.scrollbar_drag.is_some();
        bar
    }

    /// 归约作用于表格数据区垂直叠加滚动条的指针手势（滑块拖拽与点击轨道翻页）。
    pub fn reduce_scrollbar_pointer(
        &mut self,
        desc: &TableDesc,
        row_count: usize,
        event: ScrollPointerEvent,
    ) -> bool {
        self.total_rows = row_count;
        let content = row_count as f32 * desc.row_height;
        let view = ScrollViewDesc::new(desc.body_rect(), Vec2::new(0.0, content));
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.scrollbar_desc(desc, row_count);
                if !bar.is_overflowing() {
                    return false;
                }
                if bar.thumb_rect().contains_point(pos) {
                    self.scrollbar_drag = Some((pos.y, self.offset()));
                    self.scroll.reveal_scrollbar();
                    return true;
                }
                if let Some(next_y) = bar.jump_offset_for_track_click(pos) {
                    self.scroll.jump_to(&view, Vec2::new(0.0, next_y));
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.scrollbar_drag else {
                    return false;
                };
                let bar = self.scrollbar_desc(desc, row_count);
                if !bar.is_overflowing() {
                    return false;
                }
                let next_y = bar.offset_for_drag(start_offset, start_pointer, pos.y);
                self.scroll.jump_to(&view, Vec2::new(0.0, next_y));
                true
            }
            ScrollPointerEvent::Release => self.scrollbar_drag.take().is_some(),
        }
    }

    /// 按 `delta` 像素滚动并夹紧至内容范围。
    pub fn scroll_by(&mut self, desc: &TableDesc, row_count: usize, delta: f32) -> bool {
        self.total_rows = row_count;
        let content = row_count as f32 * desc.row_height;
        let view = ScrollViewDesc::new(desc.body_rect(), Vec2::new(0.0, content));
        let before = self.scroll.target();
        self.scroll.scroll_by(&view, Vec2::new(0.0, delta));
        self.scroll.target() != before
    }

    /// 在给定 [`MotionPolicy`] 下推进滚动动画。
    pub fn step(
        &mut self,
        desc: &TableDesc,
        row_count: usize,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> bool {
        self.total_rows = row_count;
        let content = row_count as f32 * desc.row_height;
        let view = ScrollViewDesc::new(desc.body_rect(), Vec2::new(0.0, content));
        self.scroll.step_with_policy(&view, dt, policy)
    }

    /// 当前处于视口内的行范围。
    #[must_use]
    pub fn window(&self, desc: &TableDesc, row_count: usize) -> RowWindow {
        if row_count == 0 || desc.body_height() <= 0.0 {
            return RowWindow { first: 0, last: 0 };
        }
        let row_height = desc.row_height.max(1.0);
        let offset = self.scroll.target().y.max(0.0);
        let first = (offset / row_height).floor() as usize;
        let first = first.min(row_count.saturating_sub(1));
        let rows = (desc.body_height() / row_height).ceil().max(1.0) as usize;
        RowWindow {
            first,
            last: (first + rows).min(row_count),
        }
    }

    /// 当前排序键。
    #[must_use]
    pub fn sort(&self) -> Option<(usize, SortDir)> {
        self.sort
    }

    /// 切换 `column` 列的排序方向并返回新方向。
    pub fn sort_by(&mut self, column: usize) -> Option<(usize, SortDir)> {
        self.sort = match self.sort {
            Some((active, direction)) if active == column => Some((column, direction.flip())),
            _ => Some((column, SortDir::Ascending)),
        };
        self.sort
    }

    /// 已选中的行集合。
    #[must_use]
    pub fn selected(&self) -> &FxHashSet<usize> {
        &self.selected
    }

    /// 查询 `row` 是否处于选中状态。
    #[must_use]
    pub fn is_selected(&self, row: usize) -> bool {
        self.selected.contains(&row)
    }

    /// 单选指定行并清空其余选区。
    pub fn select_row(&mut self, row: usize) {
        self.selected.clear();
        self.selected.insert(row);
    }

    /// 切换 `row` 的选中状态，不影响其余行。
    pub fn toggle_row(&mut self, row: usize) {
        if !self.selected.remove(&row) {
            self.selected.insert(row);
        }
    }

    /// 清空选区。
    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    /// 计入用户调整后的第 `index` 列有效宽度。
    #[must_use]
    pub fn column_width(&self, desc: &TableDesc, index: usize) -> f32 {
        self.widths
            .get(index)
            .copied()
            .or_else(|| desc.columns.get(index).map(|column| column.width))
            .unwrap_or(0.0)
    }

    /// 开始拖拽第 `index` 列的右边缘。
    pub fn begin_resize(&mut self, index: usize, x: f32, width: f32) {
        self.resizing = Some((index, x, width));
    }

    /// 更新列宽拖拽；返回宽度是否发生变化。
    pub fn resize_to(&mut self, desc: &TableDesc, x: f32) -> bool {
        let Some((index, origin, width)) = self.resizing else {
            return false;
        };
        let min = desc
            .columns
            .get(index)
            .map_or(16.0, |column| column.min_width);
        let next = (width + x - origin).max(min);
        if self.widths.len() <= index {
            self.widths.resize(index + 1, 0.0);
            for (slot, column) in self.widths.iter_mut().zip(&desc.columns) {
                if *slot <= 0.0 {
                    *slot = column.width;
                }
            }
        }
        let changed = (self.widths[index] - next).abs() > f32::EPSILON;
        self.widths[index] = next;
        changed
    }

    /// 结束列宽拖拽。
    pub fn end_resize(&mut self) {
        self.resizing = None;
    }

    /// 当前是否正在拖拽调整列宽。
    #[must_use]
    pub fn is_resizing(&self) -> bool {
        self.resizing.is_some()
    }
}

/// 表格绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableTokens {
    /// 表头表面背景。
    pub header: Token,
    /// 表头文本。
    pub header_text: Token,
    /// 主体数据行。
    pub row: Token,
    /// 交替主体数据行。
    pub row_alt: Token,
    /// 已选中行。
    pub selected: Token,
    /// 行与列分隔线。
    pub rule: Token,
    /// 冻结列分隔线。
    pub frozen_rule: Token,
    /// 主体文本。
    pub text: Token,
}

impl TableTokens {
    /// 标准配色集。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            header: Token::HEADER_BG,
            header_text: Token::TEXT_SECONDARY,
            row: Token::NONE, // TabularSurfaceRowBackground = SubtleFillColorTransparent
            row_alt: Token::CONTROL_FILL, // TabularSurfaceRowBackgroundAlternating（约 4% 白色）
            selected: Token::HOVER, // TabularSurfaceRowBackgroundSelected = SubtleFillColorSecondary
            rule: Token::DIVIDER,   // TabularSurfaceGridLine = DividerStrokeColorDefault
            frozen_rule: Token::OUTLINE_STRONG,
            text: Token::TEXT_PRIMARY,
        }
    }
}

/// 单个可见行及其已塑形的字形。
#[derive(Clone, Copy, Debug)]
pub struct TableRow<'a> {
    /// 模型中的行索引。
    pub index: usize,
    /// 调用方已定位好的单元格文本。
    pub glyphs: &'a [GlyphQuad],
}

/// 输出表头、可见行与无障碍网格。
#[must_use]
pub fn emit_table(
    node: u64,
    desc: &TableDesc,
    state: &TableState,
    rows: &[TableRow<'_>],
    header_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let tokens = TableTokens::standard();
    let mut primitives = Vec::with_capacity(6 + rows.len() * 4 + header_glyphs.len());
    let mut payloads = Vec::with_capacity(rows.len() + header_glyphs.len());

    if desc.show_border {
        primitives.push(outlined(
            desc.rect,
            0.0,
            Token::NONE,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            desc.z,
        ));
    }

    let header_fill = if desc.show_border {
        Token::HOVER
    } else {
        tokens.header
    };
    let header_bg_rect = if desc.show_border {
        Rect::new(
            desc.rect.origin.x + 1.0,
            desc.rect.origin.y + 1.0,
            (desc.rect.size.x - 2.0).max(0.0),
            (desc.header_height - 1.0).max(0.0),
        )
    } else {
        desc.header_rect()
    };
    primitives.push(surface(
        header_bg_rect,
        if desc.show_border { 0.0 } else { 4.0 },
        header_fill,
        desc.z,
    ));
    primitives.push(line(
        Rect::new(
            desc.rect.origin.x,
            desc.rect.origin.y + desc.header_height,
            desc.rect.size.x,
            1.0,
        ),
        tokens.rule,
        desc.z + 1,
    ));
    if desc.show_border {
        if desc.gutter_width > 0.0 {
            let gx = desc.rect.origin.x + desc.gutter_width;
            if gx < desc.rect.max().x - 1.0 {
                primitives.push(line(
                    Rect::new(
                        gx,
                        desc.rect.origin.y + 1.0,
                        1.0,
                        (desc.header_height - 1.0).max(0.0),
                    ),
                    tokens.rule,
                    desc.z + 1,
                ));
            }
        }
        for col_idx in 0..desc.columns.len() {
            let sep_x = desc.rect.origin.x + desc.column_x(col_idx) + desc.columns[col_idx].width;
            if sep_x < desc.rect.max().x - 1.0 {
                primitives.push(line(
                    Rect::new(
                        sep_x,
                        desc.rect.origin.y + 1.0,
                        1.0,
                        (desc.header_height - 1.0).max(0.0),
                    ),
                    tokens.rule,
                    desc.z + 1,
                ));
            }
        }
    }
    glyphs(
        header_glyphs,
        if desc.show_border {
            Token::TEXT_PRIMARY
        } else {
            tokens.header_text
        },
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let body = desc.body_rect();
    for row in rows {
        let rect = desc.row_rect(row.index, state.offset());
        if rect.origin.y + rect.size.y <= body.origin.y || rect.origin.y >= body.max().y {
            continue;
        }
        let clipped_h = (body.max().y - rect.origin.y).min(rect.size.y).max(0.0);
        let draw_rect = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, clipped_h);
        let base = if desc.striped && row.index % 2 == 1 {
            tokens.row_alt
        } else {
            tokens.row
        };
        primitives.push(surface(draw_rect, 0.0, base, desc.z));
        if state.is_selected(row.index) {
            if desc.gutter_width > 0.0 {
                let sel_rect = Rect::new(
                    draw_rect.origin.x + 1.0,
                    draw_rect.origin.y + 1.0,
                    (draw_rect.size.x - 2.0).max(0.0),
                    (draw_rect.size.y - 2.0).max(0.0),
                );
                primitives.push(surface(sel_rect, 0.0, tokens.selected, desc.z + 1));
                let pill_h = 16.0_f32.min((draw_rect.size.y - 6.0).max(0.0));
                let pill_y = draw_rect.origin.y + (draw_rect.size.y - pill_h) * 0.5;
                let pill_color = if control.disabled {
                    Token::SLIDER_THUMB_DISABLED
                } else {
                    Token::PRIMARY
                };
                primitives.push(surface(
                    Rect::new(draw_rect.origin.x + 3.0, pill_y, 3.0, pill_h),
                    1.5,
                    pill_color,
                    desc.z + 2,
                ));
            } else {
                primitives.push(surface(draw_rect, 0.0, tokens.selected, desc.z + 1));
            }
        }
        if rect.max().y <= body.max().y {
            primitives.push(line(
                Rect::new(rect.origin.x, rect.max().y - 1.0, rect.size.x, 1.0),
                tokens.rule,
                desc.z + 2,
            ));
        }
        glyphs(
            row.glyphs,
            tokens.text,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
    }

    if let Some(edge) = desc.frozen_edge() {
        primitives.push(line(
            Rect::new(
                desc.rect.origin.x + edge,
                desc.rect.origin.y,
                1.0,
                desc.rect.size.y,
            ),
            tokens.frozen_rule,
            desc.z + 4,
        ));
    }

    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, 0.0));

    // 按需叠加垂直滚动条：严格宿主在 `body_rect()` 内，绝不覆盖固定表头。
    let inferred_rows = rows
        .iter()
        .map(|row| row.index.saturating_add(1))
        .max()
        .unwrap_or(0)
        .max(rows.len());
    let total_rows = state.total_rows.max(inferred_rows);
    let mut bar = state.scrollbar_desc(desc, total_rows);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let bar_out = emit_scrollbar(node, &bar);
    primitives.extend(bar_out.output.primitives);

    let grid_label = if desc.label.trim().is_empty() {
        "Table".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::Grid, grid_label, desc.rect)
        .clickable()
        .with_size_of_set(rows.len());
    a11y.description = format!("{} × {} grid", rows.len(), desc.columns.len());
    a11y.disabled = control.disabled;
    if let Some(active_row) = state
        .selected
        .iter()
        .next()
        .copied()
        .filter(|&i| i < rows.len())
    {
        a11y = a11y.with_active_descendant(table_row_node(node, active_row));
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rect)
                .with_cursor(CursorKind::Default),
        ),
        a11y: Some(a11y),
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
        let mut col_x = desc.rect.origin.x + desc.gutter_width;
        let header_y = desc.rect.origin.y;
        let header_h = desc.header_height;
        for (col_idx, col) in desc.columns.iter().enumerate() {
            let w = col.width;
            let header_r = Rect::new(col_x, header_y, (w - 4.0).max(4.0), header_h);
            let h_key = column_header_node(node, col_idx);
            let col_title = if col.title.trim().is_empty() {
                format!("Column {}", col_idx + 1)
            } else {
                col.title.clone()
            };
            let mut header_a11y = A11yNode::new(Role::ColumnHeader, col_title.clone(), header_r)
                .clickable()
                .with_position_in_set(col_idx + 1, desc.columns.len());
            if let Some((sorted_col, dir)) = state.sort
                && sorted_col == col_idx
            {
                let dir_text = match dir {
                    SortDir::Ascending => "Sorted ascending",
                    SortDir::Descending => "Sorted descending",
                };
                header_a11y = header_a11y.with_description(dir_text);
            }
            out.with_sub_control(
                h_key,
                HitRegion::new(h_key, CONTROL_LAYER, u32::from(desc.z) + 2, header_r)
                    .with_cursor(CursorKind::Pointer),
                header_a11y,
                false,
            );
            let resize_r = Rect::new(col_x + w - 4.0, header_y, 8.0, header_h);
            let r_key = column_resize_node(node, col_idx);
            let splitter_a11y =
                A11yNode::new(Role::Splitter, format!("Resize {col_title}"), resize_r)
                    .with_focusable(true)
                    .with_actions(A11yActions::from_iter([
                        A11yAction::Focus,
                        A11yAction::Increment,
                        A11yAction::Decrement,
                    ]));
            out.with_sub_control(
                r_key,
                HitRegion::new(r_key, CONTROL_LAYER, u32::from(desc.z) + 3, resize_r)
                    .with_cursor(CursorKind::ResizeEastWest),
                splitter_a11y,
                false,
            );
            col_x += w;
        }
        for row in rows {
            let rect = desc.row_rect(row.index, state.offset());
            if rect.origin.y + rect.size.y <= desc.body_rect().origin.y
                || rect.origin.y >= desc.body_rect().max().y
            {
                continue;
            }
            let row_key = table_row_node(node, row.index);
            let mut row_a11y = A11yNode::new(Role::Row, format!("Row {}", row.index + 1), rect)
                .clickable()
                .with_position_in_set(row.index + 1, rows.len());
            row_a11y.selected = state.is_selected(row.index);
            out.with_sub_control(
                row_key,
                HitRegion::new(row_key, CONTROL_LAYER, u32::from(desc.z) + 1, rect)
                    .with_cursor(CursorKind::Pointer),
                row_a11y,
                false,
            );
        }
        for hit in bar_out.hits {
            out.sub_hits.push(hit);
        }
    }

    out
}

/// 列 `col` 表头的确定性子节点键。
#[must_use]
pub const fn column_header_node(base: u64, col: usize) -> u64 {
    base ^ (0x5442_4800_u64 | (col as u64 + 1))
}

/// 列 `col` 调整手柄的确定性子节点键。
#[must_use]
pub const fn column_resize_node(base: u64, col: usize) -> u64 {
    base ^ (0x5442_5200_u64 | (col as u64 + 1))
}

/// 行 `index` 的确定性子节点键。
#[must_use]
pub const fn table_row_node(base: u64, index: usize) -> u64 {
    base ^ (0x5442_5700_u64 | (index as u64 + 1))
}

/// 实心线段图元。
fn line(rect: Rect, color: Token, z: u16) -> GpuPrimitiveInstance {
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

impl crate::skeleton::SkeletonDerivable for TableDesc {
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
                    AlignX::End => crate::skeleton::ColumnSkeletonHint::TextRight,
                    AlignX::Start | AlignX::Center => {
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
            .unwrap_or(self.row_height);
        let leading_checkbox_width = if self.gutter_width.is_finite() && self.gutter_width > 0.0 {
            self.gutter_width
        } else {
            0.0
        };
        crate::skeleton::SkeletonPreset::Table {
            columns,
            header_height: self.header_height,
            row_height,
            leading_checkbox_width,
            show_header: viewport.show_header.unwrap_or(true),
            gap: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WidgetHarness;

    fn desc() -> TableDesc {
        TableDesc::new(
            Rect::new(0.0, 0.0, 320.0, 200.0),
            vec![
                ColumnSpec::new("Name", 160.0),
                ColumnSpec::new("Size", 80.0).right_aligned(),
                ColumnSpec::new("Date", 80.0),
            ],
        )
        .with_label("Files")
    }

    impl crate::WidgetDesc for TableDesc {
        fn rect(&self) -> Rect {
            self.rect
        }

        fn key(&self) -> u64 {
            7
        }

        fn emit(&self, state: ControlState, glyphs: &mut [GlyphQuad]) -> WidgetOutput {
            emit_table(7, self, &TableState::new(), &[], glyphs, state)
        }
    }

    #[test]
    fn columns_are_laid_out_end_to_end() {
        let desc = desc();
        assert_eq!(desc.total_width(), 320.0);
        assert_eq!(desc.column_x(0), 0.0);
        assert_eq!(desc.column_x(1), 160.0);
        assert_eq!(desc.column_rect(2).unwrap().origin.x, 240.0);
    }

    #[test]
    fn the_window_follows_the_scroll_offset() {
        let desc = desc();
        let mut state = TableState::new();
        assert_eq!(state.window(&desc, 100), RowWindow { first: 0, last: 6 });
        state.scroll_by(&desc, 100, 10.0 * desc.row_height);
        let window = state.window(&desc, 100);
        assert_eq!(window.first, 10);
        assert_eq!(window.last, 16);
    }

    #[test]
    fn sorting_toggles_direction() {
        let mut state = TableState::new();
        assert_eq!(state.sort(), None);
        assert_eq!(state.sort_by(1), Some((1, SortDir::Ascending)));
        assert_eq!(state.sort_by(1), Some((1, SortDir::Descending)));
        assert_eq!(state.sort_by(2), Some((2, SortDir::Ascending)));
    }

    #[test]
    fn selection_is_exclusive_or_toggleable() {
        let mut state = TableState::new();
        state.select_row(3);
        assert!(state.is_selected(3));
        state.toggle_row(4);
        assert_eq!(state.selected().len(), 2);
        state.select_row(5);
        assert_eq!(state.selected().len(), 1);
        assert!(state.is_selected(5));
    }

    #[test]
    fn resizing_respects_the_minimum_width() {
        let desc = desc();
        let mut state = TableState::new();
        state.begin_resize(0, 160.0, 160.0);
        assert!(state.resize_to(&desc, 190.0));
        assert_eq!(state.column_width(&desc, 0), 190.0);
        state.end_resize();
        assert!(!state.is_resizing());
        state.begin_resize(0, 0.0, 190.0);
        state.resize_to(&desc, -500.0);
        assert_eq!(state.column_width(&desc, 0), 48.0);
    }

    #[test]
    fn the_frozen_edge_sits_after_the_last_frozen_column() {
        let desc = TableDesc::new(
            Rect::new(0.0, 0.0, 300.0, 100.0),
            vec![
                ColumnSpec::new("A", 100.0).frozen(),
                ColumnSpec::new("B", 100.0).frozen(),
                ColumnSpec::new("C", 100.0),
            ],
        );
        assert_eq!(desc.frozen_edge(), Some(200.0));
    }

    #[test]
    fn the_emitter_reports_a_grid_and_paints_rows() {
        let desc = desc();
        let state = TableState::new();
        let row = [TableRow {
            index: 0,
            glyphs: &[],
        }];
        let output = emit_table(7, &desc, &state, &row, &[], ControlState::default());
        let a11y = output.a11y.expect("grid");
        assert_eq!(a11y.role, Role::Grid);
        assert_eq!(a11y.description, "1 × 3 grid");
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Default))
        );
        let harness = WidgetHarness::new(desc.clone(), Vec::new());
        assert!(!harness.output.primitives.is_empty());
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let state = TableState::new();
        let row = [TableRow {
            index: 0,
            glyphs: &[],
        }];
        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let output = emit_table(7, &desc, &state, &row, &[], control);
                        counts.push(output.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn table_overlay_scrollbar_stays_in_body_rect_and_emits_only_on_overflow() {
        use crate::scroll::{
            SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH, ScrollbarAxis, scrollbar_thumb_node,
            scrollbar_track_node,
        };

        let desc = desc();
        let node = 7u64;
        let thumb_node = scrollbar_thumb_node(node, ScrollbarAxis::Vertical);
        let track_node = scrollbar_track_node(node, ScrollbarAxis::Vertical);

        // 未溢出：2 行（64px <= body 168px）不发射滚动条图元与命中区。
        let short_rows = [
            TableRow {
                index: 0,
                glyphs: &[],
            },
            TableRow {
                index: 1,
                glyphs: &[],
            },
        ];
        let short_state = TableState::new();
        let short_out = emit_table(
            node,
            &desc,
            &short_state,
            &short_rows,
            &[],
            ControlState::default(),
        );
        assert!(
            !short_out
                .sub_hits
                .iter()
                .any(|h| h.node == thumb_node || h.node == track_node)
        );

        // 溢出：20 行（640px > body 168px）在 body_rect 内发射 2 个稳定槽位与轨道/滑块命中区。
        let tall_rows: Vec<TableRow<'_>> = (0..20)
            .map(|index| TableRow { index, glyphs: &[] })
            .collect();
        let mut tall_state = TableState::new();
        let idle_out = emit_table(
            node,
            &desc,
            &tall_state,
            &tall_rows,
            &[],
            ControlState::default(),
        );
        let track_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == track_node)
            .expect("table vertical track hit");
        let thumb_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == thumb_node)
            .expect("table vertical thumb hit");
        // 严格限定在 body_rect 内，绝不覆盖表头。
        assert!(track_hit.bounds.origin.y >= desc.header_rect().max().y);
        assert!(desc.body_rect().contains_rect(&track_hit.bounds));
        assert!(desc.body_rect().contains_rect(&thumb_hit.bounds));

        let n = idle_out.primitives.len();
        assert_eq!(idle_out.primitives[n - 2].opacity(), 0.0);
        assert!((idle_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);

        // 悬停展开为 6px 粗滑块 + 半透明轨道胶囊，且图元总数不变。
        tall_state.set_scrollbar_hovered(true);
        let hovered_out = emit_table(
            node,
            &desc,
            &tall_state,
            &tall_rows,
            &[],
            ControlState::default(),
        );
        assert_eq!(hovered_out.primitives.len(), n);
        assert!(hovered_out.primitives[n - 2].opacity() > 0.0);
        assert!((hovered_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);

        // 点击轨道翻页与拖拽滑块。
        let track_click = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.max().y - 4.0);
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            20,
            ScrollPointerEvent::Press(track_click)
        ));
        assert!(tall_state.scroll().target().y > 0.0);

        let cur_thumb = tall_state.scrollbar_desc(&desc, 20).thumb_rect();
        let drag_start = cur_thumb.center();
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            20,
            ScrollPointerEvent::Press(drag_start)
        ));
        assert!(tall_state.is_dragging_scrollbar());
        assert!(tall_state.reduce_scrollbar_pointer(
            &desc,
            20,
            ScrollPointerEvent::Drag(Vec2::new(drag_start.x, drag_start.y + 36.0))
        ));
        assert!(tall_state.offset() > 0.0);
        assert!(tall_state.reduce_scrollbar_pointer(&desc, 20, ScrollPointerEvent::Release));
        assert!(!tall_state.is_dragging_scrollbar());
    }
}
