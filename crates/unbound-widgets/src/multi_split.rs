//! 多重分割容器（MultiSplit）：支持任意 N 路权重数组的水平或垂直分割容器。
//!
//! 拖动第 `i` 根分隔条仅调整相邻两栏 `weights[i]` 与 `weights[i + 1]` 的局部比例，
//! 其余兄弟栏权重保持严格不变；内置比例与最小像素双钳制、等分磁吸与双击复位。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::primitive::{outlined, surface};
use crate::scroll::ScrollAxis;
use crate::splitter_bar::{
    SPLIT_DIVIDER, SPLIT_HANDLE, SplitGripStyle, SplitterBarDesc, SplitterBarState,
    SplitterBarTokens, SplitterLineAlign, emit_splitter_bar, splitter_cursor,
};
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 分隔槽的可交互带宽（逻辑像素），统一对齐 [`SPLIT_HANDLE`]。
pub const MULTI_SPLIT_GUTTER_SIZE: f32 = SPLIT_HANDLE;

/// 分隔线静态视觉厚度（逻辑像素），统一对齐 [`SPLIT_DIVIDER`]。
pub const MULTI_SPLIT_DIVIDER_SIZE: f32 = SPLIT_DIVIDER;

/// 为多重分割容器的第 `gutter_index` 根分隔条派生稳定的子命中与无障碍节点键。
#[must_use]
pub const fn multi_split_gutter_node(node: u64, gutter_index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(
            (gutter_index as u64)
                .wrapping_add(1)
                .wrapping_mul(0x517C_C1B7_2722_0A95),
        )
}

/// 相邻两栏局部比例默认最小钳制值。
pub const MULTI_SPLIT_DEFAULT_MIN_RATIO: f32 = 0.20;

/// 相邻两栏局部比例默认最大钳制值。
pub const MULTI_SPLIT_DEFAULT_MAX_RATIO: f32 = 0.80;

/// 单个面板默认最小物理/逻辑像素长度。
pub const MULTI_SPLIT_DEFAULT_MIN_PANE_EXTENT: f32 = 180.0;

/// 多重分割容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MultiSplitDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 分割轴向（`Horizontal` 左右并排，`Vertical` 上下堆叠；`Both` 回退为水平）。
    pub axis: ScrollAxis,
    /// 目标面板数量（至少 2）。
    pub count: usize,
    /// 容器圆角半径。
    pub radius: f32,
    /// 分隔槽命中热区厚度（逻辑像素，建议 `6.0..=8.0`）。
    pub gutter_size: f32,
    /// 分隔细线静态视觉厚度（逻辑像素，`1.0..=2.0`）。
    pub divider_size: f32,
    /// 相邻两栏局部比例下限（`0.0..=1.0`，默认 `0.20`）。
    pub min_ratio: f32,
    /// 相邻两栏局部比例上限（`0.0..=1.0`，默认 `0.80`）。
    pub max_ratio: f32,
    /// 单个面板最小像素长度（默认 `180.0`；空间不足时自动退化为 `pair_extent / 2.0`）。
    pub min_pane_extent: f32,
    /// 是否启用相邻两栏等分磁吸（阈值 `gutter_size * 2.0`）。
    pub snap_to_equal: bool,
    /// 水平分栏纵向分隔条的顶部死区高度（默认 `0.0`）。
    pub top_dead_zone: f32,
}

impl MultiSplitDesc {
    /// 创建指定矩形与分栏数量的多重分割描述符。
    #[must_use]
    pub fn new(rect: Rect, count: usize) -> Self {
        Self {
            rect,
            axis: ScrollAxis::Horizontal,
            count: count.max(2),
            radius: 4.0, // 面板圆角对齐 WinUI `ControlCornerRadius = 4`
            gutter_size: MULTI_SPLIT_GUTTER_SIZE,
            divider_size: MULTI_SPLIT_DIVIDER_SIZE,
            min_ratio: MULTI_SPLIT_DEFAULT_MIN_RATIO,
            max_ratio: MULTI_SPLIT_DEFAULT_MAX_RATIO,
            min_pane_extent: MULTI_SPLIT_DEFAULT_MIN_PANE_EXTENT,
            snap_to_equal: true,
            top_dead_zone: 0.0,
        }
    }

    /// 创建无初始矩形的 N 路分割描述符。
    #[must_use]
    pub fn count(count: usize) -> Self {
        Self::new(Rect::ZERO, count)
    }

    /// 设置分割轴向。
    #[must_use]
    pub fn axis(mut self, axis: ScrollAxis) -> Self {
        self.axis = axis;
        self
    }

    /// 设置分隔槽命中热区厚度。
    #[must_use]
    pub fn with_gutter_size(mut self, gutter_size: f32) -> Self {
        self.gutter_size = gutter_size.max(1.0);
        self
    }

    /// 设置分隔细线静态视觉厚度（钳制在 `1.0..=2.0`）。
    #[must_use]
    pub fn with_divider_size(mut self, divider_size: f32) -> Self {
        self.divider_size = divider_size.clamp(1.0, 2.0);
        self
    }

    /// 设置相邻两栏局部比例钳制范围。
    #[must_use]
    pub fn with_ratio_bounds(mut self, min_ratio: f32, max_ratio: f32) -> Self {
        let low = min_ratio.clamp(0.0, 1.0);
        let high = max_ratio.clamp(0.0, 1.0);
        if low <= high {
            self.min_ratio = low;
            self.max_ratio = high;
        } else {
            let mid = (low + high) * 0.5;
            self.min_ratio = mid;
            self.max_ratio = mid;
        }
        self
    }

    /// 设置单栏最小像素长度。
    #[must_use]
    pub fn with_min_pane_extent(mut self, min_pane_extent: f32) -> Self {
        self.min_pane_extent = min_pane_extent.max(0.0);
        self
    }

    /// 开启或关闭等分磁吸。
    #[must_use]
    pub fn with_snap_to_equal(mut self, enabled: bool) -> Self {
        self.snap_to_equal = enabled;
        self
    }

    /// 设置水平分栏纵向分隔条的顶部死区高度。
    #[must_use]
    pub fn with_top_dead_zone(mut self, top_dead_zone: f32) -> Self {
        self.top_dead_zone = top_dead_zone.max(0.0);
        self
    }

    /// 是否按水平方向从左到右排列。
    #[must_use]
    pub fn is_horizontal(&self) -> bool {
        !matches!(self.axis, ScrollAxis::Vertical)
    }

    /// 等分磁吸像素阈值（`gutter_size * 2.0`）。
    #[must_use]
    pub fn snap_threshold_px(&self) -> f32 {
        self.gutter_size * 2.0
    }

    /// 容器沿主轴的总长度。
    #[must_use]
    pub fn total_extent(&self) -> f32 {
        if self.is_horizontal() {
            self.rect.width()
        } else {
            self.rect.height()
        }
    }

    /// 扣除 `(pane_count - 1)` 根分隔槽后可供所有面板分配的净长度。
    #[must_use]
    pub fn available_extent(&self, pane_count: usize) -> f32 {
        let gutters = pane_count.saturating_sub(1) as f32;
        (self.total_extent() - gutters * self.gutter_size).max(0.0)
    }

    /// 扣除顶部死区后的有效可交互分隔槽矩形。
    #[must_use]
    pub fn interactive_gutter(&self, gutter: Rect) -> Rect {
        if !self.is_horizontal() {
            return gutter;
        }
        let dead = self.top_dead_zone.max(0.0).min(gutter.size.y);
        Rect::new(
            gutter.origin.x,
            gutter.origin.y + dead,
            gutter.size.x,
            (gutter.size.y - dead).max(0.0),
        )
    }

    /// 计算相邻两栏总净长度 `pair_extent` 下允许的局部比例区间 `[low, high]`。
    ///
    /// 当 `2.0 * min_pane_extent > pair_extent` 时自动退化为 `pair_extent / 2.0`。
    #[must_use]
    pub fn pair_ratio_bounds(&self, pair_extent: f32) -> (f32, f32) {
        let r_low = self.min_ratio.clamp(0.0, 1.0);
        let r_high = self.max_ratio.clamp(0.0, 1.0);
        if pair_extent <= 0.0 {
            return if r_low > r_high {
                let mid = (r_low + r_high) * 0.5;
                (mid, mid)
            } else {
                (r_low, r_high)
            };
        }
        let eff_min = if 2.0 * self.min_pane_extent > pair_extent {
            pair_extent * 0.5
        } else {
            self.min_pane_extent
        };
        let px_low = (eff_min / pair_extent).clamp(0.0, 1.0);
        let px_high = (1.0 - px_low).clamp(0.0, 1.0);
        let low = px_low.max(r_low);
        let high = px_high.min(r_high);
        if low > high {
            let mid = ((low + high) * 0.5).clamp(0.0, 1.0);
            (mid, mid)
        } else {
            (low, high)
        }
    }
}

/// 归一化权重数组；若不足 2 项或总和非法，则退化为均分权重。
fn normalize_weights(weights: &[f32], fallback_count: usize) -> Vec<f32> {
    if weights.len() >= 2 {
        let sanitized: Vec<f32> = weights
            .iter()
            .map(|&w| if w.is_finite() && w > 0.0 { w } else { 0.0 })
            .collect();
        let sum: f32 = sanitized.iter().sum();
        if sum > 1e-6 {
            return sanitized.into_iter().map(|w| w / sum).collect();
        }
    }
    let count = weights.len().max(fallback_count).max(2);
    vec![1.0 / count as f32; count]
}

/// 存储任意 N 路权重与拖拽状态的多重分割容器状态。
#[derive(Clone, Debug, PartialEq)]
pub struct MultiSplitState {
    /// 已提交的 N 路归一化权重数组（长度 `>= 2`）。
    pub ratios: Vec<f32>,
    /// 拖拽过程中的临时预览权重数组（松手提交后清空）。
    pub preview_ratios: Option<Vec<f32>>,
    /// 当前正在拖拽的分隔槽索引（`0..N-1`）。
    pub dragging_gutter: Option<usize>,
    /// 当前处于等分磁吸态的分隔槽索引。
    pub snapped_gutter: Option<usize>,
    /// 当前悬停的分隔槽索引。
    pub hovered_gutter: Option<usize>,
}

impl Default for MultiSplitState {
    fn default() -> Self {
        Self::new(3)
    }
}

impl MultiSplitState {
    /// 创建等分的 N 路状态（`count` 至少为 2）。
    #[must_use]
    pub fn new(count: usize) -> Self {
        let count = count.max(2);
        let equal = 1.0 / count as f32;
        Self {
            ratios: vec![equal; count],
            preview_ratios: None,
            dragging_gutter: None,
            snapped_gutter: None,
            hovered_gutter: None,
        }
    }

    /// 由任意正权重数组构建 N 路状态（自动归一化）。
    #[must_use]
    pub fn from_weights(weights: Vec<f32>) -> Self {
        let normalized = normalize_weights(&weights, 2);
        Self {
            ratios: normalized,
            preview_ratios: None,
            dragging_gutter: None,
            snapped_gutter: None,
            hovered_gutter: None,
        }
    }

    /// 当前生效权重视图（拖动中返回临时预览权重，空闲时返回已提交权重）。
    #[must_use]
    pub fn weights(&self) -> &[f32] {
        self.preview_ratios.as_deref().unwrap_or(&self.ratios)
    }

    /// 已提交的权重数组。
    #[must_use]
    pub fn committed_weights(&self) -> &[f32] {
        &self.ratios
    }

    /// 非拖动期间同步外部受控权重数组；拖动期间保留实时预览不被覆盖。
    pub fn sync_weights(&mut self, weights: &[f32]) {
        if self.dragging_gutter.is_some() {
            return;
        }
        self.ratios = normalize_weights(weights, self.ratios.len().max(2));
        self.preview_ratios = None;
        self.snapped_gutter = None;
    }

    /// 解析与 `desc` 对齐的有效归一化权重快照。
    fn resolved_weights(&self, desc: &MultiSplitDesc) -> Vec<f32> {
        let active = self.weights();
        if active.len() >= 2 {
            normalize_weights(active, desc.count)
        } else {
            normalize_weights(&[], desc.count)
        }
    }

    /// 计算所有 N 个面板的布局矩形（互不重叠，严格扣除 `N - 1` 根分隔槽）。
    #[must_use]
    pub fn pane_rects(&self, desc: &MultiSplitDesc) -> Vec<Rect> {
        let weights = self.resolved_weights(desc);
        let n = weights.len();
        let avail = desc.available_extent(n);
        let mut rects = Vec::with_capacity(n);
        let mut cursor = if desc.is_horizontal() {
            desc.rect.origin.x
        } else {
            desc.rect.origin.y
        };
        for (idx, &w) in weights.iter().enumerate() {
            let extent = avail * w;
            let r = if desc.is_horizontal() {
                Rect::new(cursor, desc.rect.origin.y, extent, desc.rect.height())
            } else {
                Rect::new(desc.rect.origin.x, cursor, desc.rect.width(), extent)
            };
            rects.push(r);
            cursor += extent;
            if idx + 1 < n {
                cursor += desc.gutter_size;
            }
        }
        rects
    }

    /// 计算全部 `N - 1` 根分隔槽的几何矩形（未裁切顶部死区）。
    #[must_use]
    pub fn gutter_rects(&self, desc: &MultiSplitDesc) -> Vec<Rect> {
        let weights = self.resolved_weights(desc);
        let n = weights.len();
        let gutter_count = n.saturating_sub(1);
        let avail = desc.available_extent(n);
        let mut gutters = Vec::with_capacity(gutter_count);
        let mut cursor = if desc.is_horizontal() {
            desc.rect.origin.x
        } else {
            desc.rect.origin.y
        };
        for &w in weights.iter().take(gutter_count) {
            cursor += avail * w;
            let g = if desc.is_horizontal() {
                Rect::new(
                    cursor,
                    desc.rect.origin.y,
                    desc.gutter_size,
                    desc.rect.height(),
                )
            } else {
                Rect::new(
                    desc.rect.origin.x,
                    cursor,
                    desc.rect.width(),
                    desc.gutter_size,
                )
            };
            gutters.push(g);
            cursor += desc.gutter_size;
        }
        gutters
    }

    /// 命中测试：返回包含 `pos` 的分隔槽索引（遵循 `top_dead_zone`）。
    #[must_use]
    pub fn hit_gutter(&self, desc: &MultiSplitDesc, pos: Vec2) -> Option<usize> {
        self.gutter_rects(desc)
            .into_iter()
            .enumerate()
            .find(|(_, g)| desc.interactive_gutter(*g).contains_point(pos))
            .map(|(idx, _)| idx)
    }

    /// 开始拖拽第 `gutter_index` 根分隔槽。
    pub fn begin_drag(&mut self, desc: &MultiSplitDesc, gutter_index: usize) -> bool {
        let weights = self.resolved_weights(desc);
        if gutter_index + 1 >= weights.len() {
            return false;
        }
        self.ratios = weights.clone();
        self.preview_ratios = Some(weights);
        self.dragging_gutter = Some(gutter_index);
        self.snapped_gutter = None;
        true
    }

    /// 按指针位置拖拽当前激活的第 `i` 根分隔槽：
    /// 仅调整相邻两栏 `weights[i]` 与 `weights[i + 1]`，其余兄弟栏严格不变。
    pub fn drag_to(&mut self, desc: &MultiSplitDesc, pos: Vec2) -> bool {
        let Some(i) = self.dragging_gutter else {
            return false;
        };
        let mut weights = self
            .preview_ratios
            .clone()
            .unwrap_or_else(|| self.resolved_weights(desc));
        let n = weights.len();
        if i + 1 >= n {
            return false;
        }
        let total_w: f32 = weights.iter().sum::<f32>().max(1e-6);
        let pair_weight = weights[i] + weights[i + 1];
        if pair_weight <= 1e-6 {
            return false;
        }
        let avail = desc.available_extent(n);
        let pair_extent = avail * (pair_weight / total_w);
        let prefix_weight: f32 = weights[..i].iter().sum();
        let origin_axis = if desc.is_horizontal() {
            desc.rect.origin.x
        } else {
            desc.rect.origin.y
        };
        let pointer_axis = if desc.is_horizontal() { pos.x } else { pos.y };
        let pair_start =
            origin_axis + avail * (prefix_weight / total_w) + (i as f32) * desc.gutter_size;
        let raw_offset = pointer_axis - pair_start - desc.gutter_size * 0.5;
        let raw_local = if pair_extent > 0.0 {
            raw_offset / pair_extent
        } else {
            0.5
        };

        let (low, high) = desc.pair_ratio_bounds(pair_extent);
        let mut local = raw_local.clamp(low, high);
        let mut snapped = false;
        if desc.snap_to_equal && pair_extent > 0.0 {
            let equal_local = 0.5_f32.clamp(low, high);
            let dist_px = (local - equal_local).abs() * pair_extent;
            if dist_px <= desc.snap_threshold_px() {
                local = equal_local;
                snapped = true;
            }
        }

        let new_first = pair_weight * local;
        let new_second = pair_weight - new_first;
        let changed = (weights[i] - new_first).abs() > 1e-6
            || (weights[i + 1] - new_second).abs() > 1e-6
            || (self.snapped_gutter == Some(i)) != snapped;
        weights[i] = new_first;
        weights[i + 1] = new_second;
        self.preview_ratios = Some(weights);
        self.snapped_gutter = snapped.then_some(i);
        changed
    }

    /// 结束拖拽并提交临时预览权重；若权重发生变化则返回提交后的权重数组。
    pub fn commit_drag(&mut self) -> Option<Vec<f32>> {
        self.dragging_gutter?;
        self.dragging_gutter = None;
        self.snapped_gutter = None;
        let preview = self.preview_ratios.take()?;
        let changed = preview.len() != self.ratios.len()
            || preview
                .iter()
                .zip(self.ratios.iter())
                .any(|(a, b)| (a - b).abs() > 1e-6);
        self.ratios = preview;
        changed.then(|| self.ratios.clone())
    }

    /// 双击第 `gutter_index` 根分隔槽：将相邻两栏 `weights[i]` 与 `weights[i + 1]` 复位为等分，
    /// 不影响其他兄弟栏。
    pub fn reset_gutter_to_equal(&mut self, desc: &MultiSplitDesc, gutter_index: usize) -> bool {
        let mut weights = self.resolved_weights(desc);
        if gutter_index + 1 >= weights.len() {
            return false;
        }
        let pair_weight = weights[gutter_index] + weights[gutter_index + 1];
        let half = pair_weight * 0.5;
        let changed = (weights[gutter_index] - half).abs() > 1e-6
            || (weights[gutter_index + 1] - half).abs() > 1e-6;
        weights[gutter_index] = half;
        weights[gutter_index + 1] = pair_weight - half;
        self.ratios = weights;
        self.preview_ratios = None;
        self.dragging_gutter = None;
        self.snapped_gutter = None;
        changed
    }
}

/// 发射任意 N 路多重分割容器的图元与命中区域。
#[must_use]
pub fn emit_multi_split(
    node: u64,
    desc: &MultiSplitDesc,
    state: &MultiSplitState,
    control: ControlState,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    let z = 700u16;

    // 1. 容器背景（纯分屏容器默认透明透出父级底板，保留图元槽位）
    out.primitives
        .push(surface(rect, desc.radius, Token::NONE, z));

    // 2. 任意 N - 1 条分隔槽统一委托至唯一分割条原语 `emit_splitter_bar`，
    // 每根分隔槽携带独立 `sub_hits`、`sub_a11y` 与 `Dots` 抓手。
    let weights = state.resolved_weights(desc);
    let gutters = state.gutter_rects(desc);
    let gutter_count = gutters.len();

    for (g_idx, gutter_rect) in gutters.into_iter().enumerate() {
        let interactive = desc.interactive_gutter(gutter_rect);
        if interactive.width() <= 0.0 || interactive.height() <= 0.0 {
            continue;
        }
        let is_dragging = !control.disabled && state.dragging_gutter == Some(g_idx);
        let is_snapped = is_dragging && state.snapped_gutter == Some(g_idx);
        let is_hovered = !control.disabled && state.hovered_gutter == Some(g_idx);
        let pair_sum = weights
            .get(g_idx)
            .zip(weights.get(g_idx + 1))
            .map_or(1.0, |(&a, &b)| a + b);
        let local_ratio = if pair_sum > 1e-6 {
            weights.get(g_idx).copied().unwrap_or(0.5) / pair_sum
        } else {
            0.5
        };
        let local_percent = (local_ratio * 100.0).round();
        let z_offset = (g_idx as u16).min(100);
        let gutter_key = multi_split_gutter_node(node, g_idx);

        let bar_desc = SplitterBarDesc::new(interactive, desc.axis)
            .with_align(SplitterLineAlign::Center)
            .with_grip_style(SplitGripStyle::Dots)
            .with_idle_visible(true)
            .with_divider_size(desc.divider_size)
            .with_hit_layer(BUTTON_LAYER)
            .with_z(z + 1 + z_offset)
            .with_a11y_label(format!("Split pane divider {}", g_idx + 1))
            .with_numeric_range(f64::from(local_percent), 0.0, 100.0, Some(5.0))
            .with_value_text(format!("{local_percent:.0}%"));
        let bar_state = SplitterBarState {
            dragging: is_dragging,
            snapped: is_snapped,
            drag_origin: None,
        };
        let bar_control = ControlState {
            phase: if is_dragging {
                PointerPhase::Pressed
            } else if is_hovered {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: false,
            focus_visible: false,
            disabled: control.disabled,
            selected: false,
        };
        let bar_out = emit_splitter_bar(
            gutter_key,
            &bar_desc,
            bar_state,
            bar_control,
            SplitterBarTokens::standard(),
        );
        out.primitives.extend(bar_out.primitives);
        if let Some(sub_hit) = bar_out.hit {
            out.sub_hits.push(sub_hit);
        }
        if let Some(sub_a11y) = bar_out.a11y {
            out.sub_a11y.push((gutter_key, sub_a11y));
        }
        out.focus_emits.extend(bar_out.focus_emits);
    }

    let overlay_z = z + 1 + (gutter_count as u16).min(100);

    // 3. 容器轮廓线
    out.primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        if control.focused {
            Token::PRIMARY
        } else {
            Token::OUTLINE
        },
        1.0,
        0.0,
        overlay_z + 1,
    ));

    // 4. 焦点环
    if control.focus_visible && !control.disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, desc.radius));
    }

    let cursor = splitter_cursor(desc.axis);
    out.hit = (!control.disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [desc.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(cursor)
    });

    out.a11y = Some(
        A11yNode::new(Role::Splitter, "Multi split", rect)
            .clickable()
            .disabled(control.disabled),
    );
    out.focusable = !control.disabled;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_n_way_layout_emits_n_minus_one_gutters() {
        for n in [2usize, 3, 4, 5] {
            let desc = MultiSplitDesc::new(Rect::new(0.0, 0.0, 1200.0, 400.0), n);
            let state = MultiSplitState::new(n);
            let panes = state.pane_rects(&desc);
            let gutters = state.gutter_rects(&desc);
            assert_eq!(panes.len(), n);
            assert_eq!(gutters.len(), n - 1);

            let out = emit_multi_split(1, &desc, &state, ControlState::default());
            // 1 背景 + (n - 1) × (1 分隔线 + 3 圆点抓手) + 1 轮廓线。
            assert_eq!(out.primitives.len(), 1 + (n - 1) * 4 + 1);
            assert_eq!(out.sub_hits.len(), n - 1);
            assert_eq!(out.sub_a11y.len(), n - 1);
        }
    }

    #[test]
    fn dragging_gutter_adjusts_only_adjacent_pair_and_preserves_siblings() {
        let desc = MultiSplitDesc::new(Rect::new(0.0, 0.0, 1624.0, 400.0), 4)
            .with_gutter_size(8.0)
            .with_snap_to_equal(false);
        let mut state = MultiSplitState::from_weights(vec![0.25, 0.25, 0.25, 0.25]);
        let before = state.committed_weights().to_vec();

        // 拖动第 1 根分隔条（位于面板 1 与面板 2 之间），面板 0 与面板 3 权重必须严格不变。
        assert!(state.begin_drag(&desc, 1));
        assert!(state.drag_to(&desc, Vec2::new(960.0, 200.0)));
        let preview = state.weights().to_vec();
        assert!((preview[0] - before[0]).abs() < 1e-6);
        assert!((preview[3] - before[3]).abs() < 1e-6);
        assert!((preview[1] + preview[2] - (before[1] + before[2])).abs() < 1e-6);
        assert!(preview[1] > before[1]);
        assert!(preview[2] < before[2]);

        // 拖动中未提交，committed_weights 仍为原值。
        assert_eq!(state.committed_weights(), before.as_slice());

        let committed = state.commit_drag().expect("drag should commit new weights");
        assert_eq!(committed, preview);
        assert_eq!(state.committed_weights(), preview.as_slice());
    }

    #[test]
    fn dual_clamping_enforces_ratio_bounds_min_pixels_and_narrow_degradation() {
        // 宽容器：pair_extent = 1000，180/1000 = 0.18 < 0.20 -> [0.20, 0.80] 主导。
        let wide_desc = MultiSplitDesc::new(Rect::new(0.0, 0.0, 1008.0, 300.0), 2)
            .with_gutter_size(8.0)
            .with_snap_to_equal(false);
        let mut wide_state = MultiSplitState::from_weights(vec![0.5, 0.5]);
        assert!(wide_state.begin_drag(&wide_desc, 0));
        wide_state.drag_to(&wide_desc, Vec2::new(990.0, 150.0));
        assert!((wide_state.weights()[0] - 0.80).abs() < 1e-4);
        wide_state.drag_to(&wide_desc, Vec2::new(10.0, 150.0));
        assert!((wide_state.weights()[0] - 0.20).abs() < 1e-4);

        // 中等容器：pair_extent = 600，180/600 = 0.30 > 0.20 -> 180px 主导。
        let mid_desc = MultiSplitDesc::new(Rect::new(0.0, 0.0, 608.0, 300.0), 2)
            .with_gutter_size(8.0)
            .with_snap_to_equal(false);
        let mut mid_state = MultiSplitState::from_weights(vec![0.5, 0.5]);
        assert!(mid_state.begin_drag(&mid_desc, 0));
        mid_state.drag_to(&mid_desc, Vec2::new(10.0, 150.0));
        assert!((mid_state.weights()[0] - 0.30).abs() < 1e-4);

        // 窄容器：pair_extent = 300，2*180 = 360 > 300 -> 退化为等分 0.5。
        let narrow_desc = MultiSplitDesc::new(Rect::new(0.0, 0.0, 308.0, 300.0), 2)
            .with_gutter_size(8.0)
            .with_snap_to_equal(false);
        let mut narrow_state = MultiSplitState::from_weights(vec![0.5, 0.5]);
        assert!(narrow_state.begin_drag(&narrow_desc, 0));
        narrow_state.drag_to(&narrow_desc, Vec2::new(280.0, 150.0));
        assert!((narrow_state.weights()[0] - 0.50).abs() < 1e-4);
    }

    #[test]
    fn magnetic_snap_and_double_click_reset_operate_locally_on_gutter() {
        let desc = MultiSplitDesc::new(Rect::new(0.0, 0.0, 1512.0, 400.0), 3)
            .with_gutter_size(6.0)
            .with_snap_to_equal(true);
        // 净宽 1500：三栏初始 300 / 700 / 500（权重 0.2 / 0.4667 / 0.3333）。
        let mut state = MultiSplitState::from_weights(vec![300.0, 700.0, 500.0]);
        let third_before = state.committed_weights()[2];

        // 相邻前两栏总宽 1000，等分点 x = 500 + 3 = 503；拖动至 511（偏差 8px <= 12px）应磁吸。
        assert!(state.begin_drag(&desc, 0));
        state.drag_to(&desc, Vec2::new(511.0, 200.0));
        assert_eq!(state.snapped_gutter, Some(0));
        assert!((state.weights()[0] - state.weights()[1]).abs() < 1e-5);
        assert!((state.weights()[2] - third_before).abs() < 1e-6);

        // 拖离磁吸区后提交，再双击第 0 根分隔条复位前两栏为等分，第 2 栏不受影响。
        state.drag_to(&desc, Vec2::new(720.0, 200.0));
        assert_eq!(state.snapped_gutter, None);
        let _ = state.commit_drag();
        assert!((state.committed_weights()[0] - state.committed_weights()[1]).abs() > 0.1);

        assert!(state.reset_gutter_to_equal(&desc, 0));
        assert!((state.committed_weights()[0] - state.committed_weights()[1]).abs() < 1e-6);
        assert!((state.committed_weights()[2] - third_before).abs() < 1e-6);
    }

    #[test]
    fn controlled_sync_updates_when_idle_and_preserves_active_drag_preview() {
        let desc = MultiSplitDesc::new(Rect::new(0.0, 0.0, 1008.0, 300.0), 2).with_gutter_size(8.0);
        let mut state = MultiSplitState::from_weights(vec![0.5, 0.5]);
        state.sync_weights(&[0.3, 0.7]);
        assert!((state.committed_weights()[0] - 0.3).abs() < 1e-6);

        assert!(state.begin_drag(&desc, 0));
        state.drag_to(&desc, Vec2::new(700.0, 150.0));
        let during_drag = state.weights()[0];
        // 拖拽期间外部同步不得冲掉当前预览。
        state.sync_weights(&[0.25, 0.75]);
        assert!((state.weights()[0] - during_drag).abs() < 1e-6);
    }
}
