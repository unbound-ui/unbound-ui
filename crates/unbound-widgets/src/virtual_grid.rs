//! 二维等格虚拟化网格容器（`VirtualGrid`）。
//!
//! 补齐 `virtual_views` 体系中的固定行高二维等格虚拟化能力：根据容器宽度、
//! 固定/最小列宽、行高、行列间距与滚动偏移，以 O(1) 复杂度计算可见行区间与单元格矩形，
//! 仅发射视口 + `overscan` 范围内的可见单元格，支撑万级缩略图墙的 O(1) 帧开销，
//! 并在容器宽度变化触发列数重排时保持锚点/焦点项的相对滚动位置稳定。

use std::ops::Range;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuClipNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::scroll::{ScrollBarDesc, ScrollPointerEvent, emit_scrollbar};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, SceneCollector, WidgetOutput};
use unbound_math::Vec2;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};

/// 虚拟网格单个可见单元格的确定性子节点 ID。
#[must_use]
pub const fn virtual_grid_cell_node(node: u64, item_index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA500 ^ (item_index as u64)
}

/// 容器圆角半径（对齐 WinUI `ControlCornerRadius = 4`）。
const GRID_RADIUS: f32 = 4.0;

/// 列宽计算策略。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GridColumnSizing {
    /// 固定列宽，根据容器可用宽度向下取整计算列数。
    Fixed(f32),
    /// 最小列宽，自动填满容器宽度并在不小于最小列宽的前提下尽可能多排布列。
    MinWidth(f32),
}

impl Default for GridColumnSizing {
    fn default() -> Self {
        Self::MinWidth(140.0)
    }
}

/// 单帧可见窗口计算结果（O(1) 计算）。
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualGridWindow {
    /// 当前生效列数（至少为 1）。
    pub columns: usize,
    /// 总行数。
    pub total_rows: usize,
    /// 实际单列宽度（像素）。
    pub cell_width: f32,
    /// 可见行区间（含 `overscan`，左闭右开）。
    pub row_range: Range<usize>,
    /// 可见条目索引区间（左闭右开，已按 `item_count` 截断）。
    pub item_range: Range<usize>,
    /// 整个虚拟网格的内容总高度（像素）。
    pub total_height: f32,
}

impl VirtualGridWindow {
    /// 当前窗口内实际需要发射的可见单元格数量。
    #[must_use]
    pub fn visible_count(&self) -> usize {
        self.item_range.len()
    }
}

/// 二维等格虚拟化网格描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualGridDesc {
    /// 视口容器矩形。
    pub rect: Rect,
    /// 总条目数（支持万级/十万级规模）。
    pub item_count: usize,
    /// 列宽策略（固定列宽或自适应最小列宽）。
    pub column_sizing: GridColumnSizing,
    /// 单个单元格固定高度（像素）。
    pub row_height: f32,
    /// 列间距（像素）。
    pub column_gap: f32,
    /// 行间距（像素）。
    pub row_gap: f32,
    /// 容器内边距（像素）。
    pub padding: f32,
    /// 视口上下额外预渲染的缓冲行数（默认 `1`）。
    pub overscan_rows: usize,
    /// 无障碍标签。
    pub label: String,
    /// 可选条目级无障碍名称（按条目索引对齐；缺失时基于网格名称与 1-based 序号派生）。
    pub item_labels: Vec<String>,
    /// 可选显式稳定业务键（按条目索引对齐，优先于 `item_labels` 供 `UiWidget` 运行时 FLIP 追踪）。
    pub item_keys: Vec<u64>,
    /// 绘制 z-index。
    pub z: u16,
}

impl VirtualGridDesc {
    /// 创建默认二维等格虚拟化网格描述符。
    #[must_use]
    pub fn new(rect: Rect, item_count: usize) -> Self {
        Self {
            rect,
            item_count,
            column_sizing: GridColumnSizing::default(),
            row_height: 120.0,
            column_gap: 8.0,
            row_gap: 8.0,
            padding: 8.0,
            overscan_rows: 1,
            label: "Virtual Grid".to_owned(),
            item_labels: Vec::new(),
            item_keys: Vec::new(),
            z: 20,
        }
    }

    /// 绑定跨帧稳定的条目业务键，供运行时 FLIP 布局过渡消费。
    #[must_use]
    pub fn with_item_keys(mut self, item_keys: Vec<u64>) -> Self {
        self.item_keys = item_keys;
        self
    }

    /// 设置条目级无障碍名称列表。
    #[must_use]
    pub fn with_item_labels(mut self, labels: Vec<String>) -> Self {
        self.item_labels = labels;
        self
    }

    /// 设置列宽计算策略。
    #[must_use]
    pub const fn with_column_sizing(mut self, sizing: GridColumnSizing) -> Self {
        self.column_sizing = sizing;
        self
    }

    /// 设置行高。
    #[must_use]
    pub fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = if row_height.is_finite() {
            row_height.max(16.0)
        } else {
            16.0
        };
        self
    }

    /// 设置行列间距。
    #[must_use]
    pub fn with_gaps(mut self, column_gap: f32, row_gap: f32) -> Self {
        self.column_gap = if column_gap.is_finite() {
            column_gap.max(0.0)
        } else {
            0.0
        };
        self.row_gap = if row_gap.is_finite() {
            row_gap.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// 设置预渲染缓冲行数。
    #[must_use]
    pub const fn with_overscan_rows(mut self, overscan_rows: usize) -> Self {
        self.overscan_rows = overscan_rows;
        self
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 根据当前容器宽度计算列数与实际单元格宽度（O(1)）。
    #[must_use]
    pub fn layout_columns(&self) -> (usize, f32) {
        let pad = if self.padding.is_finite() {
            self.padding.max(0.0)
        } else {
            0.0
        };
        let col_gap = if self.column_gap.is_finite() {
            self.column_gap.max(0.0)
        } else {
            0.0
        };
        let rect_w = if self.rect.width().is_finite() {
            self.rect.width()
        } else {
            0.0
        };
        let inner_w = (rect_w - pad * 2.0).max(16.0);
        match self.column_sizing {
            GridColumnSizing::Fixed(col_w) => {
                let w = if col_w.is_finite() {
                    col_w.max(16.0)
                } else {
                    16.0
                };
                let stride = (w + col_gap).max(16.0);
                let cols_f = ((inner_w + col_gap) / stride).floor();
                let cols = if cols_f.is_finite() && cols_f >= 1.0 {
                    cols_f as usize
                } else {
                    1
                };
                (cols, w.min(inner_w))
            }
            GridColumnSizing::MinWidth(min_w) => {
                let mw = if min_w.is_finite() {
                    min_w.max(16.0)
                } else {
                    16.0
                };
                let stride = (mw + col_gap).max(16.0);
                let cols_f = ((inner_w + col_gap) / stride).floor();
                let cols = if cols_f.is_finite() && cols_f >= 1.0 {
                    cols_f as usize
                } else {
                    1
                };
                let actual_w = ((inner_w - col_gap * (cols.saturating_sub(1) as f32))
                    / cols as f32)
                    .max(16.0);
                (cols, actual_w)
            }
        }
    }

    /// 单行步距（行高 + 行间距）。
    #[must_use]
    pub fn row_stride(&self) -> f32 {
        let rh = if self.row_height.is_finite() {
            self.row_height.max(1.0)
        } else {
            16.0
        };
        let rg = if self.row_gap.is_finite() {
            self.row_gap.max(0.0)
        } else {
            0.0
        };
        let stride = rh + rg;
        if stride.is_finite() {
            stride.max(1.0)
        } else {
            16.0
        }
    }

    /// 总行数。
    #[must_use]
    pub fn total_rows(&self) -> usize {
        if self.item_count == 0 {
            return 0;
        }
        let (cols, _) = self.layout_columns();
        self.item_count.div_ceil(cols)
    }

    /// 虚拟内容总高度（含上下内边距）。
    #[must_use]
    pub fn total_height(&self) -> f32 {
        let pad = if self.padding.is_finite() {
            self.padding.max(0.0)
        } else {
            0.0
        };
        let rows = self.total_rows();
        if rows == 0 {
            return pad * 2.0;
        }
        let rh = if self.row_height.is_finite() {
            self.row_height.max(1.0)
        } else {
            16.0
        };
        let rg = if self.row_gap.is_finite() {
            self.row_gap.max(0.0)
        } else {
            0.0
        };
        let height = f64::from(pad) * 2.0
            + rows as f64 * f64::from(rh)
            + rows.saturating_sub(1) as f64 * f64::from(rg);
        height.min(f64::from(f32::MAX)) as f32
    }

    /// 最大合法垂直滚动偏移。
    #[must_use]
    pub fn max_scroll_y(&self) -> f32 {
        let vh = if self.rect.height().is_finite() {
            self.rect.height().max(0.0)
        } else {
            0.0
        };
        let max_scroll = self.total_height() - vh;
        if max_scroll.is_finite() {
            max_scroll.max(0.0)
        } else {
            0.0
        }
    }

    /// 以 O(1) 复杂度计算当前垂直滚动位置对应的可见窗口。
    #[must_use]
    pub fn window(&self, scroll_y: f32) -> VirtualGridWindow {
        let (columns, cell_width) = self.layout_columns();
        let total_rows = if self.item_count == 0 {
            0
        } else {
            self.item_count.div_ceil(columns)
        };
        let total_height = self.total_height();
        if total_rows == 0 {
            return VirtualGridWindow {
                columns,
                total_rows: 0,
                cell_width,
                row_range: 0..0,
                item_range: 0..0,
                total_height,
            };
        }

        let pad = if self.padding.is_finite() {
            self.padding.max(0.0)
        } else {
            0.0
        };
        let vh = if self.rect.height().is_finite() {
            self.rect.height().max(0.0)
        } else {
            0.0
        };
        let max_scroll = self.max_scroll_y();
        let clamped_scroll = if scroll_y.is_finite() {
            scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let stride = self.row_stride();
        let first_visible = ((clamped_scroll - pad).max(0.0) / stride).floor() as usize;
        let last_visible =
            (((clamped_scroll + vh - pad).max(0.0) / stride).ceil() as usize).min(total_rows);

        let start_row = first_visible
            .saturating_sub(self.overscan_rows)
            .min(total_rows);
        let end_row = last_visible
            .saturating_add(self.overscan_rows)
            .min(total_rows);
        let start_item = start_row.saturating_mul(columns).min(self.item_count);
        let end_item = end_row.saturating_mul(columns).min(self.item_count);

        VirtualGridWindow {
            columns,
            total_rows,
            cell_width,
            row_range: start_row..end_row,
            item_range: start_item..end_item,
            total_height,
        }
    }

    /// 生成虚拟化二维网格的声明式 FLIP 布局过渡快照（仅采样可见窗 + overscan，使用稳定业务键，
    /// 绝不使用环形槽位下标，并自动携带 `scroll_y` 防止滚动误触 FLIP）。
    #[must_use]
    pub fn layout_transition_snapshot_with_keys(
        &self,
        state: &VirtualGridState,
        item_keys: &[u64],
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let win = self.window(state.scroll_y);
        let scroll_offset = unbound_math::Vec2::new(0.0, state.scroll_y);
        let mut items = Vec::with_capacity(win.visible_count());
        for idx in win.item_range {
            let Some(screen_rect) = self.cell_rect(idx, state.scroll_y) else {
                continue;
            };
            let visible = screen_rect.max().y > self.rect.origin.y
                && screen_rect.origin.y < self.rect.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_rect,
                self.rect.origin,
                scroll_offset,
            );
            // 严禁回退虚拟化槽位或视觉下标作为 FLIP 键：无显式键且无标签时跳过不参与 FLIP。
            let key = if let Some(&k) = item_keys.get(idx) {
                k
            } else if let Some(label) = self.item_labels.get(idx) {
                crate::layout_transition::stable_layout_item_key("virtual_grid", label)
            } else {
                continue;
            };
            items.push(unbound_anim::LayoutItemSnapshot::new(
                key, local_rect, visible,
            ));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: self.rect,
            scroll_offset,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::new(
                state.scrollbar_drag.is_some(),
                0,
            ),
        }
    }

    /// 生成虚拟化二维网格的声明式 FLIP 布局过渡快照。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &VirtualGridState,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        self.layout_transition_snapshot_with_keys(state, &self.item_keys)
    }

    /// 计算第 `index` 个单元格在视口坐标系中的绘制矩形（已扣除 `scroll_y`）。
    #[must_use]
    pub fn cell_rect(&self, index: usize, scroll_y: f32) -> Option<Rect> {
        if index >= self.item_count {
            return None;
        }
        let (columns, cell_width) = self.layout_columns();
        let pad = if self.padding.is_finite() {
            self.padding.max(0.0)
        } else {
            0.0
        };
        let col_gap = if self.column_gap.is_finite() {
            self.column_gap.max(0.0)
        } else {
            0.0
        };
        let max_scroll = self.max_scroll_y();
        let safe_scroll = if scroll_y.is_finite() {
            scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let row = index / columns;
        let col = index % columns;
        let x = self.rect.origin.x + pad + col as f32 * (cell_width + col_gap);
        let y = self.rect.origin.y + pad + row as f32 * self.row_stride() - safe_scroll;
        Some(Rect::new(x, y, cell_width, self.row_height))
    }

    /// 生成对齐容器视口矩形的 GPU 裁剪节点（供 [`SceneCollector::push_clip`] 使用）。
    #[must_use]
    pub fn clip_node(&self) -> GpuClipNode {
        GpuClipNode::from_aabb(self.rect.to_min_max_array())
    }
}

/// 二维虚拟网格交互与滚动状态机。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VirtualGridState {
    /// 当前垂直滚动偏移（像素）。
    pub scroll_y: f32,
    /// 当前键盘焦点所在条目索引。
    pub focused_index: Option<usize>,
    /// 当前选中条目索引。
    pub selected_index: Option<usize>,
    /// 最近一次布局计算得到的列数（用于检测容器缩放导致的列数重排）。
    last_columns: usize,
    /// 指针是否悬停在按需叠加滚动条热区上。
    scrollbar_hovered: bool,
    /// 滚动条滑块拖拽起始快照 `(start_pointer_y, start_scroll_y)`。
    scrollbar_drag: Option<(f32, f32)>,
}

impl VirtualGridState {
    /// 创建默认虚拟网格状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 滚动指定增量（正值向下，负值向上），自动钳制至合法区间。
    pub fn scroll_by(&mut self, delta_y: f32, desc: &VirtualGridDesc) {
        self.scroll_y = (self.scroll_y + delta_y).clamp(0.0, desc.max_scroll_y());
    }

    /// 直接设置滚动偏移（自动钳制）。
    pub fn set_scroll_y(&mut self, scroll_y: f32, desc: &VirtualGridDesc) {
        self.scroll_y = scroll_y.clamp(0.0, desc.max_scroll_y());
    }

    /// 选中并聚焦指定条目，并确保其滚动入镜。
    pub fn select(&mut self, index: usize, desc: &VirtualGridDesc) -> bool {
        if index >= desc.item_count {
            return false;
        }
        self.selected_index = Some(index);
        self.focused_index = Some(index);
        self.ensure_visible(index, desc);
        true
    }

    /// 当容器宽度变化导致列数重排时，保持焦点/选中项或视口顶部锚点项的相对滚动位置稳定，
    /// 避免跳屏与定位漂移。
    pub fn sync_layout(&mut self, desc: &VirtualGridDesc) {
        let (new_cols, _) = desc.layout_columns();
        let stride = desc.row_stride();

        if self.last_columns > 0 && self.last_columns != new_cols && desc.item_count > 0 {
            let old_cols = self.last_columns;
            let anchor_index = self
                .focused_index
                .or(self.selected_index)
                .unwrap_or_else(|| {
                    let top_row =
                        ((self.scroll_y - desc.padding).max(0.0) / stride).floor() as usize;
                    (top_row * old_cols).min(desc.item_count - 1)
                })
                .min(desc.item_count - 1);

            let old_row = anchor_index / old_cols;
            let old_top = desc.padding + old_row as f32 * stride;
            let relative_offset = old_top - self.scroll_y;

            let new_row = anchor_index / new_cols;
            let new_top = desc.padding + new_row as f32 * stride;
            self.scroll_y = (new_top - relative_offset).clamp(0.0, desc.max_scroll_y());
        } else {
            self.scroll_y = self.scroll_y.clamp(0.0, desc.max_scroll_y());
        }

        if desc.item_count == 0 {
            self.focused_index = None;
            self.selected_index = None;
        } else {
            if let Some(f) = self.focused_index {
                if f >= desc.item_count {
                    self.focused_index = Some(desc.item_count - 1);
                }
            }
            if let Some(s) = self.selected_index {
                if s >= desc.item_count {
                    self.selected_index = Some(desc.item_count - 1);
                }
            }
        }
        self.last_columns = new_cols;
    }

    /// 将指定条目滚动到视口可见区域内。
    pub fn ensure_visible(&mut self, index: usize, desc: &VirtualGridDesc) {
        if index >= desc.item_count {
            return;
        }
        let (cols, _) = desc.layout_columns();
        let row = index / cols;
        let stride = desc.row_stride();
        let item_top = desc.padding + row as f32 * stride;
        let item_bottom = item_top + desc.row_height;
        let view_top = self.scroll_y;
        let view_bottom = self.scroll_y + desc.rect.height();

        if item_top < view_top {
            self.scroll_y = item_top.clamp(0.0, desc.max_scroll_y());
        } else if item_bottom > view_bottom {
            self.scroll_y = (item_bottom - desc.rect.height()).clamp(0.0, desc.max_scroll_y());
        }
    }

    /// 响应二维网格键盘导航（`ArrowLeft/Right/Up/Down`、`Home/End`、`PageUp/PageDown`）并自动滚动入镜。
    pub fn handle_named_key(&mut self, key: &str, desc: &VirtualGridDesc) -> bool {
        if desc.item_count == 0 {
            return false;
        }
        let (cols, _) = desc.layout_columns();
        let last = desc.item_count - 1;
        let current = self
            .focused_index
            .or(self.selected_index)
            .unwrap_or(0)
            .min(last);
        let page_rows = ((desc.rect.height() / desc.row_stride()).floor() as usize).max(1);
        let page_items = page_rows.saturating_mul(cols);

        let next = match key {
            "ArrowLeft" => current.saturating_sub(1),
            "ArrowRight" => (current + 1).min(last),
            "ArrowUp" => current.saturating_sub(cols),
            "ArrowDown" => (current + cols).min(last),
            "Home" => 0,
            "End" => last,
            "PageUp" => current.saturating_sub(page_items),
            "PageDown" => (current + page_items).min(last),
            "Enter" | "Space" => {
                self.selected_index = Some(current);
                self.focused_index = Some(current);
                return true;
            }
            _ => return false,
        };

        self.focused_index = Some(next);
        self.selected_index = Some(next);
        self.ensure_visible(next, desc);
        true
    }

    /// 处理已解析的命令事件（二维网格导航与确认激活）。
    pub fn handle_command(
        &mut self,
        id: &unbound_input::CommandId,
        desc: &VirtualGridDesc,
    ) -> bool {
        if desc.item_count == 0 {
            return false;
        }
        let cmd = id.as_str();
        let action = if cmd == unbound_input::commands::builtin_commands::NAV_LEFT {
            unbound_input::NavAction::Left
        } else if cmd == unbound_input::commands::builtin_commands::NAV_RIGHT {
            unbound_input::NavAction::Right
        } else if cmd == unbound_input::commands::builtin_commands::NAV_UP {
            unbound_input::NavAction::Up
        } else if cmd == unbound_input::commands::builtin_commands::NAV_DOWN {
            unbound_input::NavAction::Down
        } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
            unbound_input::NavAction::Home
        } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
            unbound_input::NavAction::End
        } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_UP {
            unbound_input::NavAction::PageUp
        } else if cmd == unbound_input::commands::builtin_commands::NAV_PAGE_DOWN {
            unbound_input::NavAction::PageDown
        } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            unbound_input::NavAction::Confirm
        } else {
            return false;
        };
        let (cols, _) = desc.layout_columns();
        let last = desc.item_count - 1;
        let current = self
            .focused_index
            .or(self.selected_index)
            .unwrap_or(0)
            .min(last);
        let page_rows = ((desc.rect.height() / desc.row_stride()).floor() as usize).max(1);
        let page_items = page_rows.saturating_mul(cols);
        let outcome = unbound_input::step_nav(
            unbound_input::NavTopology::VirtualCollection {
                kind: unbound_input::VirtualCollectionKind::Grid { columns: cols },
                wrap: false,
            },
            unbound_input::NavState {
                focused_index: Some(current),
                selected_index: self.selected_index,
                count: desc.item_count,
                page_size: page_items,
            },
            action,
            unbound_input::RovingActivation::FollowFocus,
            None,
        );
        self.focused_index = outcome.focused_index;
        self.selected_index = outcome.selected_index;
        if let Some(target) = outcome.scroll_to.or(outcome.focused_index) {
            self.ensure_visible(target, desc);
        }
        true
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

    /// 构造网格容器 `desc.rect` 对应的垂直按需叠加滚动条描述符。
    #[must_use]
    pub fn scrollbar_desc(&self, desc: &VirtualGridDesc) -> ScrollBarDesc {
        let mut bar = ScrollBarDesc::vertical(desc.rect, desc.total_height(), self.scroll_y);
        bar.z = desc.z.saturating_add(4);
        bar.layer = CONTROL_LAYER;
        bar.hovered = self.scrollbar_hovered;
        bar.dragging = self.scrollbar_drag.is_some();
        bar
    }

    /// 归约作用于虚拟网格垂直叠加滚动条的指针手势（滑块拖拽与点击轨道翻页）。
    pub fn reduce_scrollbar_pointer(
        &mut self,
        desc: &VirtualGridDesc,
        event: ScrollPointerEvent,
    ) -> bool {
        match event {
            ScrollPointerEvent::Press(pos) => {
                let bar = self.scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                if bar.thumb_rect().contains_point(pos) {
                    self.scrollbar_drag = Some((pos.y, self.scroll_y));
                    return true;
                }
                if let Some(next_y) = bar.jump_offset_for_track_click(pos) {
                    self.set_scroll_y(next_y, desc);
                    return true;
                }
                false
            }
            ScrollPointerEvent::Drag(pos) => {
                let Some((start_pointer, start_offset)) = self.scrollbar_drag else {
                    return false;
                };
                let bar = self.scrollbar_desc(desc);
                if !bar.is_overflowing() {
                    return false;
                }
                let next_y = bar.offset_for_drag(start_offset, start_pointer, pos.y);
                self.set_scroll_y(next_y, desc);
                true
            }
            ScrollPointerEvent::Release => self.scrollbar_drag.take().is_some(),
        }
    }
}

/// 发射二维虚拟化网格容器（仅发射视口可见单元格，24 态下同视口图元数恒定）。
#[must_use]
pub fn emit_virtual_grid(
    node: u64,
    desc: &VirtualGridDesc,
    state: &VirtualGridState,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let window = desc.window(state.scroll_y);
    let visible = window.visible_count();
    let r = desc.rect;
    let z = desc.z;

    let mut primitives = Vec::with_capacity(2 + visible + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    let outer_border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if control.phase == PointerPhase::Hovered {
        Token::OUTLINE_STRONG
    } else {
        Token::CARD_BORDER
    };
    // 容器外框填充透明透出父级底板（保留 1px 结构描边与背景图元槽位）。
    primitives.push(outlined(
        r,
        GRID_RADIUS,
        Token::NONE,
        outer_border,
        1.0,
        0.0,
        z,
    ));

    // 仅发射与容器视口相交的 O(visible) 个单元格：
    // 先将循环不变量 `layout_columns()` / `max_scroll_y()` / 行列步长提到循环外，
    // 再跳过完全落在容器 `desc.rect` 之外的 overscan 单元格并将边缘单元格裁剪至容器内，
    // 防止越界图元覆盖下方或上方相邻控件。
    let (columns, cell_width) = desc.layout_columns();
    let clamped_scroll = state.scroll_y.clamp(0.0, desc.max_scroll_y());
    let row_stride = desc.row_stride();
    let col_stride = cell_width + desc.column_gap;
    let base_x = r.origin.x + desc.padding;
    let base_y = r.origin.y + desc.padding;
    let mut visible_cells: Vec<(usize, Rect, bool)> = Vec::with_capacity(visible);
    for idx in window.item_range.clone() {
        if idx >= desc.item_count {
            continue;
        }
        let row = idx / columns;
        let col = idx % columns;
        let cell_r = Rect::new(
            base_x + col as f32 * col_stride,
            base_y + row as f32 * row_stride - clamped_scroll,
            cell_width,
            desc.row_height,
        );
        if !cell_r.intersects(&r) {
            continue;
        }
        let clipped_r = cell_r.intersect(&r);
        if clipped_r.is_empty() {
            continue;
        }
        let is_selected = state.selected_index == Some(idx);
        let is_focused = state.focused_index == Some(idx);
        let (fill, border) = if control.disabled {
            (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
        } else if is_selected {
            (Token::PRIMARY_SOFT, Token::PRIMARY)
        } else if is_focused {
            (Token::HOVER, Token::FOCUS_RING)
        } else {
            (Token::CARD_BG, Token::CARD_BORDER)
        };
        primitives.push(outlined(
            clipped_r,
            GRID_RADIUS,
            fill,
            border,
            1.0,
            0.0,
            z + 1,
        ));
        visible_cells.push((idx, clipped_r, is_selected));
    }

    if !glyphs.is_empty() {
        let text_tok = if control.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        // 跳过完全落在容器矩形之外的字形，避免 overscan 文本越界发射。
        let visible_glyphs: Vec<GlyphQuad> = glyphs
            .iter()
            .copied()
            .filter(|q| q.rect.intersects(&r))
            .collect();
        if !visible_glyphs.is_empty() {
            emit_glyphs(
                &visible_glyphs,
                text_tok,
                z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    // 与 `tree_table` 保持一致使用贴边焦点环，避免在 `emit_virtual_grid_scoped` 的容器裁剪作用域内被裁平。
    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, GRID_RADIUS));

    // 按需叠加垂直滚动条：宿主在 `desc.rect` 内，未溢出零图元，溢出保持 2 个稳定槽位。
    let mut bar = state.scrollbar_desc(desc);
    bar.hovered = bar.hovered
        || (!control.disabled
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed));
    bar.disabled = control.disabled;
    let bar_out = emit_scrollbar(node, &bar);
    primitives.extend(bar_out.output.primitives);

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), r)
            .with_shape(Shape::Rounded {
                radii: [GRID_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Default)
    });

    let grid_label = if desc.label.trim().is_empty() {
        "Virtual Grid".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::Grid, grid_label.clone(), r)
        .with_value(format!("{} items", desc.item_count))
        .disabled(control.disabled)
        .with_focusable(!control.disabled)
        .with_size_of_set(desc.item_count)
        .with_scroll_y(f64::from(state.scroll_y), f64::from(desc.max_scroll_y()));
    if let Some(active_idx) = state
        .focused_index
        .or(state.selected_index)
        .filter(|&i| i < desc.item_count)
    {
        a11y = a11y.with_active_descendant(virtual_grid_cell_node(node, active_idx));
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };
    if !control.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Custom)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out.scroll_areas
        .push(crate::scroll::ScrollableArea::from_scrollbar_desc(
            node,
            &bar,
            crate::scroll::ScrollPersistence::Ephemeral,
        ));

    // 仅为可见单元格注册子控件命中区域与无障碍 Cell 节点，严格维持 O(visible) 零节点泄漏。
    if !control.disabled {
        for (idx, cell_r, is_selected) in visible_cells {
            let cell_id = virtual_grid_cell_node(node, idx);
            let cell_label = desc
                .item_labels
                .get(idx)
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("{grid_label} {}", idx + 1), str::to_owned);
            out.with_sub_control(
                cell_id,
                HitRegion::new(cell_id, CONTROL_LAYER, u32::from(z) + 1, cell_r)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Cell, cell_label, cell_r)
                    .selected(is_selected)
                    .with_position_in_set(idx + 1, desc.item_count)
                    .clickable(),
                true,
            );
        }
        for hit in bar_out.hits {
            out.sub_hits.push(hit);
        }
    }

    out
}

/// 在容器 `desc.rect` 的 `push_clip` / `pop_clip` 裁剪作用域内向 [`SceneCollector`] 发射二维虚拟网格。
///
/// 通过对网格绘制区域施加容器 AABB 裁剪，防止底部或顶部半截露出的单元格与文字越界覆盖下方控件。
pub fn emit_virtual_grid_scoped(
    collector: &mut SceneCollector,
    node: u64,
    desc: &VirtualGridDesc,
    state: &VirtualGridState,
    control: ControlState,
    glyphs: &[GlyphQuad],
) {
    let clip = desc.clip_node();
    collector.push_clip(clip, desc.rect);
    collector.push(node, emit_virtual_grid(node, desc, state, control, glyphs));
    collector.pop_clip();
}

impl UiWidget for VirtualGridDesc {
    type State = crate::virtual_grid::VirtualGridState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::VirtualCollection { kind: unbound_input::VirtualCollectionKind::Grid { columns: 1 } };

    const SKELETON_CONTRACT: crate::skeleton::SkeletonContract =
        crate::skeleton::SkeletonContract::Structured;

    fn initial_state(&self) -> Self::State {
        crate::virtual_grid::VirtualGridState::new()
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(320.0), self.rect.height().max(200.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let mut desc = self.clone();
        desc.rect = rect;
        match event {
            WidgetInputEvent::Command { id, .. } => {
                if state.handle_command(id, &desc) {
                    if let Some(idx) = state.selected_index {
                        WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(idx))
                    } else {
                        WidgetReduceOutcome::consumed()
                    }
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::Wheel { delta } => {
                let prev = state.scroll_y;
                state.scroll_by(-delta.y, &desc);
                if (state.scroll_y - prev).abs() > f32::EPSILON {
                    WidgetReduceOutcome::consumed()
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                let win = desc.window(state.scroll_y);
                for idx in win.item_range {
                    if let Some(cell) = desc.cell_rect(idx, state.scroll_y) {
                        if cell.contains_point(*pos) {
                            state.select(idx, &desc);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::SelectIndex(
                                idx,
                            ));
                        }
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn layout_transition_snapshot(
        &self,
        rect: Rect,
        state: &Self::State,
    ) -> Option<crate::layout_transition::WidgetLayoutTransitionSnapshot> {
        let mut desc = self.clone();
        desc.rect = rect;
        Some(desc.layout_transition_snapshot(state))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let mut glyphs = Vec::new();
        if !desc.item_labels.is_empty() {
            let win = desc.window(state.scroll_y);
            for idx in win.item_range {
                let (Some(label), Some(cell_r)) = (
                    desc.item_labels.get(idx),
                    desc.cell_rect(idx, state.scroll_y),
                ) else {
                    continue;
                };
                if !cell_r.intersects(&rect) {
                    continue;
                }
                let text_r = Rect::new(
                    cell_r.origin.x + 8.0,
                    cell_r.origin.y + 8.0,
                    (cell_r.width() - 16.0).max(16.0),
                    (cell_r.height() - 16.0).max(16.0),
                );
                glyphs.extend(text_ctx.shape_line(
                    label,
                    text_r,
                    12.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
        }
        crate::virtual_grid::emit_virtual_grid(node, &desc, state, control, &glyphs)
    }
}

impl crate::skeleton::SkeletonDerivable for VirtualGridDesc {
    fn derive_skeleton(
        &self,
        viewport: crate::skeleton::SkeletonViewport,
    ) -> crate::skeleton::SkeletonPreset {
        let mut probe = self.clone();
        if viewport.width.is_finite() && viewport.width > 0.0 {
            probe.rect.size.x = viewport.width;
        }
        let (columns, _) = probe.layout_columns();
        let card_height = viewport
            .row_height_override
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.row_height);
        let gap = self.column_gap.max(self.row_gap).max(0.0);
        crate::skeleton::SkeletonPreset::CardGrid {
            columns: columns.max(1),
            count: viewport.estimated_rows.unwrap_or(0),
            card_height,
            gap,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn virtual_grid_ten_thousand_items_constant_window_and_zero_leak() {
        let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
        let small = VirtualGridDesc::new(rect, 200)
            .with_column_sizing(GridColumnSizing::MinWidth(150.0))
            .with_row_height(120.0);
        let huge = VirtualGridDesc::new(rect, 100_000)
            .with_column_sizing(GridColumnSizing::MinWidth(150.0))
            .with_row_height(120.0);

        let mut st_small = VirtualGridState::new();
        let mut st_huge = VirtualGridState::new();
        st_small.sync_layout(&small);
        st_huge.sync_layout(&huge);

        let out_small = emit_virtual_grid(1, &small, &st_small, ControlState::default(), &[]);
        let out_huge = emit_virtual_grid(2, &huge, &st_huge, ControlState::default(), &[]);

        // 万级条目发射的图元数与 200 条目完全相同（严格 O(1) 视口裁剪，零节点泄漏）。
        assert_eq!(out_small.primitives.len(), out_huge.primitives.len());
        assert!(out_huge.primitives.len() < 64);

        // 滚动到中部与末尾后图元数依然保持 O(1) 上界。
        st_huge.set_scroll_y(huge.max_scroll_y() * 0.5, &huge);
        let out_mid = emit_virtual_grid(2, &huge, &st_huge, ControlState::default(), &[]);
        assert!(out_mid.primitives.len() < 64);
    }

    #[test]
    fn virtual_grid_dynamic_column_reflow_preserves_anchor() {
        let wide = VirtualGridDesc::new(Rect::new(0.0, 0.0, 960.0, 480.0), 10_000)
            .with_column_sizing(GridColumnSizing::Fixed(180.0))
            .with_row_height(100.0);
        let narrow = VirtualGridDesc::new(Rect::new(0.0, 0.0, 420.0, 480.0), 10_000)
            .with_column_sizing(GridColumnSizing::Fixed(180.0))
            .with_row_height(100.0);

        let mut st = VirtualGridState::new();
        st.sync_layout(&wide);
        st.select(120, &wide);
        let before_rect = wide.cell_rect(120, st.scroll_y).unwrap();

        // 容器缩窄触发列数重排，锚点项相对视口 Y 坐标应保持一致。
        st.sync_layout(&narrow);
        let after_rect = narrow.cell_rect(120, st.scroll_y).unwrap();
        assert!(
            (before_rect.origin.y - after_rect.origin.y).abs() < 1.0,
            "anchor cell must stay visually stable across column reflow"
        );
    }

    #[test]
    fn virtual_grid_2d_keyboard_navigation_and_headless_geometry() {
        let rect = Rect::new(20.0, 20.0, 640.0, 400.0);
        let desc = VirtualGridDesc::new(rect, 500)
            .with_column_sizing(GridColumnSizing::Fixed(140.0))
            .with_row_height(100.0);
        let (cols, _) = desc.layout_columns();
        assert!(cols >= 3);

        let mut st = VirtualGridState::new();
        st.sync_layout(&desc);
        assert!(st.handle_named_key("ArrowRight", &desc));
        assert_eq!(st.focused_index, Some(1));
        assert!(st.handle_named_key("ArrowDown", &desc));
        assert_eq!(st.focused_index, Some(1 + cols));
        assert!(st.handle_named_key("End", &desc));
        assert_eq!(st.focused_index, Some(499));
        assert!(st.scroll_y > 0.0);
        assert!(st.handle_named_key("Home", &desc));
        assert_eq!(st.focused_index, Some(0));
        assert!(st.scroll_y <= desc.padding + 1.0);

        // 24 态图元数恒定。
        let base = emit_virtual_grid(1, &desc, &st, ControlState::default(), &[])
            .primitives
            .len();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let c = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(
                            emit_virtual_grid(1, &desc, &st, c, &[]).primitives.len(),
                            base
                        );
                    }
                }
            }
        }

        // 无头几何健康检查。
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "VirtualGrid",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn virtual_grid_skips_out_of_bounds_overscan_cells_and_clips_to_container() {
        let rect = Rect::new(10.0, 20.0, 320.0, 150.0);
        let desc = VirtualGridDesc::new(rect, 40)
            .with_column_sizing(GridColumnSizing::Fixed(140.0))
            .with_row_height(100.0)
            .with_gaps(8.0, 8.0)
            .with_overscan_rows(2);
        let mut st = VirtualGridState::new();
        st.sync_layout(&desc);

        // 窗口含 2 行 overscan，共 4 行 8 个单元格，但仅有前 2 行（4 个单元格）与容器相交。
        let window = desc.window(st.scroll_y);
        assert_eq!(window.visible_count(), 8);

        let inside_glyph = GlyphQuad {
            rect: Rect::new(24.0, 36.0, 10.0, 12.0),
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let outside_glyph = GlyphQuad {
            rect: Rect::new(24.0, 260.0, 10.0, 12.0),
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };

        let out = emit_virtual_grid(
            1,
            &desc,
            &st,
            ControlState::default(),
            &[inside_glyph, outside_glyph],
        );
        // 完全落在容器外的 overscan 单元格与字形均不会被发射；
        // 内容溢出时额外包含 2 个按需叠加滚动条命中区（滑块与轨道），总计 4 + 2 = 6。
        assert_eq!(out.sub_hits.len(), 6);
        assert_eq!(out.payloads.len(), 1);
        for hit in &out.sub_hits {
            assert!(
                rect.contains_rect(&hit.bounds),
                "cell hit bounds {:?} must stay within container {:?}",
                hit.bounds,
                rect
            );
        }
        // 容器外框（index 0）之后、字形与焦点环之前的 4 个单元格图元均应裁剪至容器高度内。
        for prim in &out.primitives[1..5] {
            assert!(prim.local_pos[1] >= rect.origin.y);
            assert!(prim.local_pos[1] + prim.size[1] <= rect.max().y);
        }

        // 通过 `emit_virtual_grid_scoped` 推入时应施加并正确弹出容器裁剪作用域。
        let mut collector = SceneCollector::default();
        emit_virtual_grid_scoped(
            &mut collector,
            1,
            &desc,
            &st,
            ControlState::default(),
            &[inside_glyph, outside_glyph],
        );
        assert_eq!(collector.clips.len(), 1);
        assert_eq!(collector.clips[0].aabb_clip, rect.to_min_max_array());
        assert!(collector.primitives.iter().all(|prim| prim.clip_idx == 0));

        // 确认裁剪作用域已在返回前弹出，后续控件不再受该裁剪节点约束。
        let trailing_count = collector.primitives.len();
        collector.push(
            2,
            WidgetOutput {
                primitives: vec![outlined(
                    Rect::new(0.0, 200.0, 100.0, 32.0),
                    4.0,
                    Token::SURFACE,
                    Token::CARD_BORDER,
                    1.0,
                    0.0,
                    20,
                )],
                ..Default::default()
            },
        );
        assert_eq!(
            collector.primitives[trailing_count].clip_idx,
            unbound_gpu::data::CLIP_NONE
        );
    }

    #[test]
    fn virtual_grid_overlay_scrollbar_emits_only_on_overflow_and_supports_drag_and_paging() {
        use crate::scroll::{
            SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH, ScrollbarAxis, scrollbar_thumb_node,
            scrollbar_track_node,
        };
        use unbound_math::Vec2;

        let rect = Rect::new(10.0, 20.0, 320.0, 260.0);
        let node = 77u64;
        let thumb_node = scrollbar_thumb_node(node, ScrollbarAxis::Vertical);
        let track_node = scrollbar_track_node(node, ScrollbarAxis::Vertical);

        // 未溢出：2 项 1 行（总高 116px <= 260px）不发射滚动条图元与命中区。
        let short_desc = VirtualGridDesc::new(rect, 2)
            .with_column_sizing(GridColumnSizing::Fixed(140.0))
            .with_row_height(100.0);
        let short_state = VirtualGridState::new();
        let short_out = emit_virtual_grid(
            node,
            &short_desc,
            &short_state,
            ControlState::default(),
            &[],
        );
        assert!(
            !short_out
                .sub_hits
                .iter()
                .any(|h| h.node == thumb_node || h.node == track_node)
        );
        // 外框 1 + 2 单元格 = 3（0 滚动条图元，焦点框由声明式 FocusVisualSpec 承担）。
        assert_eq!(short_out.primitives.len(), 3);

        // 溢出：40 项（总高远超 260px）发射 2 个稳定槽位与轨道/滑块命中区。
        let tall_desc = VirtualGridDesc::new(rect, 40)
            .with_column_sizing(GridColumnSizing::Fixed(140.0))
            .with_row_height(100.0);
        let mut tall_state = VirtualGridState::new();
        let idle_out =
            emit_virtual_grid(node, &tall_desc, &tall_state, ControlState::default(), &[]);
        let track_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == track_node)
            .expect("virtual grid track hit");
        let thumb_hit = idle_out
            .sub_hits
            .iter()
            .find(|h| h.node == thumb_node)
            .expect("virtual grid thumb hit");
        assert!(rect.contains_rect(&track_hit.bounds));
        assert!(rect.contains_rect(&thumb_hit.bounds));

        let n = idle_out.primitives.len();
        assert_eq!(idle_out.primitives[n - 2].opacity(), 0.0);
        assert!((idle_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);

        // 悬停展开为 6px 粗滑块与半透明轨道胶囊，图元总数恒定。
        tall_state.set_scrollbar_hovered(true);
        let hovered_out =
            emit_virtual_grid(node, &tall_desc, &tall_state, ControlState::default(), &[]);
        assert_eq!(hovered_out.primitives.len(), n);
        assert!(hovered_out.primitives[n - 2].opacity() > 0.0);
        assert!((hovered_out.primitives[n - 1].size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);

        // 点击轨道翻页与拖拽滑块。
        let track_click = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.max().y - 4.0);
        assert!(
            tall_state.reduce_scrollbar_pointer(&tall_desc, ScrollPointerEvent::Press(track_click))
        );
        assert!(tall_state.scroll_y > 0.0);

        let cur_thumb = tall_state.scrollbar_desc(&tall_desc).thumb_rect();
        let drag_start = cur_thumb.center();
        assert!(
            tall_state.reduce_scrollbar_pointer(&tall_desc, ScrollPointerEvent::Press(drag_start))
        );
        assert!(tall_state.is_dragging_scrollbar());
        assert!(tall_state.reduce_scrollbar_pointer(
            &tall_desc,
            ScrollPointerEvent::Drag(Vec2::new(drag_start.x, drag_start.y + 40.0))
        ));
        assert!(tall_state.reduce_scrollbar_pointer(&tall_desc, ScrollPointerEvent::Release));
        assert!(!tall_state.is_dragging_scrollbar());
    }

    #[test]
    fn virtual_grid_emits_set_size_pos_in_set_and_active_descendant() {
        let desc = VirtualGridDesc::new(Rect::new(0.0, 0.0, 320.0, 240.0), 12)
            .with_item_labels(vec!["Alpha".to_owned(), "Beta".to_owned()]);
        let mut state = VirtualGridState::new();
        state.focused_index = Some(1);
        let out = emit_virtual_grid(50, &desc, &state, ControlState::default(), &[]);
        let grid = out.a11y.expect("grid a11y");
        assert_eq!(grid.role, Role::Grid);
        assert_eq!(grid.size_of_set, Some(12));
        assert_eq!(grid.active_descendant, Some(virtual_grid_cell_node(50, 1)));
        assert!(!out.sub_a11y.is_empty());
        assert_eq!(out.sub_a11y[0].1.label, "Alpha");
        assert_eq!(out.sub_a11y[0].1.pos_in_set, Some(1));
        assert_eq!(out.sub_a11y[0].1.size_of_set, Some(12));
        assert_eq!(out.sub_a11y[1].1.label, "Beta");
        assert!(
            !out.sub_a11y
                .iter()
                .any(|(_, n)| n.label.starts_with("Grid Item"))
        );
    }
}
