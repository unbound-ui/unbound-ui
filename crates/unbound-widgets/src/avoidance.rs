//! 分层 UI 自动避让系统（ADR-0063）。
//!
//! 职责边界：
//! - 以正交于 [`unbound_abi::ZBand`] 的 [`AvoidanceLayerId`] 划分独立避让域：
//!   同一避让层内的浮动元素互不重叠并按优先级与最近活跃序号（LRU）自动让位，
//!   不同避让层之间完全互不干扰；
//! - 支持单向跨层排除区 [`ExclusionZone`]：可将底栏、播控条等区域单向注入目标避让层，
//!   被注入层内节点自动避开排除区，而排除区本身不受反向推挤；
//! - 实现四级渐进退让阶梯：
//!   1. 位姿滑移与镜像换边（[`AvoidancePlacementState::Full`]）；
//!   2. 按 [`AvoidanceShrinkAxes`] 弹性压缩至 `min_size`（[`AvoidancePlacementState::Shrunk`]）；
//!   3. 按序尝试 `degraded_variants` 降级形态（[`AvoidancePlacementState::Degraded`]）；
//!   4. 按 [`OverflowPolicy`] 回退至安全区内最小重叠落位（[`AvoidancePlacementState::Overlapped`]）
//!      或自动挂起并释放占位（[`AvoidancePlacementState::AutoSuspended`]）；
//! - 求解结果仅输出临时渲染矩形 [`AvoidanceSolvedItem::resolved_rect`] 与偏移
//!   [`AvoidanceSolvedItem::offset`]，绝不覆写调用方持久化坐标；
//! - 支持 [`AvoidanceItem::keeps_footprint_when_hidden`]：处于自动隐藏态的浮动控件默认保留占位，
//!   防止淡出/淡入引发同层可见兄弟控件位移跳动。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use unbound_math::{Rect, RectAnchor, Vec2};

/// 默认避让间距（逻辑像素）。
pub const DEFAULT_AVOIDANCE_GAP: f32 = 8.0;

/// 默认避让平滑归位阻尼速率（每秒指数衰减率）。
pub const DEFAULT_AVOIDANCE_ANIMATION_SPEED: f32 = 16.0;

/// 单个节点允许声明的降级形态最大档数。
pub const MAX_DEGRADED_VARIANTS: usize = 3;

/// 正交于 `ZBand` 的语义避让层标识。
///
/// 同一 [`AvoidanceLayerId`] 内的浮动元素互相避让、避免重叠；不同层之间完全互不干扰
/// （例如右键菜单、弹窗、Toast 属于另一层，不会推跑底层浮动 Chrome）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AvoidanceLayerId(pub u32);

impl AvoidanceLayerId {
    /// 常规浮动 Chrome / HUD 避让层。
    pub const CHROME: Self = Self(0);
    /// 独立弹层 / 辅助工具条避让层。
    pub const POPUP: Self = Self(1);
    /// 全局提示 / 状态浮岛避让层。
    pub const OVERLAY: Self = Self(2);

    /// 构造自定义避让层标识。
    #[must_use]
    pub const fn custom(id: u32) -> Self {
        Self(id)
    }
}

/// 节点在同层避让中的移动角色。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AvoidanceRole {
    /// 固定障碍物：不被低优先级节点推走，仅钳制在安全区内。
    Fixed,
    /// 可移动节点：遇到更高优先级已落位节点时按四级退让阶梯自动避让。
    #[default]
    Movable,
}

/// 避让首选位移方向。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AvoidanceDirection {
    /// 向上滑移。
    Up,
    /// 向下滑移。
    Down,
    /// 向左滑移。
    Left,
    /// 向右滑移。
    Right,
}

/// 默认避让方向偏好顺序：优先向上，其次左右，最后向下。
pub const DEFAULT_AVOIDANCE_DIRECTIONS: [AvoidanceDirection; 4] = [
    AvoidanceDirection::Up,
    AvoidanceDirection::Left,
    AvoidanceDirection::Right,
    AvoidanceDirection::Down,
];

/// 第 2 级弹性压缩允许收缩的坐标轴。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AvoidanceShrinkAxes {
    /// 不允许尺寸压缩（保持刚性尺寸）。
    #[default]
    None,
    /// 仅允许水平方向压缩宽度。
    Horizontal,
    /// 仅允许垂直方向压缩高度。
    Vertical,
    /// 允许水平与垂直双向压缩。
    Both,
}

impl AvoidanceShrinkAxes {
    /// 是否允许水平方向压缩宽度。
    #[must_use]
    pub const fn allows_horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    /// 是否允许垂直方向压缩高度。
    #[must_use]
    pub const fn allows_vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }
}

/// 第 4 级溢出回退策略（当滑移、压缩与全部降级形态均无无冲突解时生效）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverflowPolicy {
    /// 回退至安全区内总重叠面积最小的落位，绝不隐藏界面（保持 ADR-0063 默认契约）。
    #[default]
    OverlapFallback,
    /// 标记节点为 [`AvoidancePlacementState::AutoSuspended`]，不占用同层 `placed` 空间。
    Suspend,
}

/// 单个节点经四级渐进退让求解后的最终落位状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AvoidancePlacementState {
    /// 第 1 级：保持完整期望尺寸，通过首选位、滑移或镜像换边实现无冲突落位。
    #[default]
    Full,
    /// 第 2 级：在 `shrink_axes` 与 `min_size` 约束内弹性压缩后实现无冲突落位。
    Shrunk,
    /// 第 3 级：切换至第 `usize` 档降级形态（对应 `degraded_variants` 索引）后无冲突落位。
    Degraded(usize),
    /// 第 4 级（`OverlapFallback`）：所有无冲突方案均容纳不下，回退至最小重叠落位。
    Overlapped,
    /// 第 4 级（`Suspend`）：所有无冲突方案均容纳不下，自动挂起并释放同层占位。
    AutoSuspended,
}

/// 单向跨层排除区。
///
/// 将某一层（例如底部播控条、导航浮岛或顶部标题栏）占用的区域单向注入另一避让层：
/// 被注入层内的可移动节点会自动避开该排除区，而排除区自身不反向受被注入层推挤。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExclusionZone {
    /// 排除区逻辑像素矩形。
    pub rect: Rect,
    /// 相对该排除区的最小安全间距（`None` 时采用 [`AvoidanceLayoutConfig::default_gap`]）。
    pub gap: Option<f32>,
}

impl ExclusionZone {
    /// 使用配置默认间距构造排除区。
    #[must_use]
    pub const fn new(rect: Rect) -> Self {
        Self { rect, gap: None }
    }

    /// 为排除区指定专属最小安全间距。
    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = Some(gap);
        self
    }
}

impl From<Rect> for ExclusionZone {
    fn from(rect: Rect) -> Self {
        Self::new(rect)
    }
}

/// 参与分层自动避让求解的单个节点描述。
#[derive(Clone, Debug, PartialEq)]
pub struct AvoidanceItem {
    /// 稳定节点标识（用于结果查询与平滑矩形追踪）。
    pub id: u64,
    /// 所属避让层；仅同层节点之间互相避让。
    pub layer: AvoidanceLayerId,
    /// 优先级（数值越大越先落位；高优先级不动，低优先级让位）。
    pub priority: i32,
    /// 固定障碍或可移动避让角色。
    pub role: AvoidanceRole,
    /// 节点未经避让的期望矩形（逻辑像素）。
    pub desired_rect: Rect,
    /// 避让方向偏好顺序。
    pub preferred_directions: [AvoidanceDirection; 4],
    /// 与同层其他节点之间的最小间距（逻辑像素；`None` 时采用配置默认值）。
    pub min_gap: Option<f32>,
    /// 第 2 级弹性压缩允许收缩到的最小尺寸（`None` 表示刚性不压缩）。
    pub min_size: Option<Vec2>,
    /// 第 2 级弹性压缩允许收缩的坐标轴。
    pub shrink_axes: AvoidanceShrinkAxes,
    /// 第 3 级按序尝试的降级形态尺寸表（上限 [`MAX_DEGRADED_VARIANTS`] = 3 档）。
    pub degraded_variants: SmallVec<[Vec2; MAX_DEGRADED_VARIANTS]>,
    /// 最近交互活跃序号（同优先级同角色时数值更大者优先保留，最久未交互 LRU 节点优先退让/淘汰）。
    pub last_active_seq: u64,
    /// 第 4 级溢出回退策略（默认 [`OverflowPolicy::OverlapFallback`]）。
    pub overflow_policy: OverflowPolicy,
    /// 当前是否处于视觉隐藏态（如空闲自动隐藏淡出）。
    pub hidden: bool,
    /// 处于 `hidden == true` 时是否仍保留避让占位（默认 `true`，避免隐藏/显露导致兄弟控件跳动）。
    pub keeps_footprint_when_hidden: bool,
}

impl AvoidanceItem {
    /// 创建默认可移动避让节点。
    #[must_use]
    pub const fn movable(
        id: u64,
        layer: AvoidanceLayerId,
        priority: i32,
        desired_rect: Rect,
    ) -> Self {
        Self {
            id,
            layer,
            priority,
            role: AvoidanceRole::Movable,
            desired_rect,
            preferred_directions: DEFAULT_AVOIDANCE_DIRECTIONS,
            min_gap: None,
            min_size: None,
            shrink_axes: AvoidanceShrinkAxes::None,
            degraded_variants: SmallVec::new_const(),
            last_active_seq: 0,
            overflow_policy: OverflowPolicy::OverlapFallback,
            hidden: false,
            keeps_footprint_when_hidden: true,
        }
    }

    /// 创建固定障碍节点（不被同层低优先级节点推走）。
    #[must_use]
    pub const fn fixed(
        id: u64,
        layer: AvoidanceLayerId,
        priority: i32,
        desired_rect: Rect,
    ) -> Self {
        Self {
            id,
            layer,
            priority,
            role: AvoidanceRole::Fixed,
            desired_rect,
            preferred_directions: DEFAULT_AVOIDANCE_DIRECTIONS,
            min_gap: None,
            min_size: None,
            shrink_axes: AvoidanceShrinkAxes::None,
            degraded_variants: SmallVec::new_const(),
            last_active_seq: 0,
            overflow_policy: OverflowPolicy::OverlapFallback,
            hidden: false,
            keeps_footprint_when_hidden: true,
        }
    }

    /// 设置避让方向偏好顺序。
    #[must_use]
    pub const fn with_preferred_directions(
        mut self,
        preferred_directions: [AvoidanceDirection; 4],
    ) -> Self {
        self.preferred_directions = preferred_directions;
        self
    }

    /// 设置节点专属最小避让间距。
    #[must_use]
    pub const fn with_min_gap(mut self, gap: f32) -> Self {
        self.min_gap = Some(gap);
        self
    }

    /// 设置第 2 级弹性压缩最小尺寸；若当前 `shrink_axes` 为 `None`，自动启用 [`AvoidanceShrinkAxes::Both`]。
    #[must_use]
    pub const fn with_min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = Some(min_size);
        if matches!(self.shrink_axes, AvoidanceShrinkAxes::None) {
            self.shrink_axes = AvoidanceShrinkAxes::Both;
        }
        self
    }

    /// 配置第 2 级弹性压缩允许收缩的坐标轴。
    #[must_use]
    pub const fn with_shrink_axes(mut self, shrink_axes: AvoidanceShrinkAxes) -> Self {
        self.shrink_axes = shrink_axes;
        self
    }

    /// 设置第 3 级降级形态尺寸列表（最多保留前 [`MAX_DEGRADED_VARIANTS`] 档）。
    #[must_use]
    pub fn with_degraded_variants(mut self, variants: impl IntoIterator<Item = Vec2>) -> Self {
        self.degraded_variants = variants.into_iter().take(MAX_DEGRADED_VARIANTS).collect();
        self
    }

    /// 设置最近交互活跃序号（用于同优先级下的 LRU 淘汰排序）。
    #[must_use]
    pub const fn with_last_active_seq(mut self, seq: u64) -> Self {
        self.last_active_seq = seq;
        self
    }

    /// 配置第 4 级溢出回退策略。
    #[must_use]
    pub const fn with_overflow_policy(mut self, policy: OverflowPolicy) -> Self {
        self.overflow_policy = policy;
        self
    }

    /// 标记节点当前是否处于视觉隐藏态。
    #[must_use]
    pub const fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// 配置节点处于隐藏态时是否保留避让占位。
    #[must_use]
    pub const fn with_keeps_footprint_when_hidden(mut self, keeps: bool) -> Self {
        self.keeps_footprint_when_hidden = keeps;
        self
    }

    /// 判断本节点是否应参与本次避让求解。
    #[must_use]
    pub fn participates(&self) -> bool {
        if self.desired_rect.is_empty() || !self.desired_rect.is_finite() {
            return false;
        }
        !self.hidden || self.keeps_footprint_when_hidden
    }
}

/// 分层自动避让全局布局配置。
#[derive(Clone, Debug, PartialEq)]
pub struct AvoidanceLayoutConfig {
    /// 视口内允许浮动 UI 落位的安全区矩形（已扣除安全边距与顶部标题栏安全区）。
    pub safe_area: Rect,
    /// 同层节点间默认最小间距（逻辑像素）。
    pub default_gap: f32,
    /// 单向跨层排除区列表（所有避让层内的可移动节点均会自动避开这些区域）。
    pub exclusion_zones: Vec<ExclusionZone>,
}

impl AvoidanceLayoutConfig {
    /// 基于安全区矩形构造配置，使用默认间距且不含额外排除区。
    #[must_use]
    pub const fn new(safe_area: Rect) -> Self {
        Self {
            safe_area,
            default_gap: DEFAULT_AVOIDANCE_GAP,
            exclusion_zones: Vec::new(),
        }
    }

    /// 基于视口尺寸、四周安全边距与额外顶部安全区构造配置。
    #[must_use]
    pub fn from_viewport(
        viewport_width: f32,
        viewport_height: f32,
        safe_margin: f32,
        top_safe_inset: f32,
        default_gap: f32,
    ) -> Self {
        let vw = sanitize_non_negative(viewport_width);
        let vh = sanitize_non_negative(viewport_height);
        let margin = sanitize_non_negative(safe_margin);
        let top = margin.max(sanitize_non_negative(top_safe_inset));
        let width = (vw - margin * 2.0).max(0.0);
        let height = (vh - top - margin).max(0.0);
        Self {
            safe_area: Rect::new(margin, top, width, height),
            default_gap: sanitize_non_negative(default_gap),
            exclusion_zones: Vec::new(),
        }
    }

    /// 注入单向跨层排除区列表（替换既有列表）。
    #[must_use]
    pub fn with_exclusion_zones(mut self, zones: impl IntoIterator<Item = ExclusionZone>) -> Self {
        self.exclusion_zones = zones.into_iter().collect();
        self
    }

    /// 便捷注入矩形形式的单向跨层排除区（统一采用默认间距）。
    #[must_use]
    pub fn with_exclusion_rects(mut self, rects: impl IntoIterator<Item = Rect>) -> Self {
        self.exclusion_zones = rects.into_iter().map(ExclusionZone::new).collect();
        self
    }

    /// 按上、右、下、左四边安全内缩量扣减当前 `safe_area`（用于跨层安全区扣减）。
    #[must_use]
    pub fn with_safe_insets(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        let safe = sanitize_safe_area(self.safe_area);
        let t = sanitize_non_negative(top);
        let r = sanitize_non_negative(right);
        let b = sanitize_non_negative(bottom);
        let l = sanitize_non_negative(left);
        let new_w = (safe.width() - l - r).max(0.0);
        let new_h = (safe.height() - t - b).max(0.0);
        let new_x = (safe.origin.x + l).min(safe.max().x);
        let new_y = (safe.origin.y + t).min(safe.max().y);
        self.safe_area = Rect::new(new_x, new_y, new_w, new_h);
        self
    }
}

/// 单个节点的避让求解结果。
#[derive(Clone, Debug, PartialEq)]
pub struct AvoidanceSolvedItem {
    /// 节点标识。
    pub id: u64,
    /// 所属避让层。
    pub layer: AvoidanceLayerId,
    /// 原始期望矩形（永不被求解器修改）。
    pub desired_rect: Rect,
    /// 避让求解后的最终安全区内矩形（`AutoSuspended` 态宽高为 `0`）。
    pub resolved_rect: Rect,
    /// 相对期望矩形的临时渲染偏移量（`resolved_rect.origin - desired_rect.origin`）。
    pub offset: Vec2,
    /// 本节点是否发生了位移（钳制或避让滑移）。
    pub displaced: bool,
    /// 仅当安全区内无任何无重叠候选位、回退至最小重叠方案时为 `true`。
    pub overlapped: bool,
    /// 与同层已落位节点及排除区的总重叠面积（无重叠或挂起态为 `0.0`）。
    pub overlap_area: f32,
    /// 四级渐进退让最终命中的落位状态。
    pub placement_state: AvoidancePlacementState,
}

impl AvoidanceSolvedItem {
    /// 当前节点是否在本次求解中进入自动挂起态。
    #[must_use]
    pub const fn is_suspended(&self) -> bool {
        matches!(self.placement_state, AvoidancePlacementState::AutoSuspended)
    }
}

/// 一次分层避让求解的完整输出。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AvoidanceSolution {
    /// 求解结果列表（按输入节点顺序保序返回）。
    pub items: Vec<AvoidanceSolvedItem>,
}

impl AvoidanceSolution {
    /// 按节点标识查找求解结果。
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&AvoidanceSolvedItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// 查询指定节点求解后的矩形。
    #[must_use]
    pub fn rect_of(&self, id: u64) -> Option<Rect> {
        self.get(id).map(|item| item.resolved_rect)
    }

    /// 查询指定节点的临时渲染偏移量（未命中时返回零向量）。
    #[must_use]
    pub fn offset_of(&self, id: u64) -> Vec2 {
        self.get(id).map_or(Vec2::ZERO, |item| item.offset)
    }

    /// 是否存在任一因空间不足回退到重叠的节点。
    #[must_use]
    pub fn any_overlapped(&self) -> bool {
        self.items.iter().any(|item| item.overlapped)
    }

    /// 是否存在任一进入自动挂起态的节点。
    #[must_use]
    pub fn any_suspended(&self) -> bool {
        self.items.iter().any(AvoidanceSolvedItem::is_suspended)
    }

    /// 检查结果中同一避让层内活跃节点是否存在实际几何重叠（忽略自动挂起节点）。
    #[must_use]
    pub fn has_same_layer_overlap(&self) -> bool {
        for (idx, a) in self.items.iter().enumerate() {
            if a.is_suspended() {
                continue;
            }
            for b in self.items.iter().skip(idx + 1) {
                if b.is_suspended() {
                    continue;
                }
                if a.layer == b.layer && overlap_area(a.resolved_rect, b.resolved_rect) > 0.01 {
                    return true;
                }
            }
        }
        false
    }
}

/// 分层 UI 自动避让纯几何求解器（无状态纯函数内核）。
pub struct LayeredAvoidanceSolver;

impl LayeredAvoidanceSolver {
    /// 对给定节点集合按 [`AvoidanceLayerId`] 独立求解四级渐进退让布局。
    #[must_use]
    pub fn solve(config: &AvoidanceLayoutConfig, items: &[AvoidanceItem]) -> AvoidanceSolution {
        let safe_area = sanitize_safe_area(config.safe_area);
        let default_gap = sanitize_non_negative(config.default_gap);

        let base_exclusions: Vec<(Rect, f32)> = config
            .exclusion_zones
            .iter()
            .filter(|zone| zone.rect.is_finite() && !zone.rect.is_empty())
            .map(|zone| {
                (
                    zone.rect,
                    sanitize_non_negative(zone.gap.unwrap_or(default_gap)),
                )
            })
            .collect();

        let mut layer_buckets: HashMap<AvoidanceLayerId, Vec<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            if item.participates() {
                layer_buckets.entry(item.layer).or_default().push(index);
            }
        }

        let mut solved_by_index: Vec<Option<AvoidanceSolvedItem>> = vec![None; items.len()];

        for mut indices in layer_buckets.into_values() {
            // 同层内按优先级降序、Fixed 优先于 Movable、最近活跃序号（LRU）降序、输入顺序保序稳定排序。
            indices.sort_by(|&a, &b| {
                let ia = &items[a];
                let ib = &items[b];
                ib.priority
                    .cmp(&ia.priority)
                    .then_with(|| role_rank(ib.role).cmp(&role_rank(ia.role)))
                    .then_with(|| ib.last_active_seq.cmp(&ia.last_active_seq))
                    .then_with(|| a.cmp(&b))
            });

            let mut placed: Vec<(Rect, f32)> =
                Vec::with_capacity(base_exclusions.len() + indices.len());
            placed.extend_from_slice(&base_exclusions);

            for idx in indices {
                let item = &items[idx];
                let gap = sanitize_non_negative(item.min_gap.unwrap_or(default_gap));
                let clamped = clamp_rect_to_safe_area(item.desired_rect, safe_area);

                let (resolved_rect, placement_state, overlapped, overlap) = match item.role {
                    AvoidanceRole::Fixed => {
                        let fixed_rect = clamp_fixed_item_to_safe_area(item, safe_area);
                        let ov = total_overlap_area(fixed_rect, &placed);
                        let shrunk = (fixed_rect.width() - item.desired_rect.width()).abs() > 0.01
                            || (fixed_rect.height() - item.desired_rect.height()).abs() > 0.01;
                        let state = if ov > 0.01 {
                            AvoidancePlacementState::Overlapped
                        } else if shrunk {
                            AvoidancePlacementState::Shrunk
                        } else {
                            AvoidancePlacementState::Full
                        };
                        (fixed_rect, state, ov > 0.01, ov)
                    }
                    AvoidanceRole::Movable => {
                        solve_movable_item(item, clamped, safe_area, gap, &placed)
                    }
                };

                if !matches!(placement_state, AvoidancePlacementState::AutoSuspended) {
                    placed.push((resolved_rect, gap));
                }

                let offset = resolved_rect.origin - item.desired_rect.origin;
                let displaced = offset.x.abs() > 0.01 || offset.y.abs() > 0.01;

                solved_by_index[idx] = Some(AvoidanceSolvedItem {
                    id: item.id,
                    layer: item.layer,
                    desired_rect: item.desired_rect,
                    resolved_rect,
                    offset,
                    displaced,
                    overlapped,
                    overlap_area: overlap,
                    placement_state,
                });
            }
        }

        let solved = solved_by_index.into_iter().flatten().collect();
        AvoidanceSolution { items: solved }
    }
}

/// 避让渲染矩形平滑过渡控制器。
///
/// 将 [`AvoidanceSolution`] 中各活跃节点的目标矩形（同时包含 `origin` 与 `size`）
/// 随帧间隔平滑插值，兼容滑移、换边、弹性压缩与形态降级产生的尺寸变化，
/// 并支持 `reduced_motion` 与 `snap_immediately` 瞬切模式（例如窗口连续缩放期间）。
#[derive(Clone, Debug)]
pub struct AvoidanceRectAnimator {
    rects: HashMap<u64, Rect>,
    speed: f32,
}

impl Default for AvoidanceRectAnimator {
    fn default() -> Self {
        Self::new(DEFAULT_AVOIDANCE_ANIMATION_SPEED)
    }
}

impl AvoidanceRectAnimator {
    /// 创建平滑矩形控制器（`speed` 为指数趋近速率，需大于 `0`）。
    #[must_use]
    pub fn new(speed: f32) -> Self {
        let clamped_speed = if speed.is_finite() && speed > 0.0 {
            speed
        } else {
            DEFAULT_AVOIDANCE_ANIMATION_SPEED
        };
        Self {
            rects: HashMap::new(),
            speed: clamped_speed,
        }
    }

    /// 使用最新求解结果步进平滑矩形，返回是否仍有未收敛动画需要继续重绘。
    ///
    /// 当 `reduced_motion` 或 `snap_immediately` 为 `true` 时直接瞬切至目标矩形并返回 `false`。
    pub fn step(
        &mut self,
        solution: &AvoidanceSolution,
        dt_sec: f32,
        reduced_motion: bool,
        snap_immediately: bool,
    ) -> bool {
        let dt = if dt_sec.is_finite() && dt_sec > 0.0 {
            dt_sec.min(0.25)
        } else {
            0.0
        };

        // 清理已退出求解结果或已挂起的陈旧节点缓存。
        self.rects.retain(|id, _| {
            solution
                .items
                .iter()
                .any(|item| item.id == *id && !item.is_suspended())
        });

        let snap = reduced_motion || snap_immediately || dt <= 0.0;
        let alpha = if snap {
            1.0
        } else {
            1.0 - (-dt * self.speed).exp()
        };

        let mut animating = false;
        for item in &solution.items {
            if item.is_suspended() {
                continue;
            }
            let target = item.resolved_rect;
            let current = self.rects.entry(item.id).or_insert(target);
            if snap {
                *current = target;
                continue;
            }
            let next_origin = current.origin + (target.origin - current.origin) * alpha;
            let next_size = current.size + (target.size - current.size) * alpha;
            let remaining_origin = (target.origin - next_origin).length();
            let remaining_size = (target.size - next_size).length();
            if remaining_origin <= 0.25 && remaining_size <= 0.25 {
                *current = target;
            } else {
                *current = Rect::new(
                    next_origin.x,
                    next_origin.y,
                    next_size.x.max(0.0),
                    next_size.y.max(0.0),
                );
                animating = true;
            }
        }

        animating
    }

    /// 立即将全部活跃节点瞬切至本次求解结果（无过渡动画）。
    pub fn snap_all(&mut self, solution: &AvoidanceSolution) {
        let _ = self.step(solution, 0.0, false, true);
    }

    /// 查询指定节点当前平滑后的渲染矩形。
    #[must_use]
    pub fn rect_of(&self, id: u64) -> Option<Rect> {
        self.rects.get(&id).copied()
    }

    /// 返回指定求解节点本帧实际渲染矩形（未缓存时回退至其 `resolved_rect`）。
    #[must_use]
    pub fn animated_rect_of(&self, item: &AvoidanceSolvedItem) -> Rect {
        self.rects
            .get(&item.id)
            .copied()
            .unwrap_or(item.resolved_rect)
    }

    /// 清空所有缓存矩形（如切换页面或重置视图时调用）。
    pub fn clear(&mut self) {
        self.rects.clear();
    }
}

/// 轴分离绕行移动：沿 `delta` 拖动浮动面板时，先尝试 X 轴移动、再尝试 Y 轴移动；
/// 若与 `obstacles` 中任一障碍物发生冲突（含 `gap` 间距），自动沿正交轴切线方向绕行或贴边钳制，
/// 同时确保结果完整落于 `safe_area` 之内。
#[must_use]
pub fn axis_separated_detour_move(
    rect: Rect,
    delta: Vec2,
    safe_area: Rect,
    gap: f32,
    obstacles: &[Rect],
) -> Rect {
    let safe = sanitize_safe_area(safe_area);
    let g = sanitize_non_negative(gap);
    let clamped_w = sanitize_non_negative(rect.width()).min(safe.width());
    let clamped_h = sanitize_non_negative(rect.height()).min(safe.height());
    let mut cur = clamp_rect_to_safe_area(
        Rect::new(
            fp_sanitize_finite(rect.origin.x),
            fp_sanitize_finite(rect.origin.y),
            clamped_w,
            clamped_h,
        ),
        safe,
    );
    let min_x = safe.origin.x;
    let max_x = (safe.max().x - cur.width()).max(min_x);
    let min_y = safe.origin.y;
    let max_y = (safe.max().y - cur.height()).max(min_y);

    let is_clear = |cand: Rect| -> bool {
        fits_inside_safe_area(cand, safe)
            && obstacles
                .iter()
                .filter(|o| o.is_finite() && !o.is_empty())
                .all(|&o| !conflicts_with_gap(cand, o, g))
    };

    // 1. 先处理 X 轴分量。
    if delta.x.is_finite() && delta.x.abs() > 1e-4 {
        let target_x = (cur.origin.x + delta.x).clamp(min_x, max_x);
        let cand_x = Rect::new(target_x, cur.origin.y, cur.width(), cur.height());
        if is_clear(cand_x) {
            cur.origin.x = target_x;
        } else {
            // 沿 Y 轴切线绕行（优先选择离当前 y 更近且无冲突的绕行位）。
            let mut y_candidates: Vec<f32> = Vec::new();
            for &obs in obstacles.iter().filter(|o| o.is_finite() && !o.is_empty()) {
                let above = (obs.origin.y - g - cur.height()).clamp(min_y, max_y);
                let below = (obs.max().y + g).clamp(min_y, max_y);
                y_candidates.push(above);
                y_candidates.push(below);
            }
            y_candidates.sort_by(|a, b| {
                (a - cur.origin.y)
                    .abs()
                    .total_cmp(&(b - cur.origin.y).abs())
            });
            if let Some(detour_y) = y_candidates
                .into_iter()
                .find(|&y| is_clear(Rect::new(target_x, y, cur.width(), cur.height())))
            {
                cur.origin.x = target_x;
                cur.origin.y = detour_y;
            } else {
                // 无法绕行时贴近障碍物边缘钳制。
                let mut clamped_x = cur.origin.x;
                let test = Rect::new(target_x, cur.origin.y, cur.width(), cur.height());
                for &obs in obstacles.iter().filter(|o| o.is_finite() && !o.is_empty()) {
                    if conflicts_with_gap(test, obs, g) {
                        let edge_x = if delta.x > 0.0 {
                            (obs.origin.x - g - cur.width()).clamp(min_x, max_x)
                        } else {
                            (obs.max().x + g).clamp(min_x, max_x)
                        };
                        let edge_cand = Rect::new(edge_x, cur.origin.y, cur.width(), cur.height());
                        if is_clear(edge_cand) {
                            clamped_x = edge_x;
                        }
                    }
                }
                cur.origin.x = clamped_x;
            }
        }
    }

    // 2. 再处理 Y 轴分量。
    if delta.y.is_finite() && delta.y.abs() > 1e-4 {
        let target_y = (cur.origin.y + delta.y).clamp(min_y, max_y);
        let cand_y = Rect::new(cur.origin.x, target_y, cur.width(), cur.height());
        if is_clear(cand_y) {
            cur.origin.y = target_y;
        } else {
            // 沿 X 轴切线绕行（优先选择离当前 x 更近且无冲突的绕行位）。
            let mut x_candidates: Vec<f32> = Vec::new();
            for &obs in obstacles.iter().filter(|o| o.is_finite() && !o.is_empty()) {
                let left = (obs.origin.x - g - cur.width()).clamp(min_x, max_x);
                let right = (obs.max().x + g).clamp(min_x, max_x);
                x_candidates.push(left);
                x_candidates.push(right);
            }
            x_candidates.sort_by(|a, b| {
                (a - cur.origin.x)
                    .abs()
                    .total_cmp(&(b - cur.origin.x).abs())
            });
            if let Some(detour_x) = x_candidates
                .into_iter()
                .find(|&x| is_clear(Rect::new(x, target_y, cur.width(), cur.height())))
            {
                cur.origin.x = detour_x;
                cur.origin.y = target_y;
            } else {
                let mut clamped_y = cur.origin.y;
                let test = Rect::new(cur.origin.x, target_y, cur.width(), cur.height());
                for &obs in obstacles.iter().filter(|o| o.is_finite() && !o.is_empty()) {
                    if conflicts_with_gap(test, obs, g) {
                        let edge_y = if delta.y > 0.0 {
                            (obs.origin.y - g - cur.height()).clamp(min_y, max_y)
                        } else {
                            (obs.max().y + g).clamp(min_y, max_y)
                        };
                        let edge_cand = Rect::new(cur.origin.x, edge_y, cur.width(), cur.height());
                        if is_clear(edge_cand) {
                            clamped_y = edge_y;
                        }
                    }
                }
                cur.origin.y = clamped_y;
            }
        }
    }

    clamp_rect_to_safe_area(cur, safe)
}

/// 轴分离贴边约束移动：分别校验 X 轴与 Y 轴目标位置是否撞击 `obstacles`，
/// 撞击轴保持上一帧坐标 `prev_origin` 实现顺滑贴边滑动，并始终钳制在 `safe_area` 之内。
#[must_use]
pub fn axis_separated_slide_move(
    desired_origin: Vec2,
    prev_origin: Vec2,
    size: Vec2,
    safe_area: Rect,
    obstacles: &[Rect],
) -> Vec2 {
    let safe = sanitize_safe_area(safe_area);
    let w = sanitize_non_negative(size.x).min(safe.width());
    let h = sanitize_non_negative(size.y).min(safe.height());

    let start = clamp_rect_to_safe_area(
        Rect::new(
            if prev_origin.x.is_finite() {
                prev_origin.x
            } else {
                safe.origin.x
            },
            if prev_origin.y.is_finite() {
                prev_origin.y
            } else {
                safe.origin.y
            },
            w,
            h,
        ),
        safe,
    );
    let target = clamp_rect_to_safe_area(
        Rect::new(
            if desired_origin.x.is_finite() {
                desired_origin.x
            } else {
                safe.origin.x
            },
            if desired_origin.y.is_finite() {
                desired_origin.y
            } else {
                safe.origin.y
            },
            w,
            h,
        ),
        safe,
    );

    let hits_any = |cand: Rect| -> bool {
        obstacles
            .iter()
            .filter(|o| o.is_finite() && !o.is_empty())
            .any(|&o| overlap_area(cand, o) > 0.0)
    };

    let try_x = Rect::new(target.origin.x, start.origin.y, w, h);
    let final_x = if hits_any(try_x) {
        start.origin.x
    } else {
        target.origin.x
    };
    let try_y = Rect::new(final_x, target.origin.y, w, h);
    let final_y = if hits_any(try_y) {
        start.origin.y
    } else {
        target.origin.y
    };

    Vec2::new(final_x, final_y)
}

const fn role_rank(role: AvoidanceRole) -> u8 {
    match role {
        AvoidanceRole::Fixed => 1,
        AvoidanceRole::Movable => 0,
    }
}

fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn sanitize_safe_area(rect: Rect) -> Rect {
    if !rect.is_finite() {
        return Rect::ZERO;
    }
    Rect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.x.max(0.0),
        rect.size.y.max(0.0),
    )
}

fn clamp_rect_to_safe_area(rect: Rect, safe: Rect) -> Rect {
    let w = rect.width().max(0.0);
    let h = rect.height().max(0.0);
    let min_x = safe.origin.x;
    let min_y = safe.origin.y;
    let max_x = (safe.origin.x + safe.width() - w).max(min_x);
    let max_y = (safe.origin.y + safe.height() - h).max(min_y);
    Rect::new(
        rect.origin.x.clamp(min_x, max_x),
        rect.origin.y.clamp(min_y, max_y),
        w,
        h,
    )
}

fn clamp_fixed_item_to_safe_area(item: &AvoidanceItem, safe: Rect) -> Rect {
    let mut w = item.desired_rect.width().max(0.0);
    let mut h = item.desired_rect.height().max(0.0);
    if let Some(min_size) = item.min_size {
        if item.shrink_axes.allows_horizontal() && w > safe.width() {
            let min_w = sanitize_non_negative(min_size.x).min(w);
            w = safe.width().clamp(min_w, w);
        }
        if item.shrink_axes.allows_vertical() && h > safe.height() {
            let min_h = sanitize_non_negative(min_size.y).min(h);
            h = safe.height().clamp(min_h, h);
        }
    }
    clamp_rect_to_safe_area(
        Rect::new(item.desired_rect.origin.x, item.desired_rect.origin.y, w, h),
        safe,
    )
}

fn fits_inside_safe_area(rect: Rect, safe: Rect) -> bool {
    const EPS: f32 = 0.01;
    let min = rect.min();
    let max = rect.max();
    let smin = safe.min();
    let smax = safe.max();
    min.x >= smin.x - EPS && min.y >= smin.y - EPS && max.x <= smax.x + EPS && max.y <= smax.y + EPS
}

fn overlap_area(a: Rect, b: Rect) -> f32 {
    let inter = a.intersect(&b);
    if inter.is_empty() { 0.0 } else { inter.area() }
}

fn conflicts_with_gap(a: Rect, b: Rect, gap: f32) -> bool {
    let a_min = a.min();
    let a_max = a.max();
    let b_min = b.min();
    let b_max = b.max();
    let separated_x = a_max.x + gap <= b_min.x || b_max.x + gap <= a_min.x;
    let separated_y = a_max.y + gap <= b_min.y || b_max.y + gap <= a_min.y;
    !(separated_x || separated_y)
}

fn has_any_conflict(rect: Rect, gap: f32, placed: &[(Rect, f32)]) -> bool {
    placed
        .iter()
        .any(|&(obs, obs_gap)| conflicts_with_gap(rect, obs, gap.max(obs_gap)))
}

fn total_overlap_area(rect: Rect, placed: &[(Rect, f32)]) -> f32 {
    placed.iter().map(|&(obs, _)| overlap_area(rect, obs)).sum()
}

fn distance_sq(a: Rect, b: Rect) -> f32 {
    let dx = a.origin.x - b.origin.x;
    let dy = a.origin.y - b.origin.y;
    dx * dx + dy * dy
}

fn push_in_direction(rect: Rect, obstacle: Rect, gap: f32, dir: AvoidanceDirection) -> Rect {
    let w = rect.width();
    let h = rect.height();
    match dir {
        AvoidanceDirection::Up => Rect::new(rect.origin.x, obstacle.origin.y - h - gap, w, h),
        AvoidanceDirection::Down => Rect::new(rect.origin.x, obstacle.max().y + gap, w, h),
        AvoidanceDirection::Left => Rect::new(obstacle.origin.x - w - gap, rect.origin.y, w, h),
        AvoidanceDirection::Right => Rect::new(obstacle.max().x + gap, rect.origin.y, w, h),
    }
}

fn iterative_slide(
    start: Rect,
    safe: Rect,
    gap: f32,
    dir: AvoidanceDirection,
    placed: &[(Rect, f32)],
) -> Rect {
    let mut cur = start;
    for _ in 0..4 {
        let Some(&(obs, obs_gap)) = placed
            .iter()
            .find(|&&(obs, obs_gap)| conflicts_with_gap(cur, obs, gap.max(obs_gap)))
        else {
            break;
        };
        cur = push_in_direction(cur, obs, gap.max(obs_gap), dir);
        if !fits_inside_safe_area(cur, safe) {
            break;
        }
    }
    cur
}

fn collect_pose_candidates(
    base: Rect,
    safe: Rect,
    gap: f32,
    directions: [AvoidanceDirection; 4],
    placed: &[(Rect, f32)],
) -> Vec<(Rect, usize)> {
    let mut candidates: Vec<(Rect, usize)> = Vec::new();
    let w = base.width();
    let h = base.height();

    // 按偏好方向生成迭代滑移与针对每个障碍物的轴向紧贴候选位。
    for (dir_rank, &dir) in directions.iter().enumerate() {
        let slid = iterative_slide(base, safe, gap, dir, placed);
        candidates.push((slid, dir_rank));

        for &(obs, obs_gap) in placed {
            let eff_gap = gap.max(obs_gap);
            let direct = push_in_direction(base, obs, eff_gap, dir);
            candidates.push((direct, dir_rank));
            let clamped_direct = clamp_rect_to_safe_area(direct, safe);
            candidates.push((clamped_direct, dir_rank));
        }
    }

    // 生成安全区内镜像换边候选位（水平镜像、垂直镜像、对角镜像）与四角锚点。
    let mirror_x = safe.origin.x + safe.width() - (base.origin.x - safe.origin.x) - w;
    let mirror_y = safe.origin.y + safe.height() - (base.origin.y - safe.origin.y) - h;
    let extra_candidates = [
        Rect::new(mirror_x, base.origin.y, w, h),
        Rect::new(base.origin.x, mirror_y, w, h),
        Rect::new(mirror_x, mirror_y, w, h),
        Rect::new(safe.origin.x, safe.origin.y, w, h),
        Rect::new(safe.max().x - w, safe.origin.y, w, h),
        Rect::new(safe.origin.x, safe.max().y - h, w, h),
        Rect::new(safe.max().x - w, safe.max().y - h, w, h),
    ];
    for rect in extra_candidates {
        candidates.push((clamp_rect_to_safe_area(rect, safe), 4));
    }

    candidates
}

fn find_clean_placement(
    base: Rect,
    safe: Rect,
    gap: f32,
    directions: [AvoidanceDirection; 4],
    placed: &[(Rect, f32)],
) -> Option<Rect> {
    if fits_inside_safe_area(base, safe) && !has_any_conflict(base, gap, placed) {
        return Some(base);
    }

    let candidates = collect_pose_candidates(base, safe, gap, directions, placed);
    let mut best_clean: Option<(Rect, f32, usize)> = None;
    for &(cand, dir_rank) in &candidates {
        if !fits_inside_safe_area(cand, safe) || has_any_conflict(cand, gap, placed) {
            continue;
        }
        let dist = distance_sq(cand, base);
        let better = match best_clean {
            None => true,
            Some((_, best_dist, best_rank)) => {
                dist < best_dist - 0.01
                    || ((dist - best_dist).abs() <= 0.01 && dir_rank < best_rank)
            }
        };
        if better {
            best_clean = Some((cand, dist, dir_rank));
        }
    }

    best_clean.map(|(rect, _, _)| rect)
}

/// 在给定固定水平范围 `[x, x + w]` 下，从 `safe` 垂直区间内剔除冲突障碍后返回全部空闲垂直段。
fn free_vertical_intervals(
    x: f32,
    w: f32,
    safe: Rect,
    gap: f32,
    placed: &[(Rect, f32)],
) -> Vec<(f32, f32)> {
    let mut blocked: Vec<(f32, f32)> = Vec::new();
    for &(obs, obs_gap) in placed {
        let eff_gap = gap.max(obs_gap);
        if x + w + eff_gap <= obs.origin.x || obs.max().x + eff_gap <= x {
            continue;
        }
        let b0 = (obs.origin.y - eff_gap).clamp(safe.origin.y, safe.max().y);
        let b1 = (obs.max().y + eff_gap).clamp(safe.origin.y, safe.max().y);
        if b1 > b0 {
            blocked.push((b0, b1));
        }
    }
    subtract_intervals(safe.origin.y, safe.max().y, blocked)
}

/// 在给定固定垂直范围 `[y, y + h]` 下，从 `safe` 水平区间内剔除冲突障碍后返回全部空闲水平段。
fn free_horizontal_intervals(
    y: f32,
    h: f32,
    safe: Rect,
    gap: f32,
    placed: &[(Rect, f32)],
) -> Vec<(f32, f32)> {
    let mut blocked: Vec<(f32, f32)> = Vec::new();
    for &(obs, obs_gap) in placed {
        let eff_gap = gap.max(obs_gap);
        if y + h + eff_gap <= obs.origin.y || obs.max().y + eff_gap <= y {
            continue;
        }
        let b0 = (obs.origin.x - eff_gap).clamp(safe.origin.x, safe.max().x);
        let b1 = (obs.max().x + eff_gap).clamp(safe.origin.x, safe.max().x);
        if b1 > b0 {
            blocked.push((b0, b1));
        }
    }
    subtract_intervals(safe.origin.x, safe.max().x, blocked)
}

fn subtract_intervals(start: f32, end: f32, mut blocked: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    if end <= start {
        return Vec::new();
    }
    blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut free = Vec::new();
    let mut cursor = start;
    for (b0, b1) in blocked {
        if b0 > cursor {
            free.push((cursor, b0));
        }
        if b1 > cursor {
            cursor = b1;
        }
    }
    if cursor < end {
        free.push((cursor, end));
    }
    free
}

/// 第 2 级弹性压缩求解：在 `shrink_axes` 与 `min_size` 约束内寻找保留面积最大且无冲突的落位。
fn try_shrink_placement(
    item: &AvoidanceItem,
    base: Rect,
    safe: Rect,
    gap: f32,
    placed: &[(Rect, f32)],
) -> Option<Rect> {
    let min_size = item.min_size?;
    if matches!(item.shrink_axes, AvoidanceShrinkAxes::None) {
        return None;
    }

    let desired_w = item.desired_rect.width().max(0.0);
    let desired_h = item.desired_rect.height().max(0.0);
    let allow_x = item.shrink_axes.allows_horizontal();
    let allow_y = item.shrink_axes.allows_vertical();

    let min_w = if allow_x {
        sanitize_non_negative(min_size.x).min(desired_w)
    } else {
        desired_w
    };
    let min_h = if allow_y {
        sanitize_non_negative(min_size.y).min(desired_h)
    } else {
        desired_h
    };

    if min_w > safe.width() + 0.01 || min_h > safe.height() + 0.01 {
        return None;
    }
    if !allow_x && desired_w > safe.width() + 0.01 {
        return None;
    }
    if !allow_y && desired_h > safe.height() + 0.01 {
        return None;
    }

    let mut best: Option<(Rect, f32, f32)> = None;
    let mut consider = |cand: Rect| {
        if cand.width() < min_w - 0.01
            || cand.height() < min_h - 0.01
            || cand.width() > desired_w + 0.01
            || cand.height() > desired_h + 0.01
        {
            return;
        }
        if !fits_inside_safe_area(cand, safe) || has_any_conflict(cand, gap, placed) {
            return;
        }
        let area = cand.area();
        let dist = distance_sq(cand, base);
        let better = match best {
            None => true,
            Some((_, best_area, best_dist)) => {
                area > best_area + 0.5
                    || ((area - best_area).abs() <= 0.5 && dist < best_dist - 0.01)
            }
        };
        if better {
            best = Some((cand, area, dist));
        }
    };

    // 1. 纵向弹性压缩：固定宽度，沿候选 X 槽提取最大无冲突垂直区间。
    if allow_y {
        let w = desired_w.min(safe.width());
        if w >= min_w - 0.01 {
            let max_x = (safe.max().x - w).max(safe.origin.x);
            let mut x_slots = vec![
                base.origin.x.clamp(safe.origin.x, max_x),
                safe.origin.x,
                max_x,
            ];
            for &(obs, obs_gap) in placed {
                let eff_gap = gap.max(obs_gap);
                x_slots.push((obs.origin.x - eff_gap - w).clamp(safe.origin.x, max_x));
                x_slots.push((obs.max().x + eff_gap).clamp(safe.origin.x, max_x));
            }
            for x in x_slots {
                for (y0, y1) in free_vertical_intervals(x, w, safe, gap, placed) {
                    let avail_h = y1 - y0;
                    if avail_h >= min_h - 0.01 {
                        let h = avail_h.min(desired_h);
                        let y = base.origin.y.clamp(y0, (y1 - h).max(y0));
                        consider(Rect::new(x, y, w, h));
                    }
                }
            }
        }
    }

    // 2. 横向弹性压缩：固定高度，沿候选 Y 槽提取最大无冲突水平区间。
    if allow_x {
        let h = desired_h.min(safe.height());
        if h >= min_h - 0.01 {
            let max_y = (safe.max().y - h).max(safe.origin.y);
            let mut y_slots = vec![
                base.origin.y.clamp(safe.origin.y, max_y),
                safe.origin.y,
                max_y,
            ];
            for &(obs, obs_gap) in placed {
                let eff_gap = gap.max(obs_gap);
                y_slots.push((obs.origin.y - eff_gap - h).clamp(safe.origin.y, max_y));
                y_slots.push((obs.max().y + eff_gap).clamp(safe.origin.y, max_y));
            }
            for y in y_slots {
                for (x0, x1) in free_horizontal_intervals(y, h, safe, gap, placed) {
                    let avail_w = x1 - x0;
                    if avail_w >= min_w - 0.01 {
                        let w = avail_w.min(desired_w);
                        let x = base.origin.x.clamp(x0, (x1 - w).max(x0));
                        consider(Rect::new(x, y, w, h));
                    }
                }
            }
        }
    }

    // 3. 双向协同压缩兜底：在安全区钳制尺寸、等比步进尺寸与最小尺寸上复跑无冲突位姿求解。
    if allow_x && allow_y {
        let clamped_w = desired_w.min(safe.width()).max(min_w);
        let clamped_h = desired_h.min(safe.height()).max(min_h);
        let probe_sizes = [
            Vec2::new(clamped_w, clamped_h),
            Vec2::new(
                min_w + (clamped_w - min_w) * 0.75,
                min_h + (clamped_h - min_h) * 0.75,
            ),
            Vec2::new(
                min_w + (clamped_w - min_w) * 0.5,
                min_h + (clamped_h - min_h) * 0.5,
            ),
            Vec2::new(min_w, min_h),
        ];
        for size in probe_sizes {
            let probe_base = clamp_rect_to_safe_area(
                Rect::new(
                    item.desired_rect.origin.x,
                    item.desired_rect.origin.y,
                    size.x,
                    size.y,
                ),
                safe,
            );
            if let Some(found) =
                find_clean_placement(probe_base, safe, gap, item.preferred_directions, placed)
            {
                consider(found);
            }
        }
    }

    best.map(|(rect, _, _)| rect)
}

fn solve_movable_item(
    item: &AvoidanceItem,
    base: Rect,
    safe: Rect,
    gap: f32,
    placed: &[(Rect, f32)],
) -> (Rect, AvoidancePlacementState, bool, f32) {
    // 第 1 级：完整期望尺寸下的首选位、方向滑移与镜像换边。
    if let Some(clean) = find_clean_placement(base, safe, gap, item.preferred_directions, placed) {
        return (clean, AvoidancePlacementState::Full, false, 0.0);
    }

    // 第 2 级：按 shrink_axes 弹性压缩至 min_size。
    if let Some(shrunk) = try_shrink_placement(item, base, safe, gap, placed) {
        return (shrunk, AvoidancePlacementState::Shrunk, false, 0.0);
    }

    // 第 3 级：按序尝试 degraded_variants 降级形态（最多 3 档），命中即早停。
    for (variant_idx, &variant_size) in item
        .degraded_variants
        .iter()
        .take(MAX_DEGRADED_VARIANTS)
        .enumerate()
    {
        if !variant_size.x.is_finite()
            || !variant_size.y.is_finite()
            || variant_size.x <= 0.0
            || variant_size.y <= 0.0
        {
            continue;
        }
        let variant_base = clamp_rect_to_safe_area(
            Rect::new(
                item.desired_rect.origin.x,
                item.desired_rect.origin.y,
                variant_size.x,
                variant_size.y,
            ),
            safe,
        );
        if let Some(found) =
            find_clean_placement(variant_base, safe, gap, item.preferred_directions, placed)
        {
            return (
                found,
                AvoidancePlacementState::Degraded(variant_idx),
                false,
                0.0,
            );
        }
    }

    // 第 4 级：按 overflow_policy 执行自动挂起或最小重叠回退。
    match item.overflow_policy {
        OverflowPolicy::Suspend => (
            Rect::new(base.origin.x, base.origin.y, 0.0, 0.0),
            AvoidancePlacementState::AutoSuspended,
            false,
            0.0,
        ),
        OverflowPolicy::OverlapFallback => {
            let candidates =
                collect_pose_candidates(base, safe, gap, item.preferred_directions, placed);
            let mut best_fallback = (base, total_overlap_area(base, placed), 0.0_f32);
            for &(cand, _) in &candidates {
                let clamped = clamp_rect_to_safe_area(cand, safe);
                let ov = total_overlap_area(clamped, placed);
                let dist = distance_sq(clamped, base);
                let better = ov < best_fallback.1 - 0.01
                    || ((ov - best_fallback.1).abs() <= 0.01 && dist < best_fallback.2 - 0.01);
                if better {
                    best_fallback = (clamped, ov, dist);
                }
            }
            let (fallback_rect, ov, _) = best_fallback;
            let state = if ov > 0.01 {
                AvoidancePlacementState::Overlapped
            } else {
                AvoidancePlacementState::Full
            };
            (fallback_rect, state, ov > 0.01, ov)
        }
    }
}

/// 默认边缘磁吸阈值（逻辑像素）。
pub const DEFAULT_EDGE_SNAP_THRESHOLD: f32 = 8.0;

/// 拖动中浮岛在同层避让求解器中获得的临时最高优先级。
pub const DRAGGING_AVOIDANCE_PRIORITY: i32 = 10_000;

/// 浮岛在视口安全区内的九宫格/边缘吸附锚点。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EdgeAnchor {
    /// 左上角锚点。
    #[default]
    TopLeft,
    /// 顶部水平居中锚点。
    TopCenter,
    /// 右上角锚点。
    TopRight,
    /// 左侧垂直居中锚点。
    CenterLeft,
    /// 右侧垂直居中锚点。
    CenterRight,
    /// 左下角锚点。
    BottomLeft,
    /// 底部水平居中锚点。
    BottomCenter,
    /// 右下角锚点。
    BottomRight,
}

impl From<EdgeAnchor> for RectAnchor {
    #[inline]
    fn from(anchor: EdgeAnchor) -> Self {
        match anchor {
            EdgeAnchor::TopLeft => Self::TopLeft,
            EdgeAnchor::TopCenter => Self::TopCenter,
            EdgeAnchor::TopRight => Self::TopRight,
            EdgeAnchor::CenterLeft => Self::CenterLeft,
            EdgeAnchor::CenterRight => Self::CenterRight,
            EdgeAnchor::BottomLeft => Self::BottomLeft,
            EdgeAnchor::BottomCenter => Self::BottomCenter,
            EdgeAnchor::BottomRight => Self::BottomRight,
        }
    }
}

/// 视口缩放稳定的浮岛边缘锚定偏移坐标。
///
/// `offset_x` / `offset_y` 始终以逻辑像素记录相对对应锚点基准位的增量：
/// - 靠左/靠顶时正值向画布内侧偏移；
/// - 靠右/靠底时负值向画布内侧偏移，正值向边缘方向；
/// - 居中时表示相对水平/垂直中心线的微调偏移。
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EdgeAnchoredOffset {
    /// 吸附锚点方位。
    pub anchor: EdgeAnchor,
    /// 相对锚点基准位的水平偏移（逻辑像素）。
    pub offset_x: f32,
    /// 相对锚点基准位的垂直偏移（逻辑像素）。
    pub offset_y: f32,
}

impl EdgeAnchoredOffset {
    /// 构造指定锚点与偏移的浮岛坐标。
    #[must_use]
    pub const fn new(anchor: EdgeAnchor, offset_x: f32, offset_y: f32) -> Self {
        Self {
            anchor,
            offset_x,
            offset_y,
        }
    }

    /// 构造贴合指定锚点零额外偏移的默认坐标。
    #[must_use]
    pub const fn at(anchor: EdgeAnchor) -> Self {
        Self::new(anchor, 0.0, 0.0)
    }

    /// 将边缘锚定坐标解析为当前视口安全区内的绝对逻辑像素矩形，并钳制防越界。
    #[must_use]
    pub fn resolve_rect(self, viewport: Rect, size: Vec2, safe_margin: f32) -> Rect {
        let margin = fp_sanitize_non_negative(safe_margin);
        let vw = fp_sanitize_non_negative(viewport.size.x);
        let vh = fp_sanitize_non_negative(viewport.size.y);
        let usable_w = (vw - margin * 2.0).max(0.0);
        let usable_h = (vh - margin * 2.0).max(0.0);
        let w = fp_sanitize_non_negative(size.x).min(usable_w);
        let h = fp_sanitize_non_negative(size.y).min(usable_h);

        let min_x = viewport.origin.x + margin;
        let max_x = (viewport.origin.x + vw - margin - w).max(min_x);
        let min_y = viewport.origin.y + margin;
        let max_y = (viewport.origin.y + vh - margin - h).max(min_y);
        let center_x = viewport.origin.x + (vw - w) * 0.5;
        let center_y = viewport.origin.y + (vh - h) * 0.5;

        let (base_x, base_y) = match self.anchor {
            EdgeAnchor::TopLeft => (min_x, min_y),
            EdgeAnchor::TopCenter => (center_x, min_y),
            EdgeAnchor::TopRight => (max_x, min_y),
            EdgeAnchor::CenterLeft => (min_x, center_y),
            EdgeAnchor::CenterRight => (max_x, center_y),
            EdgeAnchor::BottomLeft => (min_x, max_y),
            EdgeAnchor::BottomCenter => (center_x, max_y),
            EdgeAnchor::BottomRight => (max_x, max_y),
        };

        let ox = fp_sanitize_finite(self.offset_x);
        let oy = fp_sanitize_finite(self.offset_y);

        Rect::new(
            (base_x + ox).clamp(min_x, max_x),
            (base_y + oy).clamp(min_y, max_y),
            w,
            h,
        )
    }

    /// 从拖拽结束时的绝对矩形反推出最近边缘锚点与磁吸后的相对偏移。
    #[must_use]
    pub fn from_rect(rect: Rect, viewport: Rect, safe_margin: f32, snap_threshold: f32) -> Self {
        let margin = fp_sanitize_non_negative(safe_margin);
        let snap = fp_sanitize_non_negative(snap_threshold);
        let vw = fp_sanitize_non_negative(viewport.size.x);
        let vh = fp_sanitize_non_negative(viewport.size.y);
        let usable_w = (vw - margin * 2.0).max(0.0);
        let usable_h = (vh - margin * 2.0).max(0.0);
        let w = fp_sanitize_non_negative(rect.size.x).min(usable_w);
        let h = fp_sanitize_non_negative(rect.size.y).min(usable_h);

        let min_x = viewport.origin.x + margin;
        let max_x = (viewport.origin.x + vw - margin - w).max(min_x);
        let min_y = viewport.origin.y + margin;
        let max_y = (viewport.origin.y + vh - margin - h).max(min_y);
        let center_x = viewport.origin.x + (vw - w) * 0.5;
        let center_y = viewport.origin.y + (vh - h) * 0.5;

        let x = fp_sanitize_finite(rect.origin.x).clamp(min_x, max_x);
        let y = fp_sanitize_finite(rect.origin.y).clamp(min_y, max_y);

        let d_left = (x - min_x).abs();
        let d_hcenter = (x - center_x).abs();
        let d_right = (max_x - x).abs();

        let d_top = (y - min_y).abs();
        let d_vcenter = (y - center_y).abs();
        let d_bottom = (max_y - y).abs();

        // 水平三选一：左 / 中 / 右
        let h_bucket = if d_hcenter <= d_left && d_hcenter <= d_right && d_hcenter <= snap * 2.5 {
            1u8
        } else if d_left <= d_right {
            0u8
        } else {
            2u8
        };

        // 垂直三选一：顶 / 中 / 底（仅当水平贴左或贴右时允许垂直居中锚点）
        let v_bucket = if h_bucket != 1
            && d_vcenter <= d_top
            && d_vcenter <= d_bottom
            && d_vcenter <= snap * 2.5
        {
            1u8
        } else if d_top <= d_bottom {
            0u8
        } else {
            2u8
        };

        let anchor = match (h_bucket, v_bucket) {
            (0, 0) => EdgeAnchor::TopLeft,
            (1, 0) => EdgeAnchor::TopCenter,
            (2, 0) => EdgeAnchor::TopRight,
            (0, 1) => EdgeAnchor::CenterLeft,
            (2, 1) => EdgeAnchor::CenterRight,
            (0, 2) => EdgeAnchor::BottomLeft,
            (1, 2) => EdgeAnchor::BottomCenter,
            _ => EdgeAnchor::BottomRight,
        };

        let (base_x, base_y) = match anchor {
            EdgeAnchor::TopLeft => (min_x, min_y),
            EdgeAnchor::TopCenter => (center_x, min_y),
            EdgeAnchor::TopRight => (max_x, min_y),
            EdgeAnchor::CenterLeft => (min_x, center_y),
            EdgeAnchor::CenterRight => (max_x, center_y),
            EdgeAnchor::BottomLeft => (min_x, max_y),
            EdgeAnchor::BottomCenter => (center_x, max_y),
            EdgeAnchor::BottomRight => (max_x, max_y),
        };

        let raw_ox = x - base_x;
        let raw_oy = y - base_y;
        let offset_x = if raw_ox.abs() <= snap { 0.0 } else { raw_ox };
        let offset_y = if raw_oy.abs() <= snap { 0.0 } else { raw_oy };

        Self {
            anchor,
            offset_x,
            offset_y,
        }
    }
}

/// 一体化导轨抽屉浮岛的抽屉展开方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DrawerExpandSide {
    /// 导轨位于视口左半区时，抽屉向右侧（画布内侧）展开。
    #[default]
    Right,
    /// 导轨位于视口右半区时，抽屉向左侧（画布内侧）展开。
    Left,
}

/// 一体化「导轨 + 抽屉」耦合浮岛的求解几何结果。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FloatingRailDrawerGeometry {
    /// 抽屉相对导轨的展开方向。
    pub expand_side: DrawerExpandSide,
    /// 导轨矩形（逻辑像素）。
    pub rail_rect: Rect,
    /// 展开态抽屉矩形（未展开时宽为 0）。
    pub drawer_rect: Rect,
    /// 整体耦合外接矩形（供避让求解器按单个整体浮岛参与避让）。
    pub union_rect: Rect,
}

/// 一体化「导轨 + 抽屉」耦合浮岛布局求解器。
pub struct FloatingRailDrawerLayout;

impl FloatingRailDrawerLayout {
    /// 根据导轨期望矩形、抽屉尺寸与视口范围，自动判向展开并计算耦合外接矩形。
    #[must_use]
    pub fn resolve(
        rail_rect: Rect,
        drawer_open: bool,
        drawer_size: Vec2,
        viewport: Rect,
        safe_margin: f32,
        gap: f32,
    ) -> FloatingRailDrawerGeometry {
        let margin = fp_sanitize_non_negative(safe_margin);
        let inner_gap = fp_sanitize_non_negative(gap);
        let vw = fp_sanitize_non_negative(viewport.size.x);
        let vh = fp_sanitize_non_negative(viewport.size.y);
        let min_x = viewport.origin.x + margin;
        let max_x_edge = (viewport.origin.x + vw - margin).max(min_x);
        let min_y = viewport.origin.y + margin;
        let max_y_edge = (viewport.origin.y + vh - margin).max(min_y);

        let rail_w = fp_sanitize_non_negative(rail_rect.size.x).min((max_x_edge - min_x).max(0.0));
        let rail_h = fp_sanitize_non_negative(rail_rect.size.y).min((max_y_edge - min_y).max(0.0));
        let rx =
            fp_sanitize_finite(rail_rect.origin.x).clamp(min_x, (max_x_edge - rail_w).max(min_x));
        let ry =
            fp_sanitize_finite(rail_rect.origin.y).clamp(min_y, (max_y_edge - rail_h).max(min_y));
        let clamped_rail = Rect::new(rx, ry, rail_w, rail_h);

        let rail_center_x = clamped_rail.origin.x + clamped_rail.size.x * 0.5;
        let viewport_center_x = viewport.origin.x + vw * 0.5;
        let expand_side = if rail_center_x <= viewport_center_x {
            DrawerExpandSide::Right
        } else {
            DrawerExpandSide::Left
        };

        if !drawer_open {
            return FloatingRailDrawerGeometry {
                expand_side,
                rail_rect: clamped_rail,
                drawer_rect: Rect::new(clamped_rail.origin.x, clamped_rail.origin.y, 0.0, 0.0),
                union_rect: clamped_rail,
            };
        }

        let avail_w = (max_x_edge - min_x - rail_w - inner_gap).max(0.0);
        let dw = fp_sanitize_non_negative(drawer_size.x).min(avail_w);
        let dh = fp_sanitize_non_negative(drawer_size.y).min((max_y_edge - min_y).max(0.0));
        let dy = clamped_rail
            .origin
            .y
            .clamp(min_y, (max_y_edge - dh).max(min_y));

        let (final_rail_x, drawer_x) = match expand_side {
            DrawerExpandSide::Right => {
                let desired_dx = clamped_rail.origin.x + rail_w + inner_gap;
                let max_dx = (max_x_edge - dw).max(min_x);
                let dx = desired_dx.min(max_dx);
                let adjusted_rx = (dx - inner_gap - rail_w).max(min_x);
                (adjusted_rx, dx)
            }
            DrawerExpandSide::Left => {
                let desired_dx = clamped_rail.origin.x - inner_gap - dw;
                let dx = desired_dx.max(min_x);
                let adjusted_rx = (dx + dw + inner_gap).min((max_x_edge - rail_w).max(min_x));
                (adjusted_rx, dx)
            }
        };

        let final_rail = Rect::new(final_rail_x, clamped_rail.origin.y, rail_w, rail_h);
        let drawer_rect = Rect::new(drawer_x, dy, dw, dh);
        let ux0 = final_rail.origin.x.min(drawer_rect.origin.x);
        let uy0 = final_rail.origin.y.min(drawer_rect.origin.y);
        let ux1 = (final_rail.origin.x + final_rail.size.x)
            .max(drawer_rect.origin.x + drawer_rect.size.x);
        let uy1 = (final_rail.origin.y + final_rail.size.y)
            .max(drawer_rect.origin.y + drawer_rect.size.y);

        FloatingRailDrawerGeometry {
            expand_side,
            rail_rect: final_rail,
            drawer_rect,
            union_rect: Rect::new(ux0, uy0, (ux1 - ux0).max(0.0), (uy1 - uy0).max(0.0)),
        }
    }
}

/// 构造参与分层避让的可拖动浮岛节点。
///
/// 当 `is_dragging == true` 时，自动将该浮岛临时提升为同层最高优先级 `Fixed` 障碍
/// （[`DRAGGING_AVOIDANCE_PRIORITY`]），从而驱动同层兄弟浮岛平滑滑移让位，
/// 同时不破坏兄弟浮岛自身持久化的期望坐标。
#[must_use]
pub const fn build_draggable_avoidance_item(
    id: u64,
    layer: AvoidanceLayerId,
    base_priority: i32,
    is_dragging: bool,
    desired_rect: Rect,
    preferred_directions: [AvoidanceDirection; 4],
) -> AvoidanceItem {
    let item = if is_dragging {
        AvoidanceItem::fixed(id, layer, DRAGGING_AVOIDANCE_PRIORITY, desired_rect)
    } else {
        AvoidanceItem::movable(id, layer, base_priority, desired_rect)
    };
    item.with_preferred_directions(preferred_directions)
}

#[inline]
fn fp_sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn fp_sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::{
        AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, AvoidancePlacementState,
        AvoidanceRectAnimator, AvoidanceShrinkAxes, ExclusionZone, LayeredAvoidanceSolver,
        OverflowPolicy, axis_separated_detour_move, axis_separated_slide_move,
        fits_inside_safe_area, overlap_area,
    };
    use unbound_math::{Rect, Vec2};

    #[test]
    fn same_layer_movable_item_avoids_higher_priority_fixed_obstacle() {
        let cfg = AvoidanceLayoutConfig::from_viewport(1280.0, 800.0, 12.0, 44.0, 8.0);
        let items = [
            AvoidanceItem::fixed(
                1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(400.0, 720.0, 480.0, 60.0),
            ),
            AvoidanceItem::movable(
                2,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(460.0, 730.0, 360.0, 52.0),
            ),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        assert!(!sol.any_overlapped());
        assert!(!sol.has_same_layer_overlap());

        let fixed = sol.get(1).expect("fixed item present");
        let movable = sol.get(2).expect("movable item present");
        assert!(!fixed.displaced);
        assert!(movable.displaced);
        assert_eq!(movable.placement_state, AvoidancePlacementState::Full);
        // 可移动浮条应向上滑移至固定障碍物上方并保留 >= 8px 间距。
        assert!(movable.resolved_rect.max().y <= fixed.resolved_rect.origin.y - 8.0 + 0.01);
        // 原始期望矩形保持不变。
        assert_eq!(movable.desired_rect, Rect::new(460.0, 730.0, 360.0, 52.0));
    }

    #[test]
    fn different_layers_never_displace_each_other() {
        let cfg = AvoidanceLayoutConfig::from_viewport(1280.0, 800.0, 12.0, 44.0, 8.0);
        let shared = Rect::new(500.0, 300.0, 260.0, 180.0);
        let items = [
            AvoidanceItem::movable(1, AvoidanceLayerId::CHROME, 10, shared),
            AvoidanceItem::fixed(2, AvoidanceLayerId::POPUP, 100, shared),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        assert!(!sol.any_overlapped());
        assert_eq!(sol.rect_of(1), Some(shared));
        assert_eq!(sol.rect_of(2), Some(shared));
    }

    #[test]
    fn narrow_viewport_falls_back_to_minimum_overlap_without_hiding_items() {
        // 安全区仅 220x120，两个 200x100 刚性面板无法无重叠并存。
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 220.0, 120.0));
        let items = [
            AvoidanceItem::fixed(
                1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(0.0, 0.0, 200.0, 100.0),
            ),
            AvoidanceItem::movable(
                2,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(0.0, 0.0, 200.0, 100.0),
            ),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        assert_eq!(sol.items.len(), 2);
        let moved = sol.get(2).expect("second item preserved");
        assert!(moved.overlapped);
        assert_eq!(moved.placement_state, AvoidancePlacementState::Overlapped);
        assert!(moved.overlap_area > 0.0);
        assert!(moved.overlap_area < 20_000.0);
        assert!(fits_inside_safe_area(moved.resolved_rect, cfg.safe_area));
    }

    #[test]
    fn hidden_item_keeps_footprint_by_default_so_siblings_do_not_jump() {
        let cfg = AvoidanceLayoutConfig::from_viewport(1280.0, 800.0, 12.0, 44.0, 8.0);
        let obstacle = Rect::new(400.0, 720.0, 480.0, 60.0);
        let sibling = Rect::new(460.0, 730.0, 360.0, 52.0);

        let visible_sol = LayeredAvoidanceSolver::solve(
            &cfg,
            &[
                AvoidanceItem::fixed(1, AvoidanceLayerId::CHROME, 100, obstacle),
                AvoidanceItem::movable(2, AvoidanceLayerId::CHROME, 50, sibling),
            ],
        );

        let hidden_keep_sol = LayeredAvoidanceSolver::solve(
            &cfg,
            &[
                AvoidanceItem::fixed(1, AvoidanceLayerId::CHROME, 100, obstacle).with_hidden(true),
                AvoidanceItem::movable(2, AvoidanceLayerId::CHROME, 50, sibling),
            ],
        );

        assert_eq!(visible_sol.rect_of(2), hidden_keep_sol.rect_of(2));

        // 显式放弃隐藏态占位后，兄弟控件回到期望矩形。
        let hidden_release_sol = LayeredAvoidanceSolver::solve(
            &cfg,
            &[
                AvoidanceItem::fixed(1, AvoidanceLayerId::CHROME, 100, obstacle)
                    .with_hidden(true)
                    .with_keeps_footprint_when_hidden(false),
                AvoidanceItem::movable(2, AvoidanceLayerId::CHROME, 50, sibling),
            ],
        );
        assert_eq!(hidden_release_sol.rect_of(2), Some(sibling));
    }

    #[test]
    fn tier2_elastic_shrink_fits_within_remaining_slot_without_overlap() {
        // 安全区宽 300、高 200；底部固定条占高 70 + 8 gap，上方剩余高度 122。
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 300.0, 200.0));
        let items = [
            AvoidanceItem::fixed(
                1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(0.0, 130.0, 300.0, 70.0),
            ),
            AvoidanceItem::movable(
                2,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(20.0, 20.0, 260.0, 160.0),
            )
            .with_min_size(Vec2::new(260.0, 100.0))
            .with_shrink_axes(AvoidanceShrinkAxes::Vertical),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        assert!(!sol.any_overlapped());
        assert!(!sol.has_same_layer_overlap());
        let panel = sol.get(2).expect("shrunk panel present");
        assert_eq!(panel.placement_state, AvoidancePlacementState::Shrunk);
        assert!((panel.resolved_rect.width() - 260.0).abs() < 0.01);
        assert!(panel.resolved_rect.height() >= 100.0 - 0.01);
        assert!(panel.resolved_rect.height() <= 122.0 + 0.01);
        assert!(fits_inside_safe_area(panel.resolved_rect, cfg.safe_area));
    }

    #[test]
    fn tier3_degraded_variants_selected_in_order_when_shrink_cannot_fit() {
        // 安全区宽 260、高 160；固定障碍占右侧 160x160，左侧仅剩 92x160 可用空间。
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 260.0, 160.0));
        let items = [
            AvoidanceItem::fixed(
                1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(100.0, 0.0, 160.0, 160.0),
            ),
            AvoidanceItem::movable(
                2,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(80.0, 20.0, 180.0, 120.0),
            )
            .with_min_size(Vec2::new(140.0, 100.0))
            .with_shrink_axes(AvoidanceShrinkAxes::Both)
            .with_degraded_variants([
                Vec2::new(120.0, 100.0), // 第 0 档仍超宽（120 > 92）
                Vec2::new(84.0, 80.0),   // 第 1 档可无冲突放入左侧槽位
                Vec2::new(40.0, 40.0),   // 第 2 档不应触发（早停）
            ]),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        assert!(!sol.any_overlapped());
        assert!(!sol.has_same_layer_overlap());
        let panel = sol.get(2).expect("degraded panel present");
        assert_eq!(panel.placement_state, AvoidancePlacementState::Degraded(1));
        assert_eq!(panel.resolved_rect.size, Vec2::new(84.0, 80.0));
        assert!(fits_inside_safe_area(panel.resolved_rect, cfg.safe_area));
    }

    #[test]
    fn tier4_suspend_policy_marks_auto_suspended_and_releases_placed_space() {
        // 安全区仅能放下一个固定面板（200x100）与一个迷你按钮（40x40），放不下大面板。
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 260.0, 120.0));
        let items = [
            AvoidanceItem::fixed(
                1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(0.0, 0.0, 200.0, 120.0),
            ),
            // 中等优先级大面板无法放入，配置 Suspend 后自动挂起且不占 placed。
            AvoidanceItem::movable(
                2,
                AvoidanceLayerId::CHROME,
                60,
                Rect::new(0.0, 0.0, 180.0, 100.0),
            )
            .with_overflow_policy(OverflowPolicy::Suspend),
            // 更低优先级小控件可利用右侧剩余 52x120 空间无冲突落位。
            AvoidanceItem::movable(
                3,
                AvoidanceLayerId::CHROME,
                20,
                Rect::new(210.0, 10.0, 40.0, 40.0),
            ),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        assert!(sol.any_suspended());
        assert!(!sol.any_overlapped());
        assert!(!sol.has_same_layer_overlap());

        let suspended = sol.get(2).expect("suspended item recorded");
        assert_eq!(
            suspended.placement_state,
            AvoidancePlacementState::AutoSuspended
        );
        assert!(suspended.is_suspended());
        assert!(suspended.resolved_rect.is_empty());

        let small = sol.get(3).expect("small item placed cleanly");
        assert_eq!(small.placement_state, AvoidancePlacementState::Full);
        assert!(!small.overlapped);
    }

    #[test]
    fn same_priority_lru_evicts_least_recently_active_node_first() {
        // 安全区仅够放下一个 160x100 面板，两个同优先级节点按 last_active_seq 决胜。
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 200.0, 120.0));
        let items = [
            // 输入顺序靠前但 last_active_seq 较旧（LRU）
            AvoidanceItem::movable(
                10,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(10.0, 10.0, 160.0, 100.0),
            )
            .with_last_active_seq(1)
            .with_overflow_policy(OverflowPolicy::Suspend),
            // 输入顺序靠后但最近刚交互（last_active_seq 更大）
            AvoidanceItem::movable(
                20,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(10.0, 10.0, 160.0, 100.0),
            )
            .with_last_active_seq(99)
            .with_overflow_policy(OverflowPolicy::Suspend),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        let older = sol.get(10).expect("older item present");
        let newer = sol.get(20).expect("newer item present");
        assert_eq!(newer.placement_state, AvoidancePlacementState::Full);
        assert_eq!(
            older.placement_state,
            AvoidancePlacementState::AutoSuspended
        );
    }

    #[test]
    fn unidirectional_exclusion_zone_displaces_popup_without_mutating_other_layers() {
        let bottom_dock = Rect::new(300.0, 720.0, 680.0, 68.0);
        let cfg = AvoidanceLayoutConfig::from_viewport(1280.0, 800.0, 12.0, 44.0, 8.0)
            .with_exclusion_zones([ExclusionZone::new(bottom_dock)]);

        let items = [AvoidanceItem::movable(
            7,
            AvoidanceLayerId::POPUP,
            50,
            Rect::new(880.0, 500.0, 380.0, 280.0),
        )
        .with_min_size(Vec2::new(380.0, 180.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Vertical)];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        let popup = sol.get(7).expect("popup solved");
        assert!(!popup.overlapped);
        assert_eq!(overlap_area(popup.resolved_rect, bottom_dock), 0.0);
        assert!(popup.resolved_rect.max().y <= bottom_dock.origin.y - 8.0 + 0.01);
        // 排除区本身不会作为节点出现在结果中。
        assert_eq!(sol.items.len(), 1);
    }

    #[test]
    fn safe_insets_shrink_safe_area_across_all_layers() {
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 1280.0, 800.0))
            .with_safe_insets(44.0, 12.0, 72.0, 12.0);
        assert_eq!(cfg.safe_area, Rect::new(12.0, 44.0, 1256.0, 684.0));
    }

    #[test]
    fn rect_animator_interpolates_origin_and_size_and_supports_snap_modes() {
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 300.0, 200.0));
        let desired = Rect::new(20.0, 20.0, 260.0, 160.0);

        let full_sol = LayeredAvoidanceSolver::solve(
            &cfg,
            &[
                AvoidanceItem::movable(2, AvoidanceLayerId::CHROME, 50, desired)
                    .with_min_size(Vec2::new(260.0, 100.0))
                    .with_shrink_axes(AvoidanceShrinkAxes::Vertical),
            ],
        );
        let shrunk_sol = LayeredAvoidanceSolver::solve(
            &cfg,
            &[
                AvoidanceItem::fixed(
                    1,
                    AvoidanceLayerId::CHROME,
                    100,
                    Rect::new(0.0, 130.0, 300.0, 70.0),
                ),
                AvoidanceItem::movable(2, AvoidanceLayerId::CHROME, 50, desired)
                    .with_min_size(Vec2::new(260.0, 100.0))
                    .with_shrink_axes(AvoidanceShrinkAxes::Vertical),
            ],
        );

        let mut anim = AvoidanceRectAnimator::default();
        // 初始帧直接落定完整矩形。
        assert!(!anim.step(&full_sol, 0.016, false, false));
        assert_eq!(anim.rect_of(2), Some(desired));

        // 障碍物出现后触发位移与高度压缩，中间帧同时插值 origin 与 size。
        let still_animating = anim.step(&shrunk_sol, 0.016, false, false);
        assert!(still_animating);
        let mid = anim.rect_of(2).expect("animated rect present");
        let target = shrunk_sol.rect_of(2).expect("target rect present");
        assert!(mid.height() < desired.height() && mid.height() > target.height());
        assert!(mid.origin.y < desired.origin.y && mid.origin.y > target.origin.y);

        // snap_immediately 瞬切至目标矩形。
        assert!(!anim.step(&shrunk_sol, 0.016, false, true));
        assert_eq!(anim.rect_of(2), Some(target));

        // reduced_motion 同样瞬切恢复。
        assert!(!anim.step(&full_sol, 0.016, true, false));
        assert_eq!(anim.rect_of(2), Some(desired));
    }

    #[test]
    fn axis_separated_detour_and_slide_helpers_respect_obstacles_and_safe_area() {
        let safe = Rect::new(12.0, 12.0, 800.0, 600.0);
        let obstacle = Rect::new(200.0, 200.0, 120.0, 80.0);
        let panel = Rect::new(100.0, 210.0, 80.0, 60.0);

        // 向右拖动穿过障碍物，应沿垂直切线绕行且无重叠。
        let detoured =
            axis_separated_detour_move(panel, Vec2::new(120.0, 0.0), safe, 8.0, &[obstacle]);
        assert!(fits_inside_safe_area(detoured, safe));
        assert_eq!(overlap_area(detoured, obstacle), 0.0);
        assert!(detoured.origin.x > panel.origin.x);

        // 贴边约束移动：X 轴撞击障碍物时保持原 X，Y 轴继续滑动。
        let slid = axis_separated_slide_move(
            Vec2::new(210.0, 320.0),
            Vec2::new(100.0, 210.0),
            Vec2::new(80.0, 60.0),
            safe,
            &[obstacle],
        );
        assert!((slid.x - 100.0).abs() < 0.01);
        assert!((slid.y - 320.0).abs() < 0.01);
    }
}

#[cfg(test)]
mod floating_panel_tests {
    use super::{
        AvoidanceDirection, AvoidanceLayerId, AvoidanceLayoutConfig, DrawerExpandSide, EdgeAnchor,
        EdgeAnchoredOffset, FloatingRailDrawerLayout, LayeredAvoidanceSolver,
        build_draggable_avoidance_item,
    };
    use unbound_math::{Rect, RectAnchor, Vec2};

    #[test]
    fn edge_anchored_offset_snaps_within_threshold_and_survives_resize() {
        let vp1 = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let size = Vec2::new(260.0, 44.0);
        // 拖至右下角距安全边仅 4dp，应磁吸到 BottomRight (0, 0)
        let dropped = Rect::new(
            1280.0 - 12.0 - 260.0 - 4.0,
            720.0 - 12.0 - 44.0 - 3.0,
            260.0,
            44.0,
        );
        let anchored = EdgeAnchoredOffset::from_rect(dropped, vp1, 12.0, 8.0);
        assert_eq!(anchored.anchor, EdgeAnchor::BottomRight);
        assert_eq!(anchored.offset_x, 0.0);
        assert_eq!(anchored.offset_y, 0.0);

        // 窗口放大到 1920x1080 后，浮岛应仍紧贴右下角安全边距
        let vp2 = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let resolved = anchored.resolve_rect(vp2, size, 12.0);
        assert!((resolved.origin.x - (1920.0 - 12.0 - 260.0)).abs() < 0.01);
        assert!((resolved.origin.y - (1080.0 - 12.0 - 44.0)).abs() < 0.01);
    }

    #[test]
    fn rail_drawer_auto_flips_expansion_side_by_viewport_half() {
        let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let left_rail = Rect::new(12.0, 72.0, 44.0, 320.0);
        let left_geo = FloatingRailDrawerLayout::resolve(
            left_rail,
            true,
            Vec2::new(260.0, 480.0),
            vp,
            12.0,
            8.0,
        );
        assert_eq!(left_geo.expand_side, DrawerExpandSide::Right);
        assert!(left_geo.drawer_rect.origin.x > left_geo.rail_rect.origin.x);

        let right_rail = Rect::new(1280.0 - 12.0 - 44.0, 72.0, 44.0, 320.0);
        let right_geo = FloatingRailDrawerLayout::resolve(
            right_rail,
            true,
            Vec2::new(260.0, 480.0),
            vp,
            12.0,
            8.0,
        );
        assert_eq!(right_geo.expand_side, DrawerExpandSide::Left);
        assert!(right_geo.drawer_rect.origin.x < right_geo.rail_rect.origin.x);
    }

    #[test]
    fn dragging_island_temporarily_outranks_and_displaces_sibling_in_avoidance_solver() {
        let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let cfg = AvoidanceLayoutConfig::from_viewport(vp.size.x, vp.size.y, 12.0, 12.0, 8.0);

        let sibling_rect = Rect::new(12.0, 660.0, 220.0, 44.0);
        // 低基础优先级浮岛正在被拖动并压到原本高优先级兄弟上
        let dragged = build_draggable_avoidance_item(
            2,
            AvoidanceLayerId::CHROME,
            10,
            true,
            Rect::new(20.0, 660.0, 200.0, 44.0),
            [
                AvoidanceDirection::Up,
                AvoidanceDirection::Right,
                AvoidanceDirection::Left,
                AvoidanceDirection::Down,
            ],
        );
        let sibling = build_draggable_avoidance_item(
            1,
            AvoidanceLayerId::CHROME,
            100,
            false,
            sibling_rect,
            [
                AvoidanceDirection::Up,
                AvoidanceDirection::Right,
                AvoidanceDirection::Left,
                AvoidanceDirection::Down,
            ],
        );

        let solution = LayeredAvoidanceSolver::solve(&cfg, &[sibling, dragged]);
        let solved_dragged = solution.get(2).expect("dragged solved");
        let solved_sibling = solution.get(1).expect("sibling solved");

        assert!(!solved_dragged.displaced);
        assert!(solved_sibling.displaced);
        assert!(!solved_sibling.overlapped);
    }

    #[test]
    fn edge_anchor_converts_losslessly_to_rect_anchor() {
        let pairs = [
            (EdgeAnchor::TopLeft, RectAnchor::TopLeft),
            (EdgeAnchor::TopCenter, RectAnchor::TopCenter),
            (EdgeAnchor::TopRight, RectAnchor::TopRight),
            (EdgeAnchor::CenterLeft, RectAnchor::CenterLeft),
            (EdgeAnchor::CenterRight, RectAnchor::CenterRight),
            (EdgeAnchor::BottomLeft, RectAnchor::BottomLeft),
            (EdgeAnchor::BottomCenter, RectAnchor::BottomCenter),
            (EdgeAnchor::BottomRight, RectAnchor::BottomRight),
        ];
        for (edge, expected) in pairs {
            assert_eq!(RectAnchor::from(edge), expected);
        }
    }
}
