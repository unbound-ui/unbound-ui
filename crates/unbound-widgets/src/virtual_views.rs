//! 基于树状数组（Fenwick Tree）的可变高度虚拟列表。
//!
//! 等高列表通过一次除法即可回答“哪些行可见？”，但行高随内容增长的列表
//! （如日志行、自动折行评论、展开分组）无法做到：第 `i` 行的偏移是其之前所有行高之和。
//! 每帧重算该前缀和是 O(n) 复杂度，在 10 万行规模下会导致明显滚动卡顿。
//!
//!
//!
//! [`VariableVirtualList`] 将行高保存在树状数组中。前缀和、单点更新以及
//! “首个位于或低于该偏移的行”查找均为 O(log n)，因此滚动中途某行展开时
//! 仅触及对数个计数器，而无需重新对整张列表求和。
//!
//!
//! 树状数组故意使用浮点数而非整数：调用方以逻辑像素测量文本，
//! 十万行累积的浮点误差也远低于一个物理像素。
//!

use std::ops::Range;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_abi::Edges;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::{PointerPhase, WidgetOutput};
use crate::primitive::{glyphs, surface};
use crate::scroll::ScrollViewDesc;

/// 固定行高虚拟列表的 O(1) 零堆分配几何模型。
///
/// 当列表所有条目共享相同高度与间距时，无需维护前缀和数组或树状结构，
/// 通过常数时间算术即可计算内容总高度、可见索引区间、单行矩形与程序化滚动目标偏移。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixedVirtualList {
    count: usize,
    row_height: f32,
    gap: f32,
    padding: Edges,
}

impl FixedVirtualList {
    /// 创建包含 `count` 个条目、统一行高为 `row_height` 的固定行高虚拟列表。
    #[must_use]
    pub fn new(count: usize, row_height: f32) -> Self {
        let row_height = if row_height.is_finite() {
            row_height.max(1.0)
        } else {
            1.0
        };
        Self {
            count,
            row_height,
            gap: 0.0,
            padding: Edges::ZERO,
        }
    }

    /// 设置相邻行之间的纵向间距（逻辑像素，负值或非有限值将钳制为 `0.0`）。
    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
        self
    }

    /// 设置内容区四边内边距（逻辑像素，负边或非有限值将钳制为 `0.0`）。
    #[must_use]
    pub fn with_padding(mut self, padding: Edges) -> Self {
        let sanitize = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        self.padding = Edges {
            left: sanitize(padding.left),
            top: sanitize(padding.top),
            right: sanitize(padding.right),
            bottom: sanitize(padding.bottom),
        };
        self
    }

    /// 列表总条目数。
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }

    /// 列表是否为空。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// 单行高度（逻辑像素）。
    #[must_use]
    pub const fn row_height(&self) -> f32 {
        self.row_height
    }

    /// 行间距（逻辑像素）。
    #[must_use]
    pub const fn gap(&self) -> f32 {
        self.gap
    }

    /// 内容区四边内边距（逻辑像素）。
    #[must_use]
    pub const fn padding(&self) -> Edges {
        self.padding
    }

    /// 单行步长（行高 + 行间距）。
    #[must_use]
    pub fn stride(&self) -> f32 {
        self.row_height.max(1.0) + self.gap.max(0.0)
    }

    /// 内容区总高度（`f64` 高精度逻辑像素，千万行规模下无 `f32` 尾数精度塌陷）。
    #[must_use]
    pub fn total_height_f64(&self) -> f64 {
        let vertical_padding = f64::from(self.padding.top) + f64::from(self.padding.bottom);
        if self.count == 0 {
            return vertical_padding;
        }
        let row_h = f64::from(self.row_height.max(1.0));
        let gap = f64::from(self.gap.max(0.0));
        vertical_padding + (self.count as f64) * row_h + ((self.count - 1) as f64) * gap
    }

    /// 内容区总高度（逻辑像素）。
    ///
    /// 空列表返回 `padding.top + padding.bottom`；
    /// 非空列表返回 `padding.top + padding.bottom + count * row_height + (count - 1) * gap`。
    #[must_use]
    pub fn total_height(&self) -> f32 {
        self.total_height_f64() as f32
    }

    /// 计算与视口 `[scroll_y, scroll_y + viewport_height)` 相交的可见索引区间（`f64` 高精度，含上下 `overscan` 行）。
    #[must_use]
    pub fn visible_range_f64(
        &self,
        scroll_y: f64,
        viewport_height: f64,
        overscan: usize,
    ) -> Range<usize> {
        if self.count == 0 || !viewport_height.is_finite() || viewport_height <= 0.0 {
            return 0..0;
        }
        let scroll_y = if scroll_y.is_finite() {
            scroll_y.max(0.0)
        } else {
            0.0
        };
        let row_h = f64::from(self.row_height.max(1.0));
        let stride = row_h + f64::from(self.gap.max(0.0));
        let pad_top = f64::from(self.padding.top);

        let rel_bottom = scroll_y + viewport_height - pad_top;
        if rel_bottom <= 0.0 {
            return 0..0;
        }

        let rel_top = scroll_y - pad_top;
        let raw_start = if rel_top <= 0.0 {
            0
        } else {
            let start_f = (rel_top / stride).floor();
            if start_f >= self.count as f64 {
                return 0..0;
            }
            let idx = start_f.max(0.0) as usize;
            let rem = rel_top - (idx as f64) * stride;
            if rem >= row_h {
                idx.saturating_add(1)
            } else {
                idx
            }
        };
        if raw_start >= self.count {
            return 0..0;
        }

        let end_f = (rel_bottom / stride).ceil();
        let raw_end = if end_f >= self.count as f64 {
            self.count
        } else {
            end_f.max(0.0) as usize
        };
        if raw_end == 0 {
            return 0..0;
        }

        let start = raw_start.saturating_sub(overscan);
        let end = raw_end.saturating_add(overscan).min(self.count);
        if start < end { start..end } else { 0..0 }
    }

    /// 计算指定索引条目顶部在内容区坐标系下的 `f64` 高精度纵向偏移。
    #[must_use]
    pub fn item_offset_f64(&self, index: usize) -> f64 {
        let stride = f64::from(self.row_height.max(1.0)) + f64::from(self.gap.max(0.0));
        f64::from(self.padding.top) + (index as f64) * stride
    }

    /// 计算将指定索引条目垂直居中于视口时的目标 `f64` 纵向滚动偏移。
    #[must_use]
    pub fn scroll_offset_for_index_f64(&self, index: usize, viewport_height: f64) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        let vh = if viewport_height.is_finite() {
            viewport_height.max(0.0)
        } else {
            0.0
        };
        let clamped_index = index.min(self.count - 1);
        let item_top = self.item_offset_f64(clamped_index);
        let item_center = item_top + f64::from(self.row_height.max(1.0)) * 0.5;
        let centered = item_center - vh * 0.5;
        let max_scroll = (self.total_height_f64() - vh).max(0.0);
        centered.clamp(0.0, max_scroll)
    }

    /// 按归一化滚动比例 `ratio ∈ [0.0, 1.0]` 计算高精度目标 `f64` 滚动偏移。
    #[must_use]
    pub fn scroll_offset_for_ratio_f64(&self, ratio: f64, viewport_height: f64) -> f64 {
        if self.count == 0 || !ratio.is_finite() {
            return 0.0;
        }
        let vh = if viewport_height.is_finite() {
            viewport_height.max(0.0)
        } else {
            0.0
        };
        let max_scroll = (self.total_height_f64() - vh).max(0.0);
        ratio.clamp(0.0, 1.0) * max_scroll
    }

    /// 计算与视口 `[scroll_y, scroll_y + viewport_height)` 相交的可见索引区间（含上下 `overscan` 行）。
    #[must_use]
    pub fn visible_range(
        &self,
        scroll_y: f32,
        viewport_height: f32,
        overscan: usize,
    ) -> Range<usize> {
        if self.count == 0 || !viewport_height.is_finite() || viewport_height <= 0.0 {
            return 0..0;
        }
        let scroll_y = if scroll_y.is_finite() {
            scroll_y.max(0.0)
        } else {
            0.0
        };
        let row_h = self.row_height.max(1.0);
        let stride = self.stride();

        let rel_bottom = scroll_y + viewport_height - self.padding.top;
        if rel_bottom <= 0.0 {
            return 0..0;
        }

        let rel_top = scroll_y - self.padding.top;
        let raw_start = if rel_top <= 0.0 {
            0
        } else {
            let start_f = (rel_top / stride).floor();
            if start_f >= self.count as f32 {
                return 0..0;
            }
            let idx = start_f.max(0.0) as usize;
            let rem = rel_top - (idx as f32) * stride;
            if rem >= row_h {
                idx.saturating_add(1)
            } else {
                idx
            }
        };
        if raw_start >= self.count {
            return 0..0;
        }

        let end_f = (rel_bottom / stride).ceil();
        let raw_end = if end_f >= self.count as f32 {
            self.count
        } else {
            end_f.max(0.0) as usize
        };
        if raw_end == 0 {
            return 0..0;
        }

        let start = raw_start.saturating_sub(overscan);
        let end = raw_end.saturating_add(overscan).min(self.count);
        if start < end { start..end } else { 0..0 }
    }

    /// 计算指定索引条目在内容区坐标系下的布局矩形。
    #[must_use]
    pub fn item_rect(&self, index: usize, viewport_width: f32) -> Rect {
        let x = self.padding.left;
        let y = self.padding.top + (index as f32) * self.stride();
        let w = (viewport_width - self.padding.left - self.padding.right).max(0.0);
        let h = self.row_height.max(1.0);
        Rect::new(x, y, w, h)
    }

    /// 计算将指定索引条目垂直居中于视口时的目标 `scroll_y`（钳制在合法滚动范围内）。
    #[must_use]
    pub fn scroll_offset_for_index(&self, index: usize, viewport_height: f32) -> f32 {
        // 统一委托 `f64` 路径并钳制至 `f32::MAX`，避免超大列表索引乘步距时 `f32` 溢出为无穷大。
        self.scroll_offset_for_index_f64(index, f64::from(viewport_height))
            .min(f64::from(f32::MAX)) as f32
    }
}

/// 可变高度列表的可见切片。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VariableWindow {
    /// 首个待输出行（包含）。
    pub first: usize,
    /// 末尾待输出行（不包含）。
    pub last: usize,
    /// 计算该窗口时所用的滚动偏移量。
    pub offset: f32,
    /// 内容总高度。
    pub total: f32,
}

impl VariableWindow {
    /// 窗口内的行数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.last.saturating_sub(self.first)
    }

    /// 窗口是否为空（无可见行）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 维护行高的高精度树状数组（内部采用 `f64` 累积，避免超大规模列表的 `f32` 前缀和漂移）。
#[derive(Clone, Debug, Default)]
pub struct VariableVirtualList {
    heights: Vec<f32>,
    tree: Vec<f64>,
    total: f64,
}

impl VariableVirtualList {
    /// 创建包含 `rows` 行、每行高度为 `height` 的列表。
    #[must_use]
    pub fn new(rows: usize, height: f32) -> Self {
        let height = if height.is_finite() {
            height.max(1.0)
        } else {
            1.0
        };
        let mut list = Self {
            heights: vec![height; rows],
            tree: Vec::with_capacity(rows + 1),
            total: 0.0,
        };
        list.rebuild();
        list
    }

    /// 使用显式行高列表创建。
    #[must_use]
    pub fn from_heights(heights: impl IntoIterator<Item = f32>) -> Self {
        let mut list = Self {
            heights: heights
                .into_iter()
                .map(|height| {
                    if height.is_finite() {
                        height.max(1.0)
                    } else {
                        1.0
                    }
                })
                .collect(),
            tree: Vec::new(),
            total: 0.0,
        };
        list.rebuild();
        list
    }

    /// 行数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.heights.len()
    }

    /// 列表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// 单行高度。
    #[must_use]
    pub fn height(&self, row: usize) -> f32 {
        self.heights.get(row).copied().unwrap_or(0.0)
    }

    /// 内容总高度（`f64` 高精度逻辑像素）。
    #[must_use]
    pub fn total_height_f64(&self) -> f64 {
        self.total
    }

    /// 内容总高度。
    #[must_use]
    pub fn total_height(&self) -> f32 {
        self.total as f32
    }

    /// 指定行前导边缘的 `f64` 高精度 y 偏移量。
    #[must_use]
    pub fn offset_of_f64(&self, row: usize) -> f64 {
        self.prefix_f64(row.min(self.heights.len()))
    }

    /// 指定行前导边缘的 y 偏移量。
    #[must_use]
    pub fn offset_of(&self, row: usize) -> f32 {
        self.offset_of_f64(row) as f32
    }

    /// 设置单行高度，仅更新 O(log n) 个计数器。
    pub fn set_height(&mut self, row: usize, height: f32) {
        if row >= self.heights.len() {
            return;
        }
        let height = if height.is_finite() {
            height.max(1.0)
        } else {
            1.0
        };
        let delta = f64::from(height) - f64::from(self.heights[row]);
        if delta.abs() <= f64::from(f32::EPSILON) {
            return;
        }
        self.heights[row] = height;
        self.total += delta;
        let mut index = row + 1;
        while index < self.tree.len() {
            self.tree[index] += delta;
            index += index & index.wrapping_neg();
        }
    }

    /// 扩充或缩减列表长度，保留已有行高。
    pub fn resize(&mut self, rows: usize, height: f32) {
        let height = if height.is_finite() {
            height.max(1.0)
        } else {
            1.0
        };
        self.heights.resize(rows, height);
        self.rebuild();
    }

    /// 与 `offset` 相交的首个行索引（`f64` 高精度版本）。
    #[must_use]
    pub fn first_visible_f64(&self, offset: f64) -> usize {
        let offset = if offset.is_finite() {
            offset.max(0.0)
        } else {
            0.0
        };
        if self.heights.is_empty() || offset >= self.total {
            return self.heights.len().saturating_sub(1);
        }
        // 倍增查找：前缀和 <= offset 的最大索引。
        let mut index = 0usize;
        let mut remaining = offset;
        let mut step = self.highest_power_of_two();
        while step > 0 {
            let next = index + step;
            if next < self.tree.len() && self.tree[next] <= remaining {
                index = next;
                remaining -= self.tree[next];
            }
            step >>= 1;
        }
        index.min(self.heights.len().saturating_sub(1))
    }

    /// 与 `offset` 相交的首个行索引。
    #[must_use]
    pub fn first_visible(&self, offset: f32) -> usize {
        self.first_visible_f64(f64::from(offset))
    }

    /// 与 `[offset, offset + viewport)` 相交的可见行索引区间（`f64` 高精度版本）。
    #[must_use]
    pub fn window_range_f64(&self, offset: f64, viewport: f64, overscan: usize) -> Range<usize> {
        if self.is_empty() || !viewport.is_finite() || viewport <= 0.0 {
            return 0..0;
        }
        let safe_offset = if offset.is_finite() {
            offset.max(0.0)
        } else {
            0.0
        };
        let first = self.first_visible_f64(safe_offset).saturating_sub(overscan);
        let bottom = safe_offset + viewport;
        let mut last = first;
        // 找到首行后仅查询一次 Fenwick 前缀和，随后按行高线性累加，避免 O(V log N) 重复查树。
        let mut y = self.offset_of_f64(first);
        while last < self.heights.len() && y < bottom {
            y += f64::from(self.heights[last]);
            last += 1;
        }
        let last = last.saturating_add(overscan).min(self.heights.len());
        first..last
    }

    /// 与 `[offset, offset + viewport)` 相交的行窗口。
    #[must_use]
    pub fn window(&self, offset: f32, viewport: f32, overscan: usize) -> VariableWindow {
        let safe_offset = if offset.is_finite() { offset } else { 0.0 };
        let range = self.window_range_f64(f64::from(safe_offset), f64::from(viewport), overscan);
        VariableWindow {
            first: range.start,
            last: range.end,
            offset: safe_offset,
            total: self.total as f32,
        }
    }

    /// 单行在视口内的矩形。
    #[must_use]
    pub fn row_rect(&self, row: usize, offset: f32, origin: Vec2, width: f32) -> Rect {
        Rect::new(
            origin.x,
            origin.y + self.offset_of(row) - offset,
            width,
            self.height(row),
        )
    }

    /// 该列表对应的滚动视图描述符。
    #[must_use]
    pub fn scroll_view(&self, viewport: Rect) -> ScrollViewDesc {
        ScrollViewDesc::new(viewport, Vec2::new(viewport.size.x, self.total as f32))
    }

    fn prefix_f64(&self, count: usize) -> f64 {
        let mut sum = 0.0_f64;
        let mut index = count;
        while index > 0 {
            sum += self.tree[index];
            index -= index & index.wrapping_neg();
        }
        sum
    }

    fn rebuild(&mut self) {
        // 线性时间 O(N) 构建 Fenwick 树并复用底层缓冲区，避免 O(N log N) 更新与重复分配。
        let len = self.heights.len() + 1;
        self.tree.clear();
        self.tree.resize(len, 0.0_f64);
        self.total = 0.0_f64;
        for (index, &height) in self.heights.iter().enumerate() {
            let h = f64::from(height);
            self.total += h;
            let slot = index + 1;
            self.tree[slot] += h;
            let parent = slot + (slot & slot.wrapping_neg());
            if parent < len {
                self.tree[parent] += self.tree[slot];
            }
        }
    }

    fn highest_power_of_two(&self) -> usize {
        let max_index = self.tree.len().saturating_sub(1);
        if max_index == 0 {
            return 1;
        }
        1usize << (usize::BITS - 1 - max_index.leading_zeros())
    }
}

/// 虚拟行绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualRowTokens {
    /// 行表面背景。
    pub row: Token,
    /// 悬停行表面背景。
    pub hover: Token,
    /// 按下行表面背景。
    pub pressed: Token,
    /// 选中行表面背景。
    pub selected: Token,
    /// 行文本。
    pub text: Token,
    /// 行分隔线。
    pub rule: Token,
}

impl VirtualRowTokens {
    /// 标准配色集。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            // 常态行背景透明透出父级底板，仅在悬停/按下/选中态绘制薄纱，保留图元槽位。
            row: Token::NONE,
            hover: Token::HOVER,
            pressed: Token::PRESSED,
            selected: Token::NAV_SELECTED,
            text: Token::TEXT_PRIMARY,
            rule: Token::DIVIDER,
        }
    }
}

/// 输出单个虚拟行。
#[must_use]
pub fn emit_virtual_row(
    rect: Rect,
    row_glyphs: &[GlyphQuad],
    selected: bool,
    hovered: bool,
    tokens: VirtualRowTokens,
    z: u16,
) -> WidgetOutput {
    let phase = if hovered {
        PointerPhase::Hovered
    } else {
        PointerPhase::Idle
    };
    emit_virtual_row_with_phase(rect, row_glyphs, selected, phase, tokens, z)
}

/// 输出带完整指针阶段（Idle / Hovered / Pressed）反馈的单个虚拟行。
#[must_use]
pub fn emit_virtual_row_with_phase(
    rect: Rect,
    row_glyphs: &[GlyphQuad],
    selected: bool,
    phase: PointerPhase,
    tokens: VirtualRowTokens,
    z: u16,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3 + row_glyphs.len());
    let mut payloads = Vec::with_capacity(row_glyphs.len());
    let fill = match phase {
        PointerPhase::Pressed => tokens.pressed,
        PointerPhase::Hovered if !selected => tokens.hover,
        _ if selected => tokens.selected,
        _ => tokens.row,
    };
    primitives.push(surface(rect, 0.0, fill, z));
    primitives.push(line(
        Rect::new(rect.origin.x, rect.max().y - 1.0, rect.size.x, 1.0),
        tokens.rule,
        z.saturating_add(1),
    ));
    // 左侧选中强调指示条（未选中时透明度为 0，保持图元数恒定）
    // 对齐 WinUI 3 关键规范：3×16px 垂直居中、圆角 1.5px 的选中胶囊条，使用 Token::PRIMARY
    let indicator = Rect::new(
        rect.origin.x,
        rect.origin.y + (rect.size.y - 16.0) * 0.5,
        3.0,
        16.0,
    );
    let mut indicator_inst = surface(indicator, 1.5, Token::PRIMARY, z.saturating_add(2));
    if !selected {
        indicator_inst.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(indicator_inst.depth_u16(), 0.0);
    }
    primitives.push(indicator_inst);

    glyphs(
        row_glyphs,
        tokens.text,
        z.saturating_add(3),
        &mut primitives,
        &mut payloads,
    );
    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(
            A11yNode::new(Role::ListItem, "Virtual row", rect)
                .selected(selected)
                .clickable(),
        ),
        focusable: false,
        ..Default::default()
    }
}

fn line(rect: Rect, color: Token, z: u16) -> GpuPrimitiveInstance {
    crate::primitive::instance(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_sums_follow_the_heights() {
        let list = VariableVirtualList::from_heights([10.0, 20.0, 30.0, 40.0]);
        assert_eq!(list.total_height(), 100.0);
        assert_eq!(list.offset_of(0), 0.0);
        assert_eq!(list.offset_of(2), 30.0);
        assert_eq!(list.offset_of(4), 100.0);
    }

    #[test]
    fn updating_a_height_only_touches_the_suffix() {
        let mut list = VariableVirtualList::new(4, 10.0);
        list.set_height(1, 30.0);
        assert_eq!(list.total_height(), 60.0);
        assert_eq!(list.offset_of(2), 40.0);
        assert_eq!(list.offset_of(3), 50.0);
        list.set_height(1, 10.0);
        assert_eq!(list.total_height(), 40.0);
    }

    #[test]
    fn first_visible_finds_the_row_under_the_offset() {
        let list = VariableVirtualList::from_heights([10.0, 20.0, 30.0, 40.0]);
        assert_eq!(list.first_visible(0.0), 0);
        assert_eq!(list.first_visible(10.0), 1);
        assert_eq!(list.first_visible(29.9), 1);
        assert_eq!(list.first_visible(30.0), 2);
        assert_eq!(list.first_visible(1_000.0), 3);
    }

    #[test]
    fn the_window_spans_the_viewport_plus_overscan() {
        let list = VariableVirtualList::from_heights([10.0; 100]);
        let window = list.window(50.0, 100.0, 2);
        assert_eq!(window.first, 3, "overscan pulls two rows above");
        assert_eq!(window.last, 17);
        assert_eq!(window.len(), 14);
    }

    #[test]
    fn growing_the_list_keeps_the_existing_rows() {
        let mut list = VariableVirtualList::from_heights([10.0, 20.0]);
        list.resize(4, 5.0);
        assert_eq!(list.len(), 4);
        assert_eq!(list.height(1), 20.0);
        assert_eq!(list.height(3), 5.0);
        assert_eq!(list.total_height(), 40.0);
    }

    #[test]
    fn row_rects_offset_by_the_scroll_position() {
        let list = VariableVirtualList::from_heights([10.0, 20.0, 30.0]);
        let rect = list.row_rect(2, 15.0, Vec2::ZERO, 200.0);
        assert_eq!(rect.origin.y, 15.0);
        assert_eq!(rect.size.y, 30.0);
        assert_eq!(rect.size.x, 200.0);
    }

    #[test]
    fn an_empty_list_has_an_empty_window() {
        let list = VariableVirtualList::new(0, 10.0);
        assert!(list.is_empty());
        let window = list.window(0.0, 100.0, 0);
        assert!(window.is_empty());
    }

    #[test]
    fn the_row_emitter_paints_a_surface_and_glyphs() {
        let output = emit_virtual_row(
            Rect::new(0.0, 0.0, 100.0, 20.0),
            &[],
            true,
            false,
            VirtualRowTokens::standard(),
            100,
        );
        assert_eq!(output.primitives.len(), 3);
        let a11y = output.a11y.expect("virtual row must emit a11y node");
        assert_eq!(a11y.role, Role::ListItem);
        assert!(!a11y.label.is_empty());
    }

    #[test]
    fn virtual_row_emits_distinct_hover_pressed_selected_tokens_with_constant_shape() {
        let rect = Rect::new(0.0, 0.0, 240.0, 40.0);
        let tokens = VirtualRowTokens::standard();
        let idle = emit_virtual_row_with_phase(rect, &[], false, PointerPhase::Idle, tokens, 10);
        let hovered =
            emit_virtual_row_with_phase(rect, &[], false, PointerPhase::Hovered, tokens, 10);
        let pressed =
            emit_virtual_row_with_phase(rect, &[], false, PointerPhase::Pressed, tokens, 10);
        let selected =
            emit_virtual_row_with_phase(rect, &[], true, PointerPhase::Idle, tokens, 10);

        assert_eq!(idle.primitives.len(), hovered.primitives.len());
        assert_eq!(idle.primitives.len(), pressed.primitives.len());
        assert_eq!(idle.primitives.len(), selected.primitives.len());
        assert_eq!(idle.primitives[0].fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(hovered.primitives[0].fill_token_or_uv, u32::from(Token::HOVER.raw()));
        assert_eq!(pressed.primitives[0].fill_token_or_uv, u32::from(Token::PRESSED.raw()));
        assert_eq!(
            selected.primitives[0].fill_token_or_uv,
            u32::from(Token::NAV_SELECTED.raw())
        );
    }

    #[test]
    fn fixed_virtual_list_empty_and_single_item_geometry() {
        let empty = FixedVirtualList::new(0, 32.0)
            .with_gap(8.0)
            .with_padding(Edges::trbl(10.0, 12.0, 14.0, 16.0));
        assert_eq!(empty.count(), 0);
        assert!(empty.is_empty());
        assert_eq!(empty.row_height(), 32.0);
        assert_eq!(empty.gap(), 8.0);
        assert_eq!(empty.stride(), 40.0);
        assert_eq!(empty.padding(), Edges::trbl(10.0, 12.0, 14.0, 16.0));
        assert_eq!(empty.total_height(), 28.0);
        assert_eq!(empty.visible_range(0.0, 400.0, 2), 0..0);
        assert_eq!(empty.scroll_offset_for_index(0, 400.0), 0.0);

        let single = FixedVirtualList::new(1, 32.0)
            .with_gap(8.0)
            .with_padding(Edges::trbl(10.0, 12.0, 14.0, 16.0));
        assert_eq!(single.count(), 1);
        assert!(!single.is_empty());
        assert_eq!(single.total_height(), 60.0);
        assert_eq!(single.visible_range(0.0, 400.0, 2), 0..1);
        assert_eq!(
            single.item_rect(0, 300.0),
            Rect::new(10.0, 12.0, 276.0, 32.0)
        );
        assert_eq!(single.scroll_offset_for_index(0, 400.0), 0.0);
    }

    #[test]
    fn fixed_virtual_list_hundred_thousand_items_visible_range_is_o1() {
        let list = FixedVirtualList::new(100_000, 36.0)
            .with_gap(4.0)
            .with_padding(Edges::all(12.0));
        assert_eq!(list.stride(), 40.0);
        // 12 + 12 + 100_000 * 36 + 99_999 * 4 = 3_999_996 + 24 = 4_000_020
        assert_eq!(list.total_height(), 4_000_020.0);

        let range = list.visible_range(2_000_000.0, 800.0, 2);
        assert_eq!(range, 49_997..50_022);

        let rect = list.item_rect(50_000, 600.0);
        assert_eq!(rect, Rect::new(12.0, 2_000_012.0, 576.0, 36.0));
    }

    #[test]
    fn fixed_virtual_list_padding_gap_overscan_and_scroll_bounds() {
        let list = FixedVirtualList::new(20, 40.0)
            .with_gap(10.0)
            .with_padding(Edges::trbl(8.0, 20.0, 12.0, 30.0));
        // total = 20 + 30 + 20 * 40 + 19 * 10 = 1040
        assert_eq!(list.total_height(), 1040.0);

        // 负滚动偏移钳制到顶部，且 overscan 不越界
        assert_eq!(list.visible_range(-50.0, 100.0, 3), 0..5);

        // 滚动位置恰好落在第 0 行底部后的间隙 [60, 70) 内时，首可见项应跳过第 0 行
        assert_eq!(list.visible_range(60.0, 100.0, 0), 1..3);

        // 滚动到末尾附近时，overscan 上界钳制到 count
        assert_eq!(list.visible_range(900.0, 200.0, 5), 12..20);

        // 超大滚动偏移与零视口高度均返回空区间
        assert_eq!(list.visible_range(10_000.0, 200.0, 2), 0..0);
        assert_eq!(list.visible_range(0.0, 0.0, 2), 0..0);
    }

    #[test]
    fn fixed_virtual_list_scroll_offset_for_index_centers_and_clamps() {
        let list = FixedVirtualList::new(100, 40.0);
        assert_eq!(list.scroll_offset_for_index(0, 400.0), 0.0);
        // 第 50 行中心为 2020，视口半高 200，居中偏移为 1820
        assert_eq!(list.scroll_offset_for_index(50, 400.0), 1820.0);
        // 末尾与越界索引均钳制到最大合法滚动偏移 3600
        assert_eq!(list.scroll_offset_for_index(99, 400.0), 3600.0);
        assert_eq!(list.scroll_offset_for_index(500, 400.0), 3600.0);
    }

    #[test]
    fn fixed_virtual_list_f64_preserves_precision_at_ten_million_rows() {
        let list = FixedVirtualList::new(10_000_000, 20.0);
        assert!((list.total_height_f64() - 200_000_000.0).abs() < 1e-6);
        let offset = list.item_offset_f64(9_999_995);
        assert!((offset - 199_999_900.0).abs() < 1e-6);
        let range = list.visible_range_f64(offset, 100.0, 0);
        assert_eq!(range, 9_999_995..10_000_000);
        let ratio_end = list.scroll_offset_for_ratio_f64(1.0, 100.0);
        assert!((ratio_end - 199_999_900.0).abs() < 1e-6);
    }

    #[test]
    fn variable_virtual_list_f64_avoids_prefix_drift_for_large_lists() {
        let list = VariableVirtualList::new(1_000_000, 20.0);
        assert!((list.total_height_f64() - 20_000_000.0).abs() < 1e-6);
        assert!((list.offset_of_f64(999_999) - 19_999_980.0).abs() < 1e-6);
        assert_eq!(list.first_visible_f64(19_999_980.0), 999_999);
    }
}
