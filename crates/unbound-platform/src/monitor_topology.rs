//! 多显示器工作区零死区物理像素拓扑求解器与 X11 多屏工作区/DPI 纯逻辑解析。
//!
//! 本模块零平台依赖，所有坐标运算均在 64 位物理像素坐标系中完成，
//! 彻底规避混合 DPI 多屏环境下逻辑边缘换算造成的缝隙、重叠与溢出问题：
//! * [`solve_window_topology`]：在 `⋃ work_area_i`（严格零死区）内按单屏优先、
//!   单屏放不下时在多屏最大轴对齐内接矩形集合中按优先容纳目标（或最大可用面积）
//!   且最贴近参考锚点的原则择优，结合物理 min/max 约束返回合法外框与归属屏 `scale_factor`；
//! * [`maximal_work_area_rects`] 与 [`is_rect_contained_in_work_areas`]：精确枚举
//!   工作区并集的最大轴对齐合法内接矩形并校验零死区包含关系；
//! * [`compute_x11_monitor_work_area`]、[`parse_xft_dpi_from_resource_manager`] 与
//!   [`resolve_x11_scale_factor`]：为 Linux X11 `enumerate_monitors` 提供跨平台可单测的
//!   `_NET_WORKAREA` 交集、`_NET_WM_STRUT_PARTIAL` 面板扣除与真实 DPI 缩放因子解析。

use std::cmp::Reverse;

use crate::floating::MonitorBounds;
use crate::window::ScreenRect;

/// 内部 64 位半开物理矩形 `[left, right) × [top, bottom)`。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Rect64 {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Rect64 {
    const fn from_screen_rect(rect: ScreenRect) -> Option<Self> {
        if rect.is_empty() {
            return None;
        }
        let left = rect.x as i64;
        let top = rect.y as i64;
        let right = left + rect.width as i64;
        let bottom = top + rect.height as i64;
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    const fn width(&self) -> u64 {
        (self.right - self.left) as u64
    }

    const fn height(&self) -> u64 {
        (self.bottom - self.top) as u64
    }

    const fn contains_point(&self, x: i64, y: i64) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    const fn contains_rect(&self, other: Self) -> bool {
        other.left >= self.left
            && other.right <= self.right
            && other.top >= self.top
            && other.bottom <= self.bottom
    }

    const fn intersection(&self, other: Self) -> Option<Self> {
        let left = if self.left > other.left {
            self.left
        } else {
            other.left
        };
        let top = if self.top > other.top {
            self.top
        } else {
            other.top
        };
        let right = if self.right < other.right {
            self.right
        } else {
            other.right
        };
        let bottom = if self.bottom < other.bottom {
            self.bottom
        } else {
            other.bottom
        };
        if right > left && bottom > top {
            Some(Self {
                left,
                top,
                right,
                bottom,
            })
        } else {
            None
        }
    }

    const fn area(&self) -> u128 {
        (self.width() as u128) * (self.height() as u128)
    }

    fn to_screen_rect(self) -> ScreenRect {
        let x = self.left.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let y = self.top.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let width = u32::try_from(self.width()).unwrap_or(u32::MAX).max(1);
        let height = u32::try_from(self.height()).unwrap_or(u32::MAX).max(1);
        ScreenRect::new(x, y, width, height)
    }
}

/// 拓扑求解参考物理锚点的语义。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TopologyAnchorKind {
    /// 参考点表示期望窗口外框的物理中心点（默认）。
    #[default]
    Center,
    /// 参考点表示期望窗口外框的物理左上角坐标。
    TopLeft,
}

/// 多屏工作区物理像素拓扑求解请求。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TopologySolveRequest {
    /// 期望窗口外框物理像素宽度（`0` 将被规范化为至少 `1`）。
    pub desired_width: u32,
    /// 期望窗口外框物理像素高度（`0` 将被规范化为至少 `1`）。
    pub desired_height: u32,
    /// 参考物理锚点 X 坐标。
    pub anchor_x: i32,
    /// 参考物理锚点 Y 坐标。
    pub anchor_y: i32,
    /// 参考锚点语义（默认中心点锚定）。
    pub anchor_kind: TopologyAnchorKind,
    /// 物理像素最小宽度下限（`None` 表示仅保底 `1` 像素）。
    pub min_width: Option<u32>,
    /// 物理像素最小高度下限（`None` 表示仅保底 `1` 像素）。
    pub min_height: Option<u32>,
    /// 物理像素最大宽度上限（`None` 表示仅受可用工作区限制）。
    pub max_width: Option<u32>,
    /// 物理像素最大高度上限（`None` 表示仅受可用工作区限制）。
    pub max_height: Option<u32>,
}

impl TopologySolveRequest {
    /// 构造以 `(anchor_x, anchor_y)` 为物理中心点的求解请求。
    #[must_use]
    pub const fn centered(
        desired_width: u32,
        desired_height: u32,
        anchor_x: i32,
        anchor_y: i32,
    ) -> Self {
        Self {
            desired_width,
            desired_height,
            anchor_x,
            anchor_y,
            anchor_kind: TopologyAnchorKind::Center,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
        }
    }

    /// 构造以 `(anchor_x, anchor_y)` 为物理左上角的求解请求。
    #[must_use]
    pub const fn top_left(
        desired_width: u32,
        desired_height: u32,
        anchor_x: i32,
        anchor_y: i32,
    ) -> Self {
        Self {
            desired_width,
            desired_height,
            anchor_x,
            anchor_y,
            anchor_kind: TopologyAnchorKind::TopLeft,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
        }
    }

    /// 设置物理像素最小尺寸下限。
    #[must_use]
    pub const fn with_min_size(mut self, min_width: u32, min_height: u32) -> Self {
        self.min_width = Some(min_width);
        self.min_height = Some(min_height);
        self
    }

    /// 设置物理像素最大尺寸上限。
    #[must_use]
    pub const fn with_max_size(mut self, max_width: u32, max_height: u32) -> Self {
        self.max_width = Some(max_width);
        self.max_height = Some(max_height);
        self
    }
}

/// 多屏工作区物理像素拓扑求解结果。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TopologySolveResult {
    /// 最终合法物理外框矩形（100% 包含于 `⋃ work_area_i`，宽和高均至少为 `1`）。
    pub outer_rect: ScreenRect,
    /// 目标归属显示器的 DPI 缩放因子（始终为有限正数，无效时回退 `1.0`）。
    pub scale_factor: f64,
    /// 目标归属显示器在输入 `monitors` 切片中的索引。
    pub monitor_index: usize,
    /// 最终外框是否跨越多个显示器工作区（`false` 表示完全落入单屏工作区）。
    pub spans_multiple_monitors: bool,
    /// 最终外框尺寸是否因工作区边界或 min/max 约束偏离了原始期望尺寸。
    pub size_clamped: bool,
}

/// 计算两个物理屏幕矩形的交集；无重叠或任一为空时返回 `None`。
#[must_use]
pub fn rect_intersection(a: ScreenRect, b: ScreenRect) -> Option<ScreenRect> {
    let ra = Rect64::from_screen_rect(a)?;
    let rb = Rect64::from_screen_rect(b)?;
    ra.intersection(rb).map(Rect64::to_screen_rect)
}

/// 规范化显示器缩放因子，避免 `NaN`、无穷大或非正值污染计算。
#[must_use]
fn sanitize_scale_factor(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// 计算点 `(px, py)` 到矩形 `rect` 边界的平方欧氏距离（点在矩形内时为 `0`）。
fn point_to_rect_dist_sq(px: i64, py: i64, rect: Rect64) -> u128 {
    let max_x = rect.right - 1;
    let max_y = rect.bottom - 1;
    let dx = if px < rect.left {
        rect.left - px
    } else if px > max_x {
        px - max_x
    } else {
        0
    };
    let dy = if py < rect.top {
        rect.top - py
    } else if py > max_y {
        py - max_y
    } else {
        0
    };
    let dx128 = i128::from(dx);
    let dy128 = i128::from(dy);
    (dx128 * dx128 + dy128 * dy128) as u128
}

/// 在给定显示器切片中定位参考物理锚点的当前归属屏索引。
///
/// 优先级：
/// 1. `work_area` 精确包含锚点（并列时优先主屏）；
/// 2. `monitor_rect` 精确包含锚点（如锚点落在任务栏上，并列时优先主屏）；
/// 3. 距 `work_area` 最近的显示器（距离相同时优先主屏）。
fn select_anchor_monitor_index(
    valid_monitors: &[(usize, MonitorBounds, Rect64)],
    anchor_x: i64,
    anchor_y: i64,
) -> usize {
    if let Some(&(idx, _, _)) = valid_monitors
        .iter()
        .filter(|(_, _, wa)| wa.contains_point(anchor_x, anchor_y))
        .min_by_key(|(idx, mon, _)| (u8::from(!mon.is_primary), *idx))
    {
        return idx;
    }

    if let Some(&(idx, _, _)) = valid_monitors
        .iter()
        .filter(|(_, mon, _)| {
            Rect64::from_screen_rect(mon.monitor_rect)
                .is_some_and(|mr| mr.contains_point(anchor_x, anchor_y))
        })
        .min_by_key(|(idx, mon, _)| (u8::from(!mon.is_primary), *idx))
    {
        return idx;
    }

    valid_monitors
        .iter()
        .min_by_key(|(idx, mon, wa)| {
            (
                point_to_rect_dist_sq(anchor_x, anchor_y, *wa),
                u8::from(!mon.is_primary),
                *idx,
            )
        })
        .map_or(0, |(idx, _, _)| *idx)
}

/// 根据最终外框判定目标归属显示器索引。
///
/// 优先选择与 `outer_rect` 工作区交集面积最大的显示器；并列时优先包含外框中心点、
/// 再优先主屏、最后按输入顺序稳定决胜。
fn select_owner_monitor_for_rect(
    valid_monitors: &[(usize, MonitorBounds, Rect64)],
    rect: Rect64,
) -> (usize, f64) {
    let center_x = rect.left + (rect.right - rect.left) / 2;
    let center_y = rect.top + (rect.bottom - rect.top) / 2;

    let best = valid_monitors
        .iter()
        .min_by_key(|(idx, mon, wa)| {
            let overlap = wa.intersection(rect).map_or(0, |r| r.area());
            let contains_center = wa.contains_point(center_x, center_y);
            (
                Reverse(overlap),
                u8::from(!contains_center),
                u8::from(!mon.is_primary),
                *idx,
            )
        })
        .copied();

    match best {
        Some((idx, mon, _)) => (idx, sanitize_scale_factor(mon.scale_factor)),
        None => (0, 1.0),
    }
}

/// 在合法容器矩形 `container` 内按目标尺寸与参考锚点落位，并计算与锚点的平方距离。
fn place_in_container(
    container: Rect64,
    target_w: u64,
    target_h: u64,
    anchor_x: i64,
    anchor_y: i64,
    anchor_kind: TopologyAnchorKind,
) -> (Rect64, u128) {
    let w = target_w.min(container.width()).max(1);
    let h = target_h.min(container.height()).max(1);
    let w_i64 = w as i64;
    let h_i64 = h as i64;

    let (desired_left, desired_top) = match anchor_kind {
        TopologyAnchorKind::Center => (anchor_x - w_i64 / 2, anchor_y - h_i64 / 2),
        TopologyAnchorKind::TopLeft => (anchor_x, anchor_y),
    };

    let max_left = container.right - w_i64;
    let max_top = container.bottom - h_i64;
    let left = desired_left.clamp(container.left, max_left);
    let top = desired_top.clamp(container.top, max_top);
    let placed = Rect64 {
        left,
        top,
        right: left + w_i64,
        bottom: top + h_i64,
    };

    let dist_sq = match anchor_kind {
        TopologyAnchorKind::Center => {
            // 使用 2 倍坐标避免奇数尺寸整除截断误差。
            let dx = i128::from(placed.left) + i128::from(placed.right) - 2 * i128::from(anchor_x);
            let dy = i128::from(placed.top) + i128::from(placed.bottom) - 2 * i128::from(anchor_y);
            (dx * dx + dy * dy) as u128
        }
        TopologyAnchorKind::TopLeft => {
            let dx = i128::from(placed.left) - i128::from(anchor_x);
            let dy = i128::from(placed.top) - i128::from(anchor_y);
            (dx * dx + dy * dy) as u128
        }
    };

    (placed, dist_sq)
}

/// 基于坐标压缩网格，精确枚举工作区并集 `⋃ work_area_i` 的所有最大轴对齐合法内接矩形。
fn compute_maximal_rects_64(work_areas: &[Rect64]) -> Vec<Rect64> {
    if work_areas.is_empty() {
        return Vec::new();
    }

    let mut xs = Vec::with_capacity(work_areas.len() * 2);
    let mut ys = Vec::with_capacity(work_areas.len() * 2);
    for wa in work_areas {
        xs.push(wa.left);
        xs.push(wa.right);
        ys.push(wa.top);
        ys.push(wa.bottom);
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();

    if xs.len() < 2 || ys.len() < 2 {
        return Vec::new();
    }

    let cols = xs.len() - 1;
    let rows = ys.len() - 1;
    let mut covered = vec![false; rows * cols];

    for r in 0..rows {
        let cell_top = ys[r];
        let cell_bottom = ys[r + 1];
        for c in 0..cols {
            let cell_left = xs[c];
            let cell_right = xs[c + 1];
            let cell = Rect64 {
                left: cell_left,
                top: cell_top,
                right: cell_right,
                bottom: cell_bottom,
            };
            if work_areas.iter().any(|wa| wa.contains_rect(cell)) {
                covered[r * cols + c] = true;
            }
        }
    }

    let mut heights = vec![0usize; cols];
    let mut maximal = Vec::new();

    for r in 0..rows {
        for c in 0..cols {
            if covered[r * cols + c] {
                heights[c] += 1;
            } else {
                heights[c] = 0;
            }
        }

        for c in 0..cols {
            let h = heights[c];
            if h == 0 {
                continue;
            }
            let mut left_col = c;
            while left_col > 0 && heights[left_col - 1] >= h {
                left_col -= 1;
            }
            let mut right_col = c;
            while right_col + 1 < cols && heights[right_col + 1] >= h {
                right_col += 1;
            }

            // 若下一行在 [left_col..=right_col] 全部被覆盖，则当前矩形可继续向下扩展，非极大。
            let extendable_down =
                r + 1 < rows && (left_col..=right_col).all(|k| covered[(r + 1) * cols + k]);
            if extendable_down {
                continue;
            }

            let top_row = r + 1 - h;
            let rect = Rect64 {
                left: xs[left_col],
                top: ys[top_row],
                right: xs[right_col + 1],
                bottom: ys[r + 1],
            };
            if !maximal.contains(&rect) {
                maximal.push(rect);
            }
        }
    }

    maximal
}

/// 枚举给定显示器列表的 `work_area` 并集所形成的所有最大轴对齐合法内接矩形（零死区）。
#[must_use]
pub fn maximal_work_area_rects(monitors: &[MonitorBounds]) -> Vec<ScreenRect> {
    let work_areas: Vec<Rect64> = monitors
        .iter()
        .filter_map(|m| Rect64::from_screen_rect(m.work_area))
        .collect();
    compute_maximal_rects_64(&work_areas)
        .into_iter()
        .map(Rect64::to_screen_rect)
        .collect()
}

/// 精确判定物理矩形 `rect` 是否 100% 完全包含于 `monitors` 的工作区并集 `⋃ work_area_i`（零死区）。
#[must_use]
pub fn is_rect_contained_in_work_areas(rect: ScreenRect, monitors: &[MonitorBounds]) -> bool {
    let Some(target) = Rect64::from_screen_rect(rect) else {
        return false;
    };
    let clipped_areas: Vec<Rect64> = monitors
        .iter()
        .filter_map(|m| Rect64::from_screen_rect(m.work_area)?.intersection(target))
        .collect();
    if clipped_areas.is_empty() {
        return false;
    }

    let mut xs = Vec::with_capacity(clipped_areas.len() * 2 + 2);
    let mut ys = Vec::with_capacity(clipped_areas.len() * 2 + 2);
    xs.push(target.left);
    xs.push(target.right);
    ys.push(target.top);
    ys.push(target.bottom);
    for wa in &clipped_areas {
        xs.push(wa.left);
        xs.push(wa.right);
        ys.push(wa.top);
        ys.push(wa.bottom);
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();

    for r in 0..(ys.len() - 1) {
        for c in 0..(xs.len() - 1) {
            let cell = Rect64 {
                left: xs[c],
                top: ys[r],
                right: xs[c + 1],
                bottom: ys[r + 1],
            };
            if !clipped_areas.iter().any(|wa| wa.contains_rect(cell)) {
                return false;
            }
        }
    }

    true
}

/// 在物理像素坐标系下求解完全落入多屏工作区并集（零死区）的窗口目标外框与归属屏缩放因子。
///
/// 求解策略：
/// 1. 结合物理像素 `min_width`/`min_height` 与 `max_width`/`max_height` 规范化目标尺寸；
/// 2. 定位参考锚点的当前归属屏：若该单屏 `work_area` 可完整容纳目标尺寸，优先在该单屏内就近落位；
/// 3. 若当前单屏无法容纳，则在多屏 `work_area` 并集的最大轴对齐合法内接矩形集合中，
///    按「优先完整容纳目标尺寸 → 优先满足最小尺寸 → 最大可用面积 → 最贴近参考物理锚点 → 优先不跨屏」
///    的顺序确定性择优；
/// 4. 保证输出矩形 100% 包含于 `⋃ work_area_i`（零死区）且宽、高均至少为 `1`；
/// 5. 若输入无任何有效非空 `work_area`，返回 `None`。
#[must_use]
pub fn solve_window_topology(
    monitors: &[MonitorBounds],
    request: TopologySolveRequest,
) -> Option<TopologySolveResult> {
    let valid_monitors: Vec<(usize, MonitorBounds, Rect64)> = monitors
        .iter()
        .enumerate()
        .filter_map(|(idx, &mon)| Rect64::from_screen_rect(mon.work_area).map(|wa| (idx, mon, wa)))
        .collect();
    if valid_monitors.is_empty() {
        return None;
    }

    let min_w = u64::from(request.min_width.unwrap_or(1).max(1));
    let min_h = u64::from(request.min_height.unwrap_or(1).max(1));
    let max_w = request.max_width.map(|m| u64::from(m).max(min_w));
    let max_h = request.max_height.map(|m| u64::from(m).max(min_h));

    let mut target_w = u64::from(request.desired_width).max(min_w);
    let mut target_h = u64::from(request.desired_height).max(min_h);
    if let Some(mw) = max_w {
        target_w = target_w.min(mw);
    }
    if let Some(mh) = max_h {
        target_h = target_h.min(mh);
    }

    let anchor_x = i64::from(request.anchor_x);
    let anchor_y = i64::from(request.anchor_y);

    // 1. 单屏优先：若当前归属屏单屏工作区即可完整容纳目标尺寸，直接在该屏就近落位。
    let anchor_mon_idx = select_anchor_monitor_index(&valid_monitors, anchor_x, anchor_y);
    if let Some(&(idx, mon, wa)) = valid_monitors
        .iter()
        .find(|(idx, _, _)| *idx == anchor_mon_idx)
    {
        if wa.width() >= target_w && wa.height() >= target_h {
            let (placed, _) = place_in_container(
                wa,
                target_w,
                target_h,
                anchor_x,
                anchor_y,
                request.anchor_kind,
            );
            let outer_rect = placed.to_screen_rect();
            let size_clamped = outer_rect.width != request.desired_width
                || outer_rect.height != request.desired_height;
            return Some(TopologySolveResult {
                outer_rect,
                scale_factor: sanitize_scale_factor(mon.scale_factor),
                monitor_index: idx,
                spans_multiple_monitors: false,
                size_clamped,
            });
        }
    }

    // 2. 单屏放不下：枚举多屏 work_area 并集的最大轴对齐合法内接矩形并择优。
    let work_areas: Vec<Rect64> = valid_monitors.iter().map(|(_, _, wa)| *wa).collect();
    let maximal_rects = compute_maximal_rects_64(&work_areas);

    #[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct CandidateRank {
        misses_target: u8,
        misses_min: u8,
        neg_area: Reverse<u128>,
        anchor_dist_sq: u128,
        spans_multi: u8,
        left: i64,
        top: i64,
    }

    let mut best_placed: Option<(Rect64, bool)> = None;
    let mut best_rank: Option<CandidateRank> = None;

    for container in maximal_rects {
        let (placed, dist_sq) = place_in_container(
            container,
            target_w,
            target_h,
            anchor_x,
            anchor_y,
            request.anchor_kind,
        );
        let fits_target = placed.width() == target_w && placed.height() == target_h;
        let fits_min = placed.width() >= min_w && placed.height() >= min_h;
        let spans_multi = !work_areas.iter().any(|wa| wa.contains_rect(placed));

        let rank = CandidateRank {
            misses_target: u8::from(!fits_target),
            misses_min: u8::from(!fits_min),
            neg_area: Reverse(placed.area()),
            anchor_dist_sq: dist_sq,
            spans_multi: u8::from(spans_multi),
            left: placed.left,
            top: placed.top,
        };
        if best_rank.is_none_or(|prev| rank < prev) {
            best_rank = Some(rank);
            best_placed = Some((placed, spans_multi));
        }
    }

    let (placed, spans_multiple_monitors) = best_placed?;
    let (monitor_index, scale_factor) = select_owner_monitor_for_rect(&valid_monitors, placed);
    let outer_rect = placed.to_screen_rect();
    let size_clamped =
        outer_rect.width != request.desired_width || outer_rect.height != request.desired_height;

    Some(TopologySolveResult {
        outer_rect,
        scale_factor,
        monitor_index,
        spans_multiple_monitors,
        size_clamped,
    })
}

/// X11 EWMH `_NET_WM_STRUT_PARTIAL`（12 项）或 `_NET_WM_STRUT`（4 项）面板边缘占用描述。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct X11StrutPartial {
    /// 根窗左边缘保留宽度（像素）。
    pub left: u32,
    /// 根窗右边缘保留宽度（像素）。
    pub right: u32,
    /// 根窗上边缘保留高度（像素）。
    pub top: u32,
    /// 根窗下边缘保留高度（像素）。
    pub bottom: u32,
    /// 左边缘保留带的起始 Y 坐标（闭区间）。
    pub left_start_y: u32,
    /// 左边缘保留带的结束 Y 坐标（闭区间）。
    pub left_end_y: u32,
    /// 右边缘保留带的起始 Y 坐标（闭区间）。
    pub right_start_y: u32,
    /// 右边缘保留带的结束 Y 坐标（闭区间）。
    pub right_end_y: u32,
    /// 上边缘保留带的起始 X 坐标（闭区间）。
    pub top_start_x: u32,
    /// 上边缘保留带的结束 X 坐标（闭区间）。
    pub top_end_x: u32,
    /// 下边缘保留带的起始 X 坐标（闭区间）。
    pub bottom_start_x: u32,
    /// 下边缘保留带的结束 X 坐标（闭区间）。
    pub bottom_end_x: u32,
}

impl X11StrutPartial {
    /// 从 X11 `CARDINAL` 属性值解析 `_NET_WM_STRUT_PARTIAL`（>=12 项）或 `_NET_WM_STRUT`（>=4 项）。
    #[must_use]
    pub fn from_cardinals(values: &[u32], root_width: u32, root_height: u32) -> Option<Self> {
        if values.len() < 4 || root_width == 0 || root_height == 0 {
            return None;
        }
        let left = values[0];
        let right = values[1];
        let top = values[2];
        let bottom = values[3];
        if left == 0 && right == 0 && top == 0 && bottom == 0 {
            return None;
        }
        if values.len() >= 12 {
            Some(Self {
                left,
                right,
                top,
                bottom,
                left_start_y: values[4],
                left_end_y: values[5],
                right_start_y: values[6],
                right_end_y: values[7],
                top_start_x: values[8],
                top_end_x: values[9],
                bottom_start_x: values[10],
                bottom_end_x: values[11],
            })
        } else {
            let max_x = root_width.saturating_sub(1);
            let max_y = root_height.saturating_sub(1);
            Some(Self {
                left,
                right,
                top,
                bottom,
                left_start_y: 0,
                left_end_y: max_y,
                right_start_y: 0,
                right_end_y: max_y,
                top_start_x: 0,
                top_end_x: max_x,
                bottom_start_x: 0,
                bottom_end_x: max_x,
            })
        }
    }
}

/// 将 X11 面板/任务栏 strut 占用从指定显示器工作区中安全扣除（不会导致空矩形）。
fn apply_x11_struts(
    work_area: Rect64,
    struts: &[X11StrutPartial],
    root_width: u32,
    root_height: u32,
) -> Rect64 {
    let root_w = i64::from(root_width);
    let root_h = i64::from(root_height);
    if root_w <= 0 || root_h <= 0 {
        return work_area;
    }

    let mut wa = work_area;
    for strut in struts {
        if strut.left > 0 && strut.left_start_y <= strut.left_end_y {
            let start_y = i64::from(strut.left_start_y);
            let end_y_excl = i64::from(strut.left_end_y) + 1;
            let strut_right = i64::from(strut.left);
            if wa.top < end_y_excl
                && start_y < wa.bottom
                && strut_right > wa.left
                && strut_right < wa.right
            {
                wa.left = strut_right;
            }
        }

        if strut.right > 0 && strut.right_start_y <= strut.right_end_y {
            let start_y = i64::from(strut.right_start_y);
            let end_y_excl = i64::from(strut.right_end_y) + 1;
            let strut_left = root_w - i64::from(strut.right);
            if wa.top < end_y_excl
                && start_y < wa.bottom
                && strut_left > wa.left
                && strut_left < wa.right
            {
                wa.right = strut_left;
            }
        }

        if strut.top > 0 && strut.top_start_x <= strut.top_end_x {
            let start_x = i64::from(strut.top_start_x);
            let end_x_excl = i64::from(strut.top_end_x) + 1;
            let strut_bottom = i64::from(strut.top);
            if wa.left < end_x_excl
                && start_x < wa.right
                && strut_bottom > wa.top
                && strut_bottom < wa.bottom
            {
                wa.top = strut_bottom;
            }
        }

        if strut.bottom > 0 && strut.bottom_start_x <= strut.bottom_end_x {
            let start_x = i64::from(strut.bottom_start_x);
            let end_x_excl = i64::from(strut.bottom_end_x) + 1;
            let strut_top = root_h - i64::from(strut.bottom);
            if wa.left < end_x_excl
                && start_x < wa.right
                && strut_top > wa.top
                && strut_top < wa.bottom
            {
                wa.bottom = strut_top;
            }
        }
    }

    if wa.right > wa.left && wa.bottom > wa.top {
        wa
    } else {
        work_area
    }
}

/// 计算 X11 单个显示器的真实可用工作区。
///
/// - **主显示器**：将全局 `_NET_WORKAREA` 与主屏 `bounds` 求交（避免多屏拼接时主屏工作区越界），
///   并叠加 `_NET_WM_STRUT_PARTIAL` / `_NET_WM_STRUT` 面板扣除；
/// - **非主显示器**：优先按各窗口 `_NET_WM_STRUT_PARTIAL` / `_NET_WM_STRUT` 精确扣除该屏上的
///   面板/Dock 区域；若窗口管理器未暴露 strut 列表但提供了全局 `_NET_WORKAREA`，则与 `bounds` 求交回退。
#[must_use]
pub fn compute_x11_monitor_work_area(
    bounds: ScreenRect,
    is_primary: bool,
    global_work_area: Option<ScreenRect>,
    struts: &[X11StrutPartial],
    root_width: u32,
    root_height: u32,
) -> ScreenRect {
    let Some(bounds64) = Rect64::from_screen_rect(bounds) else {
        return bounds;
    };

    let global_intersected = global_work_area
        .and_then(Rect64::from_screen_rect)
        .and_then(|gwa| bounds64.intersection(gwa));

    let base = if is_primary {
        global_intersected.unwrap_or(bounds64)
    } else if !struts.is_empty() {
        bounds64
    } else {
        global_intersected.unwrap_or(bounds64)
    };

    let final_wa = if struts.is_empty() {
        base
    } else {
        apply_x11_struts(base, struts, root_width, root_height)
    };

    final_wa.to_screen_rect()
}

/// 从 X11 根窗口 `RESOURCE_MANAGER` 属性文本中解析 `Xft.dpi` 数值。
#[must_use]
pub fn parse_xft_dpi_from_resource_manager(xresources: &str) -> Option<f64> {
    let mut parsed: Option<f64> = None;
    for raw_line in xresources.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('!') || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("Xft.dpi") {
            if let Ok(dpi) = value.trim().parse::<f64>() {
                if dpi.is_finite() && dpi > 0.0 {
                    // Xresources 后出现的同名键覆盖先前值。
                    parsed = Some(dpi);
                }
            }
        }
    }
    parsed
}

/// 综合 `Xft.dpi`、缩放环境变量与 XRandR 物理尺寸解析 X11 显示器 `scale_factor`。
///
/// 解析优先级：
/// 1. X11 `RESOURCE_MANAGER` 中的 `Xft.dpi`（`dpi / 96.0`）；
/// 2. 桌面缩放环境变量（如 `GDK_SCALE` / `QT_SCALE_FACTOR`）；
/// 3. XRandR 物理像素与毫米尺寸推导的 DPI（要求物理尺寸 `>= 50mm` 以过滤虚拟/异常 EDID）；
/// 4. 保底回退 `1.0`。
#[must_use]
pub fn resolve_x11_scale_factor(
    xresources: Option<&str>,
    env_scale: Option<&str>,
    width_px: u32,
    height_px: u32,
    width_mm: u32,
    height_mm: u32,
) -> f64 {
    const MIN_SCALE: f64 = 0.5;
    const MAX_SCALE: f64 = 8.0;
    const MIN_VALID_MM: u32 = 50;

    if let Some(dpi) = xresources.and_then(parse_xft_dpi_from_resource_manager) {
        let scale = dpi / 96.0;
        if scale.is_finite() && scale > 0.0 {
            return scale.clamp(MIN_SCALE, MAX_SCALE);
        }
    }

    if let Some(raw_env) = env_scale {
        if let Ok(scale) = raw_env.trim().parse::<f64>() {
            if scale.is_finite() && scale > 0.0 {
                return scale.clamp(MIN_SCALE, MAX_SCALE);
            }
        }
    }

    if width_px > 0 && height_px > 0 && width_mm >= MIN_VALID_MM && height_mm >= MIN_VALID_MM {
        let dpi_x = f64::from(width_px) * 25.4 / f64::from(width_mm);
        let dpi_y = f64::from(height_px) * 25.4 / f64::from(height_mm);
        let scale = ((dpi_x + dpi_y) * 0.5) / 96.0;
        if scale.is_finite() && scale > 0.0 {
            return scale.clamp(MIN_SCALE, MAX_SCALE);
        }
    }

    1.0
}

#[cfg(test)]
mod tests {
    use super::{
        TopologyAnchorKind, TopologySolveRequest, X11StrutPartial, compute_x11_monitor_work_area,
        is_rect_contained_in_work_areas, maximal_work_area_rects,
        parse_xft_dpi_from_resource_manager, rect_intersection, resolve_x11_scale_factor,
        solve_window_topology,
    };
    use crate::floating::MonitorBounds;
    use crate::window::ScreenRect;

    fn mon(
        monitor_rect: (i32, i32, u32, u32),
        work_area: (i32, i32, u32, u32),
        scale: f64,
        primary: bool,
    ) -> MonitorBounds {
        MonitorBounds {
            monitor_rect: ScreenRect::new(
                monitor_rect.0,
                monitor_rect.1,
                monitor_rect.2,
                monitor_rect.3,
            ),
            work_area: ScreenRect::new(work_area.0, work_area.1, work_area.2, work_area.3),
            scale_factor: scale,
            is_primary: primary,
        }
    }

    #[test]
    fn single_monitor_fits_desired_and_clamps_to_work_area() {
        let monitors = [mon((0, 0, 1920, 1080), (0, 0, 1920, 1040), 1.25, true)];
        let req = TopologySolveRequest::centered(1200, 800, 1800, 900);
        let res = solve_window_topology(&monitors, req).expect("should solve on single monitor");

        assert_eq!(res.outer_rect, ScreenRect::new(720, 240, 1200, 800));
        assert!((res.scale_factor - 1.25).abs() < 1e-6);
        assert_eq!(res.monitor_index, 0);
        assert!(!res.spans_multiple_monitors);
        assert!(!res.size_clamped);
        assert!(is_rect_contained_in_work_areas(res.outer_rect, &monitors));
    }

    #[test]
    fn horizontal_dual_monitors_single_preferred_then_spans_when_needed() {
        let monitors = [
            mon((0, 0, 1920, 1080), (0, 0, 1920, 1040), 1.0, true),
            mon((1920, 0, 1920, 1080), (1920, 0, 1920, 1040), 1.0, false),
        ];

        // 单屏可容纳时优先留在当前归属屏内，不跨屏。
        let single_req = TopologySolveRequest::centered(1000, 700, 1850, 520);
        let single_res = solve_window_topology(&monitors, single_req).expect("single solve");
        assert!(!single_res.spans_multiple_monitors);
        assert_eq!(single_res.monitor_index, 0);
        assert_eq!(single_res.outer_rect, ScreenRect::new(920, 170, 1000, 700));
        assert!(is_rect_contained_in_work_areas(
            single_res.outer_rect,
            &monitors
        ));

        // 超过单屏宽度但在双屏并集内可容纳时，跨屏落位并贴近锚点。
        let span_req = TopologySolveRequest::centered(2800, 900, 1900, 520);
        let span_res = solve_window_topology(&monitors, span_req).expect("span solve");
        assert!(span_res.spans_multiple_monitors);
        assert!(!span_res.size_clamped);
        assert_eq!(span_res.outer_rect, ScreenRect::new(500, 70, 2800, 900));
        assert!(is_rect_contained_in_work_areas(
            span_res.outer_rect,
            &monitors
        ));
    }

    #[test]
    fn vertical_stacked_monitors_span_safely() {
        let monitors = [
            mon((0, 0, 1920, 1080), (0, 40, 1920, 1040), 1.0, true),
            mon((0, 1080, 1920, 1080), (0, 1080, 1920, 1040), 1.5, false),
        ];
        // 上屏 [0, 1920) x [40, 1080)，下屏 [0, 1920) x [1080, 2120) 无缝衔接，总高 2080。
        let req = TopologySolveRequest::centered(1600, 1800, 960, 1100);
        let res = solve_window_topology(&monitors, req).expect("vertical solve");

        assert!(res.spans_multiple_monitors);
        assert!(!res.size_clamped);
        assert_eq!(res.outer_rect, ScreenRect::new(160, 200, 1600, 1800));
        assert!(is_rect_contained_in_work_areas(res.outer_rect, &monitors));
        // 交集面积：上屏 1080-200=880 行，下屏 2000-1080=920 行 → 归属下屏（1.5x）。
        assert_eq!(res.monitor_index, 1);
        assert!((res.scale_factor - 1.5).abs() < 1e-6);
    }

    #[test]
    fn l_shaped_layout_avoids_dead_zone_strictly() {
        // 左屏：1920x1040，右屏：1920x2120；左下 [0, 1920) x [1040, 2120) 为 L 型死区。
        let monitors = [
            mon((0, 0, 1920, 1080), (0, 0, 1920, 1040), 1.0, true),
            mon((1920, 0, 1920, 2160), (1920, 0, 1920, 2120), 1.5, false),
        ];

        let maximal = maximal_work_area_rects(&monitors);
        assert_eq!(maximal.len(), 2);
        assert!(maximal.contains(&ScreenRect::new(0, 0, 3840, 1040)));
        assert!(maximal.contains(&ScreenRect::new(1920, 0, 1920, 2120)));

        // 1) 需要高 1800 的窗口，锚点在左屏：左屏放不下，必须迁移至右屏而非跨入死区。
        let tall_req = TopologySolveRequest::centered(1600, 1800, 960, 520);
        let tall_res = solve_window_topology(&monitors, tall_req).expect("tall solve");
        assert_eq!(tall_res.monitor_index, 1);
        assert!((tall_res.scale_factor - 1.5).abs() < 1e-6);
        assert!(!tall_res.spans_multiple_monitors);
        assert_eq!(tall_res.outer_rect.x, 1920);
        assert_eq!(tall_res.outer_rect.width, 1600);
        assert_eq!(tall_res.outer_rect.height, 1800);
        assert!(is_rect_contained_in_work_areas(
            tall_res.outer_rect,
            &monitors
        ));

        // 2) 需要宽 3000 高 900 的窗口：应选上方通廊 [0, 3840) x [0, 1040)，零死区。
        let wide_req = TopologySolveRequest::centered(3000, 900, 1800, 500);
        let wide_res = solve_window_topology(&monitors, wide_req).expect("wide solve");
        assert!(wide_res.spans_multiple_monitors);
        assert!(!wide_res.size_clamped);
        assert_eq!(wide_res.outer_rect.width, 3000);
        assert_eq!(wide_res.outer_rect.height, 900);
        assert!(wide_res.outer_rect.y + wide_res.outer_rect.height as i32 <= 1040);
        assert!(is_rect_contained_in_work_areas(
            wide_res.outer_rect,
            &monitors
        ));

        // 3) 超大 3000x1800 窗口：任何合法矩形均无法完整容纳，按最大可用面积选右屏 1920x1800。
        let huge_req = TopologySolveRequest::centered(3000, 1800, 1800, 900);
        let huge_res = solve_window_topology(&monitors, huge_req).expect("huge solve");
        assert!(huge_res.size_clamped);
        assert_eq!(huge_res.outer_rect.width, 1920);
        assert_eq!(huge_res.outer_rect.height, 1800);
        assert!(is_rect_contained_in_work_areas(
            huge_res.outer_rect,
            &monitors
        ));
    }

    #[test]
    fn negative_coordinate_secondary_monitor_and_mixed_dpi_physical_continuity() {
        // 左侧负坐标 4K 150% 副屏 [-3840, 0) x [0, 2120) 与右侧主屏 [0, 1920) x [0, 1040) @ 100%。
        let monitors = [
            mon((0, 0, 1920, 1080), (0, 0, 1920, 1040), 1.0, true),
            mon((-3840, 0, 3840, 2160), (-3840, 0, 3840, 2120), 1.5, false),
        ];

        // 锚点落在负坐标副屏内，物理像素无缝落位并正确返回 1.5x。
        let neg_req = TopologySolveRequest::centered(2400, 1600, -1920, 1060);
        let neg_res = solve_window_topology(&monitors, neg_req).expect("neg solve");
        assert_eq!(neg_res.monitor_index, 1);
        assert!((neg_res.scale_factor - 1.5).abs() < 1e-6);
        assert_eq!(neg_res.outer_rect, ScreenRect::new(-3120, 260, 2400, 1600));
        assert!(is_rect_contained_in_work_areas(
            neg_res.outer_rect,
            &monitors
        ));

        // 跨越 x=0 混合 DPI 物理接缝的宽窗口（宽 4500 高 900）：全程物理像素无缝覆盖。
        let cross_req = TopologySolveRequest::centered(4500, 900, -200, 500);
        let cross_res = solve_window_topology(&monitors, cross_req).expect("cross dpi solve");
        assert!(cross_res.spans_multiple_monitors);
        assert!(!cross_res.size_clamped);
        assert_eq!(cross_res.outer_rect.width, 4500);
        assert_eq!(cross_res.outer_rect.height, 900);
        assert!(cross_res.outer_rect.x < 0);
        assert!(cross_res.outer_rect.x + cross_res.outer_rect.width as i32 > 0);
        assert!(is_rect_contained_in_work_areas(
            cross_res.outer_rect,
            &monitors
        ));
    }

    #[test]
    fn min_max_clamping_and_zero_dimension_safety() {
        let monitors = [mon((0, 0, 1920, 1080), (0, 0, 1920, 1040), 1.0, true)];

        // 期望尺寸为 0 时应用 min_size 下限且不退化为空矩形。
        let min_req = TopologySolveRequest::top_left(0, 0, 100, 100).with_min_size(640, 400);
        let min_res = solve_window_topology(&monitors, min_req).expect("min clamp");
        assert_eq!(min_res.outer_rect, ScreenRect::new(100, 100, 640, 400));
        assert!(min_res.size_clamped);

        // 超过 max_size 时钳制到 max_size。
        let max_req = TopologySolveRequest::centered(1800, 1000, 960, 520)
            .with_min_size(640, 400)
            .with_max_size(1200, 800);
        let max_res = solve_window_topology(&monitors, max_req).expect("max clamp");
        assert_eq!(max_res.outer_rect.width, 1200);
        assert_eq!(max_res.outer_rect.height, 800);
        assert!(max_res.size_clamped);

        // max_size 小于 min_size 时优先保证约束区间非空（min 生效），不崩溃也不越界。
        let inverted_req = TopologySolveRequest {
            desired_width: 700,
            desired_height: 500,
            anchor_x: 200,
            anchor_y: 200,
            anchor_kind: TopologyAnchorKind::TopLeft,
            min_width: Some(800),
            min_height: Some(600),
            max_width: Some(400),
            max_height: Some(300),
        };
        let inv_res = solve_window_topology(&monitors, inverted_req).expect("inverted clamp");
        assert_eq!(inv_res.outer_rect.width, 800);
        assert_eq!(inv_res.outer_rect.height, 600);
        assert!(is_rect_contained_in_work_areas(
            inv_res.outer_rect,
            &monitors
        ));

        // 当工作区本身小于 min_size 时，严格钳制至工作区边界，绝不越界或产生 0 尺寸。
        let tiny_monitors = [mon((0, 0, 400, 300), (0, 0, 400, 300), 1.0, true)];
        let tiny_req = TopologySolveRequest::centered(800, 600, 200, 150).with_min_size(640, 400);
        let tiny_res = solve_window_topology(&tiny_monitors, tiny_req).expect("tiny clamp");
        assert_eq!(tiny_res.outer_rect, ScreenRect::new(0, 0, 400, 300));
        assert!(is_rect_contained_in_work_areas(
            tiny_res.outer_rect,
            &tiny_monitors
        ));
    }

    #[test]
    fn anchor_proximity_selects_closer_candidate_on_equal_fit() {
        // 左右两块独立大屏中间有 100px 物理间隙（非连通），均能容纳 1200x800。
        let monitors = [
            mon((0, 0, 1600, 1000), (0, 0, 1600, 1000), 1.0, true),
            mon((1700, 0, 1600, 1000), (1700, 0, 1600, 1000), 2.0, false),
        ];
        // 锚点落在间隙内偏向右侧副屏（x=1680，距左屏 80px，距右屏 20px）。
        let req = TopologySolveRequest::centered(1200, 800, 1680, 500);
        let res = solve_window_topology(&monitors, req).expect("gap proximity solve");
        assert_eq!(res.monitor_index, 1);
        assert!((res.scale_factor - 2.0).abs() < 1e-6);
        assert_eq!(res.outer_rect.x, 1700);
        assert!(is_rect_contained_in_work_areas(res.outer_rect, &monitors));
    }

    #[test]
    fn empty_monitors_returns_none() {
        let req = TopologySolveRequest::centered(800, 600, 0, 0);
        assert!(solve_window_topology(&[], req).is_none());
        let empty_mon = [mon((0, 0, 1920, 1080), (0, 0, 0, 0), 1.0, true)];
        assert!(solve_window_topology(&empty_mon, req).is_none());
    }

    #[test]
    fn x11_primary_work_area_intersects_global_and_secondary_deducts_struts() {
        let root_w = 3840;
        let root_h = 1080;
        let primary_bounds = ScreenRect::new(0, 0, 1920, 1080);
        let secondary_bounds = ScreenRect::new(1920, 0, 1920, 1080);
        // 全局 _NET_WORKAREA 覆盖整张 3840 宽桌面且扣除顶部 32px 面板。
        let global_wa = Some(ScreenRect::new(0, 32, 3840, 1048));

        // 仅主屏顶部有 32px 面板，仅副屏底部有 48px Dock。
        let primary_top_strut = X11StrutPartial::from_cardinals(
            &[0, 0, 32, 0, 0, 0, 0, 0, 0, 1919, 0, 0],
            root_w,
            root_h,
        )
        .expect("primary strut");
        let secondary_bottom_strut = X11StrutPartial::from_cardinals(
            &[0, 0, 0, 48, 0, 0, 0, 0, 0, 0, 1920, 3839],
            root_w,
            root_h,
        )
        .expect("secondary strut");
        let struts = [primary_top_strut, secondary_bottom_strut];

        // 主屏工作区必须与主屏 bounds 求交（宽度为 1920 而非 3840），顶部扣 32px。
        let primary_wa =
            compute_x11_monitor_work_area(primary_bounds, true, global_wa, &struts, root_w, root_h);
        assert_eq!(primary_wa, ScreenRect::new(0, 32, 1920, 1048));

        // 副屏工作区精确扣除自身底部 48px Dock，且不被主屏顶部面板误伤。
        let secondary_wa = compute_x11_monitor_work_area(
            secondary_bounds,
            false,
            global_wa,
            &struts,
            root_w,
            root_h,
        );
        assert_eq!(secondary_wa, ScreenRect::new(1920, 0, 1920, 1032));

        // 当 WM 未暴露 strut 列表时，非主屏回退至与全局 _NET_WORKAREA 求交。
        let secondary_fallback =
            compute_x11_monitor_work_area(secondary_bounds, false, global_wa, &[], root_w, root_h);
        assert_eq!(secondary_fallback, ScreenRect::new(1920, 32, 1920, 1048));
    }

    #[test]
    fn x11_dpi_and_scale_factor_parsing() {
        let xres = "! comment\nXft.antialias: 1\nXft.dpi:\t144\n";
        assert_eq!(parse_xft_dpi_from_resource_manager(xres), Some(144.0));
        assert!(
            (resolve_x11_scale_factor(Some(xres), Some("2.0"), 1920, 1080, 508, 286) - 1.5).abs()
                < 1e-6
        );

        // Xft.dpi 缺失时回退环境变量。
        assert!(
            (resolve_x11_scale_factor(None, Some("1.75"), 1920, 1080, 508, 286) - 1.75).abs()
                < 1e-6
        );

        // Xft.dpi 与环境变量均缺失时使用 XRandR 物理尺寸推导（3840x2160 @ 508x286mm ≈ 192 DPI = 2.0x）。
        let randr_scale = resolve_x11_scale_factor(None, None, 3840, 2160, 508, 286);
        assert!((randr_scale - 2.0).abs() < 0.02);

        // 无效毫米尺寸（0mm）安全回退 1.0。
        assert!((resolve_x11_scale_factor(None, None, 1920, 1080, 0, 0) - 1.0).abs() < 1e-6);

        // rect_intersection 基础校验。
        assert_eq!(
            rect_intersection(
                ScreenRect::new(0, 0, 1920, 1080),
                ScreenRect::new(0, 32, 3840, 1048)
            ),
            Some(ScreenRect::new(0, 32, 1920, 1048))
        );
    }
}
