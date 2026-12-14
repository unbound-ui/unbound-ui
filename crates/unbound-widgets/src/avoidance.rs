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

use unbound_anim::{MotionCategory, MotionPolicy};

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
    /// 固定硬障碍物：始终最先落位，不被拖拽中节点或可移动节点推走，仅收敛在安全区内。
    Fixed,
    /// 拖拽中节点：严格受同层 `Fixed` 硬障碍与 `ExclusionZone` 及安全区约束，
    /// 同时优先于同层所有 `Movable` 兄弟落位以实时推开让位。
    Dragging,
    /// 可移动节点：遇到同层硬障碍、拖拽中节点或更高优先级已落位节点时按四级退让阶梯自动避让。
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

    /// 创建拖拽中节点：严格受同层 `Fixed` 硬障碍与 `ExclusionZone` 约束，
    /// 同时高优落位以推开同层 `Movable` 兄弟节点。
    #[must_use]
    pub const fn dragging(id: u64, layer: AvoidanceLayerId, desired_rect: Rect) -> Self {
        Self {
            id,
            layer,
            priority: DRAGGING_AVOIDANCE_PRIORITY,
            role: AvoidanceRole::Dragging,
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
            // 同层内按角色分级（Fixed > Dragging > Movable）、优先级降序、最近活跃序号（LRU）降序、输入顺序保序稳定排序。
            // 这确保拖拽中节点始终在所有 Fixed 硬障碍之后落位（受硬障碍约束），同时在所有 Movable 兄弟之前落位（可推开兄弟）。
            indices.sort_by(|&a, &b| {
                let ia = &items[a];
                let ib = &items[b];
                role_rank(ib.role)
                    .cmp(&role_rank(ia.role))
                    .then_with(|| ib.priority.cmp(&ia.priority))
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
                    AvoidanceRole::Dragging | AvoidanceRole::Movable => {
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

    /// 使用最新求解结果按 `MotionCategory::Movement` 步进平滑矩形，返回是否仍有未收敛动画需要继续重绘。
    ///
    /// 当 `Movement` 分类瞬切或 `snap_immediately` 为 `true` 时直接瞬切至目标矩形并返回 `false`。
    pub fn step(
        &mut self,
        solution: &AvoidanceSolution,
        dt_sec: f32,
        policy: MotionPolicy,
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

        let snap = snap_immediately
            || policy.should_snap_for(MotionCategory::Movement, false)
            || dt <= 0.0;
        let eff_dt = policy.effective_dt_for(MotionCategory::Movement, dt);
        let alpha = if snap {
            1.0
        } else if eff_dt <= 0.0 {
            0.0
        } else {
            1.0 - (-eff_dt * self.speed).exp()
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
        let _ = self.step(solution, 0.0, MotionPolicy::normal(), true);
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

/// 拖拽期遭遇硬障碍物时的碰撞约束策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DragBarrierPolicy {
    /// 默认硬阻挡贴边滑移：严禁穿越硬障碍物，撞击后沿障碍物外扩 `gap` 边界严格贴边滑移。
    #[default]
    HardSlide,
    /// 预留策略：在贴边滑移基础上允许满足条件时跨越障碍物（当前默认关闭，行为与 [`Self::HardSlide`] 一致）。
    SlideOrJumpOver,
}

/// 单帧拖拽硬阻挡约束求解结果。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DragConstraintResult {
    /// 经安全区与硬障碍约束后的合法矩形（逻辑像素）。
    pub rect: Rect,
    /// 本帧 X 轴方向是否被硬障碍或安全区阻挡（未能完全抵达期望 X 坐标）。
    pub blocked_x: bool,
    /// 本帧 Y 轴方向是否被硬障碍或安全区阻挡（未能完全抵达期望 Y 坐标）。
    pub blocked_y: bool,
    /// 起手 `prev_valid` 本身已处于重叠或越界状态，首帧是否执行了最小位移投影脱困。
    pub escaped_initial_overlap: bool,
}

/// 连续扫掠拖拽硬阻挡约束求解（无状态纯几何原语，热路径零堆分配）。
///
/// 交互与几何契约：
/// - 基于锚定起点的虚拟期望坐标 `desired_origin`（而非帧间增量累加）求解，
///   指针深入障碍区后再回拉脱离阻挡区间时可零漂移恢复跟随；
/// - 障碍物按 `gap` 外扩，与 [`LayeredAvoidanceSolver`] 间距口径严格一致，贴边松手零回弹；
/// - 采用连续 Swept AABB（Minkowski 空间射线投射）沿轴与斜向贴边滑移，消除高速穿模与提前悬空卡死；
/// - 若起手 `prev_valid` 已与硬障碍重叠或越出 `safe_area`，首帧先执行最小位移投影脱困至最近合法位。
#[must_use]
pub fn solve_drag_constraint(
    prev_valid: Rect,
    desired_origin: Vec2,
    safe_area: Rect,
    gap: f32,
    hard_obstacles: &[Rect],
    policy: DragBarrierPolicy,
) -> DragConstraintResult {
    // 预留策略位：当前 SlideOrJumpOver 默认关闭，与 HardSlide 保持一致。
    let _ = policy;

    let safe = sanitize_safe_area(safe_area);
    let g = sanitize_non_negative(gap);
    let w = sanitize_non_negative(prev_valid.width()).min(safe.width());
    let h = sanitize_non_negative(prev_valid.height()).min(safe.height());
    let size = Vec2::new(w, h);

    let min_x = safe.origin.x;
    let max_x = (safe.max().x - w).max(min_x);
    let min_y = safe.origin.y;
    let max_y = (safe.max().y - h).max(min_y);

    let raw_start_x = fp_sanitize_finite(prev_valid.origin.x);
    let raw_start_y = fp_sanitize_finite(prev_valid.origin.y);
    let raw_start = Rect::new(raw_start_x, raw_start_y, w, h);

    let raw_desired_x = fp_sanitize_finite(desired_origin.x);
    let raw_desired_y = fp_sanitize_finite(desired_origin.y);
    let target = Vec2::new(
        raw_desired_x.clamp(min_x, max_x),
        raw_desired_y.clamp(min_y, max_y),
    );

    if w <= 0.0 || h <= 0.0 {
        let rect = Rect::new(target.x, target.y, w, h);
        return DragConstraintResult {
            rect,
            blocked_x: (target.x - raw_desired_x).abs() > 1e-3,
            blocked_y: (target.y - raw_desired_y).abs() > 1e-3,
            escaped_initial_overlap: !fits_inside_safe_area(raw_start, safe),
        };
    }

    // 第 1 步：检测起手是否越界或已与硬障碍重叠；若存在冲突则执行最小位移投影脱困。
    let sweep_ctx = SweepContext {
        size,
        min_bound: Vec2::new(min_x, min_y),
        max_bound: Vec2::new(max_x, max_y),
        gap: g,
        obstacles: hard_obstacles,
    };
    let start_in_safe = fits_inside_safe_area(raw_start, safe);
    let start_conflicts = conflicts_any_obstacle_with_gap(raw_start, g, hard_obstacles);
    let (mut cur, escaped_initial_overlap) = if start_in_safe && !start_conflicts {
        (
            Vec2::new(
                raw_start_x.clamp(min_x, max_x),
                raw_start_y.clamp(min_y, max_y),
            ),
            false,
        )
    } else {
        let escaped = escape_initial_overlap(
            Vec2::new(
                raw_start_x.clamp(min_x, max_x),
                raw_start_y.clamp(min_y, max_y),
            ),
            sweep_ctx,
        );
        (escaped, true)
    };

    // 若安全区已被硬障碍完全覆盖且脱困后仍无法无冲突，则停留在最小重叠脱困位。
    if !conflicts_any_obstacle_with_gap(Rect::new(cur.x, cur.y, w, h), g, hard_obstacles) {
        // 第 2 步：连续 Swept AABB + 严格贴边滑移，零堆分配迭代收敛。
        const MAX_SWEEP_ITERS: usize = 16;
        for _ in 0..MAX_SWEEP_ITERS {
            let rem = target - cur;
            if rem.x.abs() <= 1e-4 && rem.y.abs() <= 1e-4 {
                break;
            }
            let iter_start = cur;
            let hit = sweep_segment(cur, rem, sweep_ctx);
            match hit.axis {
                SweepHitAxis::None => {
                    let cand =
                        Vec2::new(target.x.clamp(min_x, max_x), target.y.clamp(min_y, max_y));
                    if !conflicts_any_obstacle_with_gap(
                        Rect::new(cand.x, cand.y, w, h),
                        g,
                        hard_obstacles,
                    ) {
                        cur = cand;
                    } else {
                        // 极端数值边界兜底：拆分为单轴连续扫掠。
                        cur = try_axis_sweep_slide(
                            cur,
                            target,
                            sweep_ctx,
                            rem.x.abs() >= rem.y.abs(),
                        );
                    }
                    break;
                }
                SweepHitAxis::X => {
                    let hit_x = hit
                        .snapped_x
                        .unwrap_or(cur.x + rem.x * hit.t)
                        .clamp(min_x, max_x);
                    let hit_y = (cur.y + rem.y * hit.t).clamp(min_y, max_y);
                    if !conflicts_any_obstacle_with_gap(
                        Rect::new(hit_x, hit_y, w, h),
                        g,
                        hard_obstacles,
                    ) {
                        cur = Vec2::new(hit_x, hit_y);
                    }
                    // X 轴受阻后沿 Y 轴贴边滑移。
                    cur = sweep_1d_y(cur, target.y, sweep_ctx);
                }
                SweepHitAxis::Y => {
                    let hit_x = (cur.x + rem.x * hit.t).clamp(min_x, max_x);
                    let hit_y = hit
                        .snapped_y
                        .unwrap_or(cur.y + rem.y * hit.t)
                        .clamp(min_y, max_y);
                    if !conflicts_any_obstacle_with_gap(
                        Rect::new(hit_x, hit_y, w, h),
                        g,
                        hard_obstacles,
                    ) {
                        cur = Vec2::new(hit_x, hit_y);
                    }
                    // Y 轴受阻后沿 X 轴贴边滑移。
                    cur = sweep_1d_x(cur, target.x, sweep_ctx);
                }
                SweepHitAxis::Both => {
                    let hit_x = hit
                        .snapped_x
                        .unwrap_or(cur.x + rem.x * hit.t)
                        .clamp(min_x, max_x);
                    let hit_y = hit
                        .snapped_y
                        .unwrap_or(cur.y + rem.y * hit.t)
                        .clamp(min_y, max_y);
                    if !conflicts_any_obstacle_with_gap(
                        Rect::new(hit_x, hit_y, w, h),
                        g,
                        hard_obstacles,
                    ) {
                        cur = Vec2::new(hit_x, hit_y);
                    }
                    // 拐角同时受阻：优先沿剩余分量更大的轴尝试贴边滑移。
                    cur = try_axis_sweep_slide(cur, target, sweep_ctx, rem.x.abs() >= rem.y.abs());
                }
            }

            if (cur - iter_start).length_squared() <= 1e-8 {
                break;
            }
        }
    }

    let final_rect = Rect::new(cur.x, cur.y, w, h);
    DragConstraintResult {
        rect: final_rect,
        blocked_x: (final_rect.origin.x - raw_desired_x).abs() > 1e-3,
        blocked_y: (final_rect.origin.y - raw_desired_y).abs() > 1e-3,
        escaped_initial_overlap,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SweepHitAxis {
    None,
    X,
    Y,
    Both,
}

#[derive(Copy, Clone, Debug)]
struct SweepHit {
    t: f32,
    axis: SweepHitAxis,
    snapped_x: Option<f32>,
    snapped_y: Option<f32>,
}

#[inline]
fn f32_step_down(v: f32) -> f32 {
    if !v.is_finite() {
        return v;
    }
    let bits = v.to_bits();
    if v == 0.0 {
        f32::from_bits(0x8000_0001)
    } else if v > 0.0 {
        f32::from_bits(bits - 1)
    } else {
        f32::from_bits(bits + 1)
    }
}

/// 连续扫掠与脱困共享只读上下文（避免多层辅助函数传递过长参数列表）。
#[derive(Copy, Clone)]
struct SweepContext<'a> {
    size: Vec2,
    min_bound: Vec2,
    max_bound: Vec2,
    gap: f32,
    obstacles: &'a [Rect],
}

#[inline]
fn snap_left_of(obs_min: f32, size: f32, gap: f32) -> f32 {
    let mut v = (f64::from(obs_min) - f64::from(size) - f64::from(gap)) as f32;
    if !v.is_finite() {
        return v;
    }
    if v + size + gap > obs_min {
        let scale = obs_min.abs().max(size).max(gap).max(1.0);
        for _ in 0..8 {
            if v + size + gap <= obs_min {
                break;
            }
            v = f32_step_down(v).min(v - scale * f32::EPSILON);
        }
    }
    v
}

#[inline]
fn snap_right_of(obs_max: f32, gap: f32) -> f32 {
    obs_max + gap
}

#[inline]
fn conflicts_any_obstacle_with_gap(rect: Rect, gap: f32, obstacles: &[Rect]) -> bool {
    obstacles
        .iter()
        .filter(|o| o.is_finite() && !o.is_empty())
        .any(|&o| conflicts_with_gap(rect, o, gap))
}

#[inline]
fn overlap_area_with_gap(a: Rect, b: Rect, gap: f32) -> f32 {
    if !conflicts_with_gap(a, b, gap) {
        return 0.0;
    }
    let expanded_b = Rect::new(
        b.origin.x - gap,
        b.origin.y - gap,
        b.size.x + gap * 2.0,
        b.size.y + gap * 2.0,
    );
    overlap_area(a, expanded_b)
}

#[inline]
fn total_overlap_area_with_gap_slice(rect: Rect, gap: f32, obstacles: &[Rect]) -> f32 {
    obstacles
        .iter()
        .filter(|o| o.is_finite() && !o.is_empty())
        .map(|&o| overlap_area_with_gap(rect, o, gap))
        .sum()
}

fn sweep_segment(start: Vec2, delta: Vec2, ctx: SweepContext<'_>) -> SweepHit {
    let mut best = SweepHit {
        t: 1.0,
        axis: SweepHitAxis::None,
        snapped_x: None,
        snapped_y: None,
    };
    const TIE_EPS: f32 = 1e-5;

    for &obs in ctx.obstacles {
        if !obs.is_finite() || obs.is_empty() {
            continue;
        }
        let fx0 = snap_left_of(obs.origin.x, ctx.size.x, ctx.gap);
        let fx1 = snap_right_of(obs.max().x, ctx.gap);
        let fy0 = snap_left_of(obs.origin.y, ctx.size.y, ctx.gap);
        let fy1 = snap_right_of(obs.max().y, ctx.gap);

        let (tx_enter, tx_exit, cand_snap_x) = if delta.x > 0.0 {
            if start.x >= fx1 {
                continue;
            }
            (
                (fx0 - start.x) / delta.x,
                (fx1 - start.x) / delta.x,
                Some(fx0),
            )
        } else if delta.x < 0.0 {
            if start.x <= fx0 {
                continue;
            }
            (
                (fx1 - start.x) / delta.x,
                (fx0 - start.x) / delta.x,
                Some(fx1),
            )
        } else {
            if start.x <= fx0 || start.x >= fx1 {
                continue;
            }
            (f32::NEG_INFINITY, f32::INFINITY, None)
        };

        let (ty_enter, ty_exit, cand_snap_y) = if delta.y > 0.0 {
            if start.y >= fy1 {
                continue;
            }
            (
                (fy0 - start.y) / delta.y,
                (fy1 - start.y) / delta.y,
                Some(fy0),
            )
        } else if delta.y < 0.0 {
            if start.y <= fy0 {
                continue;
            }
            (
                (fy1 - start.y) / delta.y,
                (fy0 - start.y) / delta.y,
                Some(fy1),
            )
        } else {
            if start.y <= fy0 || start.y >= fy1 {
                continue;
            }
            (f32::NEG_INFINITY, f32::INFINITY, None)
        };

        let t_enter = tx_enter.max(ty_enter);
        let t_exit = tx_exit.min(ty_exit);

        // 必须真正进入开区间 (fx0, fx1) x (fy0, fy1) 且发生在 [0, 1) 范围内。
        if t_exit <= t_enter + 1e-6 || t_exit <= 0.0 || t_enter >= 1.0 {
            continue;
        }
        let clamped_t = t_enter.max(0.0);
        let axis = if (tx_enter - ty_enter).abs() <= TIE_EPS {
            SweepHitAxis::Both
        } else if tx_enter > ty_enter {
            SweepHitAxis::X
        } else {
            SweepHitAxis::Y
        };

        if clamped_t < best.t - TIE_EPS {
            best = SweepHit {
                t: clamped_t,
                axis,
                snapped_x: if matches!(axis, SweepHitAxis::X | SweepHitAxis::Both) {
                    cand_snap_x
                } else {
                    None
                },
                snapped_y: if matches!(axis, SweepHitAxis::Y | SweepHitAxis::Both) {
                    cand_snap_y
                } else {
                    None
                },
            };
        } else if (clamped_t - best.t).abs() <= TIE_EPS {
            let merged_axis = match (best.axis, axis) {
                (SweepHitAxis::None, a) | (a, SweepHitAxis::None) => a,
                (SweepHitAxis::X, SweepHitAxis::X) => SweepHitAxis::X,
                (SweepHitAxis::Y, SweepHitAxis::Y) => SweepHitAxis::Y,
                _ => SweepHitAxis::Both,
            };
            let merged_x = if matches!(axis, SweepHitAxis::X | SweepHitAxis::Both) {
                merge_restrictive_snap(best.snapped_x, cand_snap_x, delta.x)
            } else {
                best.snapped_x
            };
            let merged_y = if matches!(axis, SweepHitAxis::Y | SweepHitAxis::Both) {
                merge_restrictive_snap(best.snapped_y, cand_snap_y, delta.y)
            } else {
                best.snapped_y
            };
            best = SweepHit {
                t: best.t.min(clamped_t),
                axis: merged_axis,
                snapped_x: merged_x,
                snapped_y: merged_y,
            };
        }
    }

    best
}

#[inline]
fn merge_restrictive_snap(a: Option<f32>, b: Option<f32>, delta: f32) -> Option<f32> {
    match (a, b) {
        (Some(va), Some(vb)) => {
            if delta >= 0.0 {
                Some(va.min(vb))
            } else {
                Some(va.max(vb))
            }
        }
        (Some(v), None) | (None, Some(v)) => Some(v),
        (None, None) => None,
    }
}

fn sweep_1d_x(cur: Vec2, target_x: f32, ctx: SweepContext<'_>) -> Vec2 {
    let dx = target_x - cur.x;
    if dx.abs() <= 1e-4 {
        return cur;
    }
    let hit = sweep_segment(cur, Vec2::new(dx, 0.0), ctx);
    let next_x = match hit.axis {
        SweepHitAxis::None => target_x,
        _ => hit.snapped_x.unwrap_or(cur.x + dx * hit.t),
    }
    .clamp(ctx.min_bound.x, ctx.max_bound.x);
    let cand = Rect::new(next_x, cur.y, ctx.size.x, ctx.size.y);
    if !conflicts_any_obstacle_with_gap(cand, ctx.gap, ctx.obstacles) {
        Vec2::new(next_x, cur.y)
    } else {
        cur
    }
}

fn sweep_1d_y(cur: Vec2, target_y: f32, ctx: SweepContext<'_>) -> Vec2 {
    let dy = target_y - cur.y;
    if dy.abs() <= 1e-4 {
        return cur;
    }
    let hit = sweep_segment(cur, Vec2::new(0.0, dy), ctx);
    let next_y = match hit.axis {
        SweepHitAxis::None => target_y,
        _ => hit.snapped_y.unwrap_or(cur.y + dy * hit.t),
    }
    .clamp(ctx.min_bound.y, ctx.max_bound.y);
    let cand = Rect::new(cur.x, next_y, ctx.size.x, ctx.size.y);
    if !conflicts_any_obstacle_with_gap(cand, ctx.gap, ctx.obstacles) {
        Vec2::new(cur.x, next_y)
    } else {
        cur
    }
}

fn try_axis_sweep_slide(cur: Vec2, target: Vec2, ctx: SweepContext<'_>, x_first: bool) -> Vec2 {
    if x_first {
        let after_x = sweep_1d_x(cur, target.x, ctx);
        if (after_x - cur).length_squared() > 1e-8 {
            return after_x;
        }
        sweep_1d_y(cur, target.y, ctx)
    } else {
        let after_y = sweep_1d_y(cur, target.y, ctx);
        if (after_y - cur).length_squared() > 1e-8 {
            return after_y;
        }
        sweep_1d_x(cur, target.x, ctx)
    }
}

/// 初始重叠最小位移投影脱困（零堆分配）：优先寻找安全区内距离 `p0` 最近的无冲突合法位，
/// 若整个安全区均无法无冲突容纳，则回退至最小外扩重叠面积位置。
fn escape_initial_overlap(p0: Vec2, ctx: SweepContext<'_>) -> Vec2 {
    let SweepContext {
        size,
        min_bound,
        max_bound,
        gap,
        obstacles,
    } = ctx;
    if !conflicts_any_obstacle_with_gap(Rect::new(p0.x, p0.y, size.x, size.y), gap, obstacles) {
        return p0;
    }

    let mut best_clean: Option<(Vec2, f32)> = None;
    let mut best_fallback: (Vec2, f32, f32) = (
        p0,
        total_overlap_area_with_gap_slice(Rect::new(p0.x, p0.y, size.x, size.y), gap, obstacles),
        0.0,
    );

    let consider = |raw_x: f32,
                    raw_y: f32,
                    best_clean: &mut Option<(Vec2, f32)>,
                    best_fallback: &mut (Vec2, f32, f32)| {
        let x = raw_x.clamp(min_bound.x, max_bound.x);
        let y = raw_y.clamp(min_bound.y, max_bound.y);
        let cand = Rect::new(x, y, size.x, size.y);
        let dx = x - p0.x;
        let dy = y - p0.y;
        let dist_sq = dx * dx + dy * dy;
        if !conflicts_any_obstacle_with_gap(cand, gap, obstacles) {
            let better = match *best_clean {
                None => true,
                Some((_, best_d)) => dist_sq < best_d - 1e-4,
            };
            if better {
                *best_clean = Some((Vec2::new(x, y), dist_sq));
            }
        } else if best_clean.is_none() {
            let ov = total_overlap_area_with_gap_slice(cand, gap, obstacles);
            let better = ov < best_fallback.1 - 1e-2
                || ((ov - best_fallback.1).abs() <= 1e-2 && dist_sq < best_fallback.2 - 1e-4);
            if better {
                *best_fallback = (Vec2::new(x, y), ov, dist_sq);
            }
        }
    };

    // 1. 安全区四角与正交投影。
    for (cx, cy) in [
        (min_bound.x, p0.y),
        (max_bound.x, p0.y),
        (p0.x, min_bound.y),
        (p0.x, max_bound.y),
        (min_bound.x, min_bound.y),
        (min_bound.x, max_bound.y),
        (max_bound.x, min_bound.y),
        (max_bound.x, max_bound.y),
    ] {
        consider(cx, cy, &mut best_clean, &mut best_fallback);
    }

    // 2. 单障碍四边正交投影、四角以及与安全区边界的交点。
    for &obs in obstacles {
        if !obs.is_finite() || obs.is_empty() {
            continue;
        }
        let fx0 = snap_left_of(obs.origin.x, size.x, gap);
        let fx1 = snap_right_of(obs.max().x, gap);
        let fy0 = snap_left_of(obs.origin.y, size.y, gap);
        let fy1 = snap_right_of(obs.max().y, gap);

        for (cx, cy) in [
            (fx0, p0.y),
            (fx1, p0.y),
            (p0.x, fy0),
            (p0.x, fy1),
            (fx0, fy0),
            (fx0, fy1),
            (fx1, fy0),
            (fx1, fy1),
            (fx0, min_bound.y),
            (fx0, max_bound.y),
            (fx1, min_bound.y),
            (fx1, max_bound.y),
            (min_bound.x, fy0),
            (max_bound.x, fy0),
            (min_bound.x, fy1),
            (max_bound.x, fy1),
        ] {
            consider(cx, cy, &mut best_clean, &mut best_fallback);
        }
    }

    // 3. 若单障碍投影未能脱困（如嵌套/相交双障碍内角），补充双障碍 2D 交点候选。
    if best_clean.is_none() {
        for &obs_a in obstacles {
            if !obs_a.is_finite() || obs_a.is_empty() {
                continue;
            }
            let ax0 = snap_left_of(obs_a.origin.x, size.x, gap);
            let ax1 = snap_right_of(obs_a.max().x, gap);
            for &obs_b in obstacles {
                if !obs_b.is_finite() || obs_b.is_empty() {
                    continue;
                }
                let by0 = snap_left_of(obs_b.origin.y, size.y, gap);
                let by1 = snap_right_of(obs_b.max().y, gap);
                for (cx, cy) in [(ax0, by0), (ax0, by1), (ax1, by0), (ax1, by1)] {
                    consider(cx, cy, &mut best_clean, &mut best_fallback);
                }
            }
        }
    }

    best_clean.map_or(best_fallback.0, |(pt, _)| pt)
}

const fn role_rank(role: AvoidanceRole) -> u8 {
    match role {
        AvoidanceRole::Fixed => 2,
        AvoidanceRole::Dragging => 1,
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
    // 即使未配置 min_size，超大 Fixed 项也必须收敛至 safe_area 边界内。
    w = w.min(safe.width());
    h = h.min(safe.height());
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
        AvoidanceDirection::Up => {
            Rect::new(rect.origin.x, snap_left_of(obstacle.origin.y, h, gap), w, h)
        }
        AvoidanceDirection::Down => {
            Rect::new(rect.origin.x, snap_right_of(obstacle.max().y, gap), w, h)
        }
        AvoidanceDirection::Left => {
            Rect::new(snap_left_of(obstacle.origin.x, w, gap), rect.origin.y, w, h)
        }
        AvoidanceDirection::Right => {
            Rect::new(snap_right_of(obstacle.max().x, gap), rect.origin.y, w, h)
        }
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
    let max_steps = placed.len().max(1);
    for _ in 0..max_steps {
        let mut furthest: Option<Rect> = None;
        for &(obs, obs_gap) in placed {
            let eff_gap = gap.max(obs_gap);
            if !conflicts_with_gap(cur, obs, eff_gap) {
                continue;
            }
            let pushed = push_in_direction(cur, obs, eff_gap, dir);
            let replaces = match furthest {
                None => true,
                Some(prev) => match dir {
                    AvoidanceDirection::Up => pushed.origin.y < prev.origin.y,
                    AvoidanceDirection::Down => pushed.origin.y > prev.origin.y,
                    AvoidanceDirection::Left => pushed.origin.x < prev.origin.x,
                    AvoidanceDirection::Right => pushed.origin.x > prev.origin.x,
                },
            };
            if replaces {
                furthest = Some(pushed);
            }
        }
        let Some(next) = furthest else {
            break;
        };
        let advanced = match dir {
            AvoidanceDirection::Up => next.origin.y < cur.origin.y - 1e-4,
            AvoidanceDirection::Down => next.origin.y > cur.origin.y + 1e-4,
            AvoidanceDirection::Left => next.origin.x < cur.origin.x - 1e-4,
            AvoidanceDirection::Right => next.origin.x > cur.origin.x + 1e-4,
        };
        if !advanced {
            break;
        }
        cur = next;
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

    // 补齐双障碍 2D 交点候选 (obs_a.edge_x, obs_b.edge_y) 以及障碍边缘与安全区边界交点，
    // 解决双障碍分别阻挡 X 与 Y 轴时单轴推挤漏掉无冲突斜向空位的问题。
    let safe_min_x = safe.origin.x;
    let safe_max_x = (safe.max().x - w).max(safe_min_x);
    let safe_min_y = safe.origin.y;
    let safe_max_y = (safe.max().y - h).max(safe_min_y);
    for &(obs_a, gap_a) in placed {
        let eff_a = gap.max(gap_a);
        let xs = [
            snap_left_of(obs_a.origin.x, w, eff_a),
            snap_right_of(obs_a.max().x, eff_a),
        ];
        for x in xs {
            for y in [safe_min_y, safe_max_y] {
                let cand = Rect::new(x, y, w, h);
                if fits_inside_safe_area(cand, safe) {
                    candidates.push((cand, 4));
                }
            }
            for &(obs_b, gap_b) in placed {
                let eff_b = gap.max(gap_b);
                let ys = [
                    snap_left_of(obs_b.origin.y, h, eff_b),
                    snap_right_of(obs_b.max().y, eff_b),
                ];
                for y in ys {
                    let cand = Rect::new(x, y, w, h);
                    if fits_inside_safe_area(cand, safe) {
                        candidates.push((cand, 4));
                    }
                }
            }
        }
        let ys = [
            snap_left_of(obs_a.origin.y, h, eff_a),
            snap_right_of(obs_a.max().y, eff_a),
        ];
        for y in ys {
            for x in [safe_min_x, safe_max_x] {
                let cand = Rect::new(x, y, w, h);
                if fits_inside_safe_area(cand, safe) {
                    candidates.push((cand, 4));
                }
            }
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
            let total_gap_ov = |rect: Rect| -> f32 {
                placed
                    .iter()
                    .map(|&(obs, obs_gap)| overlap_area_with_gap(rect, obs, gap.max(obs_gap)))
                    .sum()
            };
            let mut best_fallback = (
                base,
                total_overlap_area(base, placed),
                total_gap_ov(base),
                0.0_f32,
            );
            for &(cand, _) in &candidates {
                let clamped = clamp_rect_to_safe_area(cand, safe);
                let ov = total_overlap_area(clamped, placed);
                let gap_ov = total_gap_ov(clamped);
                let dist = distance_sq(clamped, base);
                let better = ov < best_fallback.1 - 0.01
                    || ((ov - best_fallback.1).abs() <= 0.01
                        && (gap_ov < best_fallback.2 - 0.01
                            || ((gap_ov - best_fallback.2).abs() <= 0.01
                                && dist < best_fallback.3 - 0.01)));
                if better {
                    best_fallback = (clamped, ov, gap_ov, dist);
                }
            }
            let (fallback_rect, ov, _, _) = best_fallback;
            // 零几何重叠但违反 min_gap 仍属冲突回退，不得误报为无冲突 Full。
            let has_conflict = ov > 0.01 || has_any_conflict(fallback_rect, gap, placed);
            let state = if has_conflict {
                AvoidancePlacementState::Overlapped
            } else {
                AvoidancePlacementState::Full
            };
            (fallback_rect, state, has_conflict, ov)
        }
    }
}

/// 默认边缘磁吸阈值（逻辑像素）。
pub const DEFAULT_EDGE_SNAP_THRESHOLD: f32 = 8.0;

/// 浮动导轨抽屉中线判向的默认滞回死区半宽（逻辑像素）。
pub const DEFAULT_DRAWER_SIDE_HYSTERESIS_HALF_WIDTH: f32 = 24.0;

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
    /// 根据导轨期望矩形、抽屉尺寸与视口范围，无滞回自动判向展开并计算耦合外接矩形。
    ///
    /// 等价于调用 [`Self::resolve_with_hysteresis`] 并传入 `previous_side = None`、
    /// `deadzone_half_width = 0.0`；如需在视口中线附近防止拖动或缩放抖动，请改用
    /// [`Self::resolve_with_hysteresis`]。
    #[must_use]
    pub fn resolve(
        rail_rect: Rect,
        drawer_open: bool,
        drawer_size: Vec2,
        viewport: Rect,
        safe_margin: f32,
        gap: f32,
    ) -> FloatingRailDrawerGeometry {
        Self::resolve_with_hysteresis(
            rail_rect,
            drawer_open,
            drawer_size,
            viewport,
            safe_margin,
            gap,
            None,
            0.0,
        )
    }

    /// 根据导轨期望矩形、抽屉尺寸、视口范围与上一帧展开方向，带中线死区滞回地判向展开并计算耦合外接矩形。
    ///
    /// 有效死区半宽先经非负有限消毒，再钳制至安全视口可用宽度的 `25%`（`available_width * 0.25`）。
    /// 当 `previous_side` 为 `Some(prev)` 且有效死区半宽大于 `0.0` 时：
    /// - `rail_center_x > viewport_center_x + effective_half` 时切换为 [`DrawerExpandSide::Left`]；
    /// - `rail_center_x < viewport_center_x - effective_half` 时切换为 [`DrawerExpandSide::Right`]；
    /// - 导轨中心落在闭区间 `[viewport_center_x - effective_half, viewport_center_x + effective_half]`
    ///   内时保持 `prev` 不变；
    ///
    /// 当 `previous_side` 为 `None` 或有效死区半宽为 `0.0` 时，退回无滞回中线判定
    /// （`rail_center_x <= viewport_center_x` 判 `Right`，`>` 判 `Left`）。
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "extends resolve flat geometry signature with hysteresis parameters"
    )]
    pub fn resolve_with_hysteresis(
        rail_rect: Rect,
        drawer_open: bool,
        drawer_size: Vec2,
        viewport: Rect,
        safe_margin: f32,
        gap: f32,
        previous_side: Option<DrawerExpandSide>,
        deadzone_half_width: f32,
    ) -> FloatingRailDrawerGeometry {
        let margin = fp_sanitize_non_negative(safe_margin);
        let inner_gap = fp_sanitize_non_negative(gap);
        let vw = fp_sanitize_non_negative(viewport.size.x);
        let vh = fp_sanitize_non_negative(viewport.size.y);
        let min_x = viewport.origin.x + margin;
        let max_x_edge = (viewport.origin.x + vw - margin).max(min_x);
        let min_y = viewport.origin.y + margin;
        let max_y_edge = (viewport.origin.y + vh - margin).max(min_y);
        let available_width = (max_x_edge - min_x).max(0.0);

        let rail_w = fp_sanitize_non_negative(rail_rect.size.x).min(available_width);
        let rail_h = fp_sanitize_non_negative(rail_rect.size.y).min((max_y_edge - min_y).max(0.0));
        let rx =
            fp_sanitize_finite(rail_rect.origin.x).clamp(min_x, (max_x_edge - rail_w).max(min_x));
        let ry =
            fp_sanitize_finite(rail_rect.origin.y).clamp(min_y, (max_y_edge - rail_h).max(min_y));
        let clamped_rail = Rect::new(rx, ry, rail_w, rail_h);

        let rail_center_x = clamped_rail.origin.x + clamped_rail.size.x * 0.5;
        let viewport_center_x = viewport.origin.x + vw * 0.5;
        let effective_half =
            fp_sanitize_non_negative(deadzone_half_width).min(available_width * 0.25);
        let expand_side = match previous_side {
            Some(prev) if effective_half > 0.0 => {
                if rail_center_x > viewport_center_x + effective_half {
                    DrawerExpandSide::Left
                } else if rail_center_x < viewport_center_x - effective_half {
                    DrawerExpandSide::Right
                } else {
                    prev
                }
            }
            _ => {
                if rail_center_x <= viewport_center_x {
                    DrawerExpandSide::Right
                } else {
                    DrawerExpandSide::Left
                }
            }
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
/// 当 `is_dragging == true` 时，将其标记为 [`AvoidanceRole::Dragging`]（优先级
/// [`DRAGGING_AVOIDANCE_PRIORITY`]）：可高优推开同层 `Movable` 兄弟浮岛让位，
/// 同时自身仍严格受同层 `Fixed` 硬障碍、`ExclusionZone` 与 `safe_area` 约束。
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
        AvoidanceItem::dragging(id, layer, desired_rect)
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
        AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig,
        AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceShrinkAxes, DragBarrierPolicy,
        ExclusionZone, LayeredAvoidanceSolver, OverflowPolicy, build_draggable_avoidance_item,
        conflicts_with_gap, fits_inside_safe_area, overlap_area, overlap_area_with_gap,
        solve_drag_constraint,
    };
    use unbound_anim::MotionPolicy;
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
        assert!(!anim.step(&full_sol, 0.016, MotionPolicy::normal(), false));
        assert_eq!(anim.rect_of(2), Some(desired));

        // 障碍物出现后触发位移与高度压缩，中间帧同时插值 origin 与 size。
        let still_animating = anim.step(&shrunk_sol, 0.016, MotionPolicy::normal(), false);
        assert!(still_animating);
        let mid = anim.rect_of(2).expect("animated rect present");
        let target = shrunk_sol.rect_of(2).expect("target rect present");
        assert!(mid.height() < desired.height() && mid.height() > target.height());
        assert!(mid.origin.y < desired.origin.y && mid.origin.y > target.origin.y);

        // snap_immediately 瞬切至目标矩形。
        assert!(!anim.step(&shrunk_sol, 0.016, MotionPolicy::normal(), true));
        assert_eq!(anim.rect_of(2), Some(target));

        // reduced_motion 同样瞬切恢复。
        assert!(!anim.step(&full_sol, 0.016, MotionPolicy::reduced(), false));
        assert_eq!(anim.rect_of(2), Some(desired));
    }

    #[test]
    fn swept_drag_constraint_blocks_high_speed_tunneling_and_snaps_flush_at_gap() {
        let safe = Rect::new(0.0, 0.0, 1000.0, 600.0);
        // 窄硬障碍（宽 40dp），单帧高速跨越 400dp 也不得穿模，且必须紧贴 min_gap 外缘无悬空卡死。
        let narrow_bar = Rect::new(300.0, 100.0, 40.0, 300.0);
        let panel = Rect::new(100.0, 200.0, 80.0, 60.0);
        let gap = 8.0;

        let res = solve_drag_constraint(
            panel,
            Vec2::new(500.0, 200.0),
            safe,
            gap,
            &[narrow_bar],
            DragBarrierPolicy::HardSlide,
        );
        assert!(res.blocked_x);
        assert!(!res.blocked_y);
        assert!(!res.escaped_initial_overlap);
        assert!(fits_inside_safe_area(res.rect, safe));
        assert!(!conflicts_with_gap(res.rect, narrow_bar, gap));
        // 应紧贴障碍物左侧外扩 gap 边缘：300 - 80 - 8 = 212。
        assert!((res.rect.origin.x - 212.0).abs() < 0.01);
        assert!((res.rect.origin.y - 200.0).abs() < 0.01);
    }

    #[test]
    fn swept_drag_constraint_slides_smoothly_along_l_shaped_corner() {
        let safe = Rect::new(0.0, 0.0, 1000.0, 700.0);
        // 由底部横条与右侧竖条构成的 L 型内角障碍。
        let horiz = Rect::new(200.0, 300.0, 240.0, 40.0);
        let vert = Rect::new(400.0, 120.0, 40.0, 180.0);
        let obstacles = [horiz, vert];
        let gap = 8.0;
        let start = Rect::new(180.0, 180.0, 80.0, 60.0);

        // 斜向拖入 L 型内角：先撞横条贴边滑移，再撞竖条停在内角精确贴边位 (312, 232)。
        let corner = solve_drag_constraint(
            start,
            Vec2::new(500.0, 360.0),
            safe,
            gap,
            &obstacles,
            DragBarrierPolicy::HardSlide,
        );
        assert!(corner.blocked_x);
        assert!(corner.blocked_y);
        assert!(fits_inside_safe_area(corner.rect, safe));
        for obs in obstacles {
            assert_eq!(overlap_area_with_gap(corner.rect, obs, gap), 0.0);
        }
        assert!((corner.rect.origin.x - 312.0).abs() < 0.01);
        assert!((corner.rect.origin.y - 232.0).abs() < 0.01);

        // 从内角向上右方拉出：应沿竖条左侧平滑上滑并绕过顶端抵达目标。
        let around = solve_drag_constraint(
            corner.rect,
            Vec2::new(500.0, 40.0),
            safe,
            gap,
            &obstacles,
            DragBarrierPolicy::HardSlide,
        );
        assert!(!around.blocked_x);
        assert!(!around.blocked_y);
        assert!((around.rect.origin.x - 500.0).abs() < 0.01);
        assert!((around.rect.origin.y - 40.0).abs() < 0.01);
    }

    #[test]
    fn drag_edge_release_matches_avoidance_solver_with_zero_jump() {
        let safe = Rect::new(12.0, 44.0, 1256.0, 744.0);
        let gap = 8.0;
        let fixed_bar = Rect::new(400.0, 680.0, 480.0, 60.0);
        let start = Rect::new(500.0, 500.0, 200.0, 48.0);

        // 拖拽贴紧固定障碍上边缘。
        let dragged = solve_drag_constraint(
            start,
            Vec2::new(500.0, 720.0),
            safe,
            gap,
            &[fixed_bar],
            DragBarrierPolicy::HardSlide,
        );
        assert!(dragged.blocked_y);
        assert_eq!(overlap_area_with_gap(dragged.rect, fixed_bar, gap), 0.0);

        // 松手后交给 LayeredAvoidanceSolver 复算，坐标应零回弹、零跳变。
        let cfg = AvoidanceLayoutConfig::new(safe);
        let sol = LayeredAvoidanceSolver::solve(
            &cfg,
            &[
                AvoidanceItem::fixed(1, AvoidanceLayerId::CHROME, 100, fixed_bar),
                AvoidanceItem::movable(2, AvoidanceLayerId::CHROME, 50, dragged.rect),
            ],
        );
        let released = sol.get(2).expect("released panel solved");
        assert_eq!(released.placement_state, AvoidancePlacementState::Full);
        assert!(!released.displaced);
        assert!(!released.overlapped);
        assert!((released.resolved_rect.origin.x - dragged.rect.origin.x).abs() < 0.01);
        assert!((released.resolved_rect.origin.y - dragged.rect.origin.y).abs() < 0.01);
    }

    #[test]
    fn virtual_desired_origin_pullback_has_zero_pointer_drift() {
        let safe = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let obstacle = Rect::new(300.0, 150.0, 140.0, 200.0);
        let gap = 8.0;
        let drag_origin = Vec2::new(100.0, 220.0);
        let grab_pos = Vec2::new(140.0, 250.0);
        let size = Vec2::new(80.0, 60.0);

        let mut cur_rect = Rect::new(drag_origin.x, drag_origin.y, size.x, size.y);
        // 指针先深入障碍内部，再原路回拉，最后脱离阻挡区间。
        let pointer_steps = [
            Vec2::new(360.0, 250.0),
            Vec2::new(520.0, 260.0),
            Vec2::new(320.0, 260.0),
            Vec2::new(180.0, 260.0),
        ];
        for ptr in pointer_steps {
            let desired = drag_origin + (ptr - grab_pos);
            let res = solve_drag_constraint(
                cur_rect,
                desired,
                safe,
                gap,
                &[obstacle],
                DragBarrierPolicy::HardSlide,
            );
            assert_eq!(overlap_area_with_gap(res.rect, obstacle, gap), 0.0);
            cur_rect = res.rect;
        }
        // 脱离阻挡后应精确回到 drag_origin + (last_ptr - grab_pos) = (140, 230)，零漂移。
        let expected = drag_origin + (Vec2::new(180.0, 260.0) - grab_pos);
        assert!((cur_rect.origin.x - expected.x).abs() < 0.01);
        assert!((cur_rect.origin.y - expected.y).abs() < 0.01);
    }

    #[test]
    fn initial_overlap_escapes_by_minimum_displacement_on_first_frame() {
        let safe = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let obstacle = Rect::new(300.0, 200.0, 200.0, 120.0);
        let gap = 8.0;
        // 起手时面板已压在障碍物上边缘内侧（距上边缘最近）。
        let overlapping_start = Rect::new(360.0, 190.0, 80.0, 60.0);

        let res = solve_drag_constraint(
            overlapping_start,
            overlapping_start.origin,
            safe,
            gap,
            &[obstacle],
            DragBarrierPolicy::HardSlide,
        );
        assert!(res.escaped_initial_overlap);
        assert!(fits_inside_safe_area(res.rect, safe));
        assert_eq!(overlap_area_with_gap(res.rect, obstacle, gap), 0.0);
        // 最近脱困位应向上投影至 y = 200 - 60 - 8 = 132，而非绕远到左右或下方。
        assert!((res.rect.origin.x - 360.0).abs() < 0.01);
        assert!((res.rect.origin.y - 132.0).abs() < 0.01);
    }

    #[test]
    fn dragging_role_displaces_movable_sibling_but_respects_fixed_and_exclusion_zone() {
        let safe = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let exclusion = Rect::new(0.0, 520.0, 1000.0, 80.0);
        let fixed_bar = Rect::new(0.0, 0.0, 1000.0, 60.0);
        let cfg =
            AvoidanceLayoutConfig::new(safe).with_exclusion_zones([ExclusionZone::new(exclusion)]);

        // 拖拽节点企图压入底部 ExclusionZone，同时与同层高优先级 Movable 兄弟冲突。
        let dragged = build_draggable_avoidance_item(
            2,
            AvoidanceLayerId::CHROME,
            10,
            true,
            Rect::new(400.0, 510.0, 160.0, 50.0),
            [
                AvoidanceDirection::Up,
                AvoidanceDirection::Left,
                AvoidanceDirection::Right,
                AvoidanceDirection::Down,
            ],
        );
        let fixed = AvoidanceItem::fixed(1, AvoidanceLayerId::CHROME, 100, fixed_bar);
        let sibling = AvoidanceItem::movable(
            3,
            AvoidanceLayerId::CHROME,
            500,
            Rect::new(400.0, 462.0, 160.0, 50.0),
        );

        let sol = LayeredAvoidanceSolver::solve(&cfg, &[sibling, dragged, fixed]);
        assert!(!sol.any_overlapped());
        assert!(!sol.has_same_layer_overlap());

        let s_drag = sol.get(2).expect("dragged solved");
        let s_sib = sol.get(3).expect("sibling solved");
        // 拖拽节点不得穿透 ExclusionZone，被推回 y <= 520 - 50 - 8 = 462。
        assert!(s_drag.resolved_rect.max().y <= exclusion.origin.y - 8.0 + 0.01);
        assert_eq!(
            overlap_area_with_gap(s_drag.resolved_rect, exclusion, 8.0),
            0.0
        );
        // 同层 Movable 兄弟即便基础优先级更高，也被拖拽节点推开让位。
        assert!(s_sib.displaced);
        assert_eq!(
            overlap_area_with_gap(s_drag.resolved_rect, s_sib.resolved_rect, 8.0),
            0.0
        );
    }

    #[test]
    fn iterative_slide_clears_more_than_four_consecutive_obstacles() {
        let safe = Rect::new(0.0, 0.0, 1200.0, 600.0);
        let cfg = AvoidanceLayoutConfig::new(safe);
        let mut items = Vec::new();
        // 连续 6 个水平紧挨的固定障碍，链长超过原 4 步硬上限。
        for idx in 0..6u64 {
            items.push(AvoidanceItem::fixed(
                idx + 1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(100.0 + idx as f32 * 96.0, 200.0, 88.0, 80.0),
            ));
        }
        items.push(
            AvoidanceItem::movable(
                100,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(100.0, 210.0, 80.0, 60.0),
            )
            .with_preferred_directions([
                AvoidanceDirection::Right,
                AvoidanceDirection::Left,
                AvoidanceDirection::Up,
                AvoidanceDirection::Down,
            ]),
        );

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        let moved = sol.get(100).expect("movable solved");
        assert_eq!(moved.placement_state, AvoidancePlacementState::Full);
        assert!(!moved.overlapped);
        assert!(!sol.has_same_layer_overlap());
        assert!(fits_inside_safe_area(moved.resolved_rect, safe));
    }

    #[test]
    fn dual_obstacle_2d_intersection_finds_diagonal_pocket_without_degrading() {
        // 宽 340、高 260 安全区内放置左右/上下错开的障碍，仅存在斜向 2D 交点空位，单轴推挤与四角均不可用。
        let safe = Rect::new(0.0, 0.0, 340.0, 260.0);
        let cfg = AvoidanceLayoutConfig::new(safe);
        let items = [
            // 堵住四角与单轴正交通道的障碍群，仅在 (120, 110) 附近留出 100x70 的斜向净空槽位。
            AvoidanceItem::fixed(
                1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(0.0, 0.0, 108.0, 260.0),
            ),
            AvoidanceItem::fixed(
                2,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(108.0, 0.0, 232.0, 98.0),
            ),
            AvoidanceItem::fixed(
                3,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(224.0, 98.0, 116.0, 162.0),
            ),
            AvoidanceItem::fixed(
                4,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(108.0, 186.0, 116.0, 74.0),
            ),
            // 期望位落在左上障碍内部，仅通过 (obs1.right + 8, obs2.bottom + 8) = (116, 106) 2D 交点可无冲突落位。
            AvoidanceItem::movable(
                10,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(20.0, 20.0, 96.0, 68.0),
            )
            .with_overflow_policy(OverflowPolicy::Suspend),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        let panel = sol.get(10).expect("panel solved");
        assert_eq!(panel.placement_state, AvoidancePlacementState::Full);
        assert!(!panel.overlapped);
        assert!(!sol.has_same_layer_overlap());
        assert!((panel.resolved_rect.origin.x - 116.0).abs() < 0.01);
        assert!((panel.resolved_rect.origin.y - 106.0).abs() < 0.01);
    }

    #[test]
    fn overlap_fallback_reports_overlapped_when_min_gap_is_violated() {
        // 安全区宽 204、高 100，两个 100x100 节点几何上可零重叠并排（间距仅 4 < 8），但违反 min_gap。
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 204.0, 100.0));
        let items = [
            AvoidanceItem::fixed(
                1,
                AvoidanceLayerId::CHROME,
                100,
                Rect::new(0.0, 0.0, 100.0, 100.0),
            ),
            AvoidanceItem::movable(
                2,
                AvoidanceLayerId::CHROME,
                50,
                Rect::new(104.0, 0.0, 100.0, 100.0),
            ),
        ];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        let moved = sol.get(2).expect("second item solved");
        assert_eq!(
            overlap_area(moved.resolved_rect, Rect::new(0.0, 0.0, 100.0, 100.0)),
            0.0
        );
        // 违反 min_gap 不得误报为无冲突 Full。
        assert!(moved.overlapped);
        assert_eq!(moved.placement_state, AvoidancePlacementState::Overlapped);
    }

    #[test]
    fn oversized_fixed_item_without_min_size_clamps_inside_safe_area() {
        let safe = Rect::new(16.0, 32.0, 320.0, 200.0);
        let cfg = AvoidanceLayoutConfig::new(safe);
        let items = [AvoidanceItem::fixed(
            1,
            AvoidanceLayerId::CHROME,
            100,
            Rect::new(100.0, 80.0, 600.0, 400.0),
        )];

        let sol = LayeredAvoidanceSolver::solve(&cfg, &items);
        let fixed = sol.get(1).expect("fixed solved");
        assert!(fits_inside_safe_area(fixed.resolved_rect, safe));
        assert_eq!(fixed.placement_state, AvoidancePlacementState::Shrunk);
        assert!((fixed.resolved_rect.width() - 320.0).abs() < 0.01);
        assert!((fixed.resolved_rect.height() - 200.0).abs() < 0.01);
    }

    #[test]
    fn random_drag_trajectory_maintains_zero_overlap_with_gap_every_frame() {
        let safe = Rect::new(12.0, 44.0, 1256.0, 744.0);
        let gap = 8.0;
        let obstacles = [
            Rect::new(320.0, 680.0, 620.0, 60.0),
            Rect::new(980.0, 120.0, 260.0, 220.0),
            Rect::new(120.0, 260.0, 180.0, 240.0),
            Rect::new(560.0, 300.0, 220.0, 110.0),
        ];
        let mut cur = Rect::new(40.0, 80.0, 120.0, 64.0);
        let mut seed: u64 = 0x5EED_1209_CAFE_BABEu64;
        let mut next_f32 = || -> f32 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 40) as u32) as f32 / ((1u32 << 24) as f32)
        };

        for _frame in 0..500 {
            let desired = Vec2::new(-100.0 + next_f32() * 1480.0, -60.0 + next_f32() * 920.0);
            let res = solve_drag_constraint(
                cur,
                desired,
                safe,
                gap,
                &obstacles,
                DragBarrierPolicy::HardSlide,
            );
            assert!(fits_inside_safe_area(res.rect, safe));
            for obs in obstacles {
                assert_eq!(
                    overlap_area_with_gap(res.rect, obs, gap),
                    0.0,
                    "drag rect overlapped obstacle with gap"
                );
            }
            cur = res.rect;
        }
    }
}

#[cfg(test)]
mod floating_panel_tests {
    use super::{
        AvoidanceDirection, AvoidanceLayerId, AvoidanceLayoutConfig,
        DEFAULT_DRAWER_SIDE_HYSTERESIS_HALF_WIDTH, DrawerExpandSide, EdgeAnchor,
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
    fn rail_drawer_hysteresis_holds_previous_side_within_deadzone_and_flips_outside() {
        let vp = Rect::new(0.0, 0.0, 1000.0, 720.0);
        let drawer = Vec2::new(240.0, 400.0);
        let rail_w = 40.0;
        let half = DEFAULT_DRAWER_SIDE_HYSTERESIS_HALF_WIDTH; // 24.0; viewport_center_x = 500.0

        // 导轨中心位于右死区闭边界 524.0 时，previous = Right 应保持 Right。
        let rail_at_upper = Rect::new(500.0 + half - rail_w * 0.5, 80.0, rail_w, 300.0);
        let hold_right = FloatingRailDrawerLayout::resolve_with_hysteresis(
            rail_at_upper,
            true,
            drawer,
            vp,
            12.0,
            8.0,
            Some(DrawerExpandSide::Right),
            half,
        );
        assert_eq!(hold_right.expand_side, DrawerExpandSide::Right);

        // 导轨中心越过右死区边界（524.5 > 524.0），应切换为 Left。
        let rail_past_upper = Rect::new(500.0 + half + 0.5 - rail_w * 0.5, 80.0, rail_w, 300.0);
        let flip_left = FloatingRailDrawerLayout::resolve_with_hysteresis(
            rail_past_upper,
            true,
            drawer,
            vp,
            12.0,
            8.0,
            Some(DrawerExpandSide::Right),
            half,
        );
        assert_eq!(flip_left.expand_side, DrawerExpandSide::Left);

        // 导轨中心位于左死区闭边界 476.0 时，previous = Left 应保持 Left。
        let rail_at_lower = Rect::new(500.0 - half - rail_w * 0.5, 80.0, rail_w, 300.0);
        let hold_left = FloatingRailDrawerLayout::resolve_with_hysteresis(
            rail_at_lower,
            true,
            drawer,
            vp,
            12.0,
            8.0,
            Some(DrawerExpandSide::Left),
            half,
        );
        assert_eq!(hold_left.expand_side, DrawerExpandSide::Left);

        // 导轨中心越过左死区边界（475.5 < 476.0），应切换为 Right。
        let rail_past_lower = Rect::new(500.0 - half - 0.5 - rail_w * 0.5, 80.0, rail_w, 300.0);
        let flip_right = FloatingRailDrawerLayout::resolve_with_hysteresis(
            rail_past_lower,
            true,
            drawer,
            vp,
            12.0,
            8.0,
            Some(DrawerExpandSide::Left),
            half,
        );
        assert_eq!(flip_right.expand_side, DrawerExpandSide::Right);
    }

    #[test]
    fn rail_drawer_hysteresis_clamps_deadzone_to_quarter_available_width() {
        // 视口宽 440、safe_margin = 20 -> available_width = 400 -> 最大死区半宽 = 100，中线 = 220。
        let vp = Rect::new(0.0, 0.0, 440.0, 600.0);
        let drawer = Vec2::new(160.0, 300.0);
        let rail_w = 40.0;

        // 传入超大死区 500.0，在 center = 320.0（恰在 220 + 100 闭边界）处仍保持 Right。
        let at_clamped_bound = Rect::new(320.0 - rail_w * 0.5, 60.0, rail_w, 240.0);
        let held = FloatingRailDrawerLayout::resolve_with_hysteresis(
            at_clamped_bound,
            true,
            drawer,
            vp,
            20.0,
            8.0,
            Some(DrawerExpandSide::Right),
            500.0,
        );
        assert_eq!(held.expand_side, DrawerExpandSide::Right);

        // 导轨中心到 321.0（超过 220 + 100）后应立即翻转为 Left，证明上限被钳制在 25%。
        let beyond_clamped_bound = Rect::new(321.0 - rail_w * 0.5, 60.0, rail_w, 240.0);
        let flipped = FloatingRailDrawerLayout::resolve_with_hysteresis(
            beyond_clamped_bound,
            true,
            drawer,
            vp,
            20.0,
            8.0,
            Some(DrawerExpandSide::Right),
            500.0,
        );
        assert_eq!(flipped.expand_side, DrawerExpandSide::Left);
    }

    #[test]
    fn rail_drawer_hysteresis_sanitizes_invalid_deadzone_and_matches_resolve_when_none() {
        let vp = Rect::new(0.0, 0.0, 1000.0, 720.0);
        let drawer = Vec2::new(240.0, 400.0);
        // 导轨中心在 505.0（仅超出中线 5px），无滞回时应直接判 Left。
        let rail_right_of_mid = Rect::new(485.0, 80.0, 40.0, 300.0);
        let baseline =
            FloatingRailDrawerLayout::resolve(rail_right_of_mid, true, drawer, vp, 12.0, 8.0);
        assert_eq!(baseline.expand_side, DrawerExpandSide::Left);

        for invalid_deadzone in [-24.0_f32, 0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let res = FloatingRailDrawerLayout::resolve_with_hysteresis(
                rail_right_of_mid,
                true,
                drawer,
                vp,
                12.0,
                8.0,
                Some(DrawerExpandSide::Right),
                invalid_deadzone,
            );
            assert_eq!(
                res, baseline,
                "invalid deadzone {invalid_deadzone:?} must fall back to non-hysteresis resolve"
            );
        }

        // previous_side = None 时，即使 deadzone 有效也应退回无滞回中线判定并与 resolve 完全一致。
        let none_prev = FloatingRailDrawerLayout::resolve_with_hysteresis(
            rail_right_of_mid,
            true,
            drawer,
            vp,
            12.0,
            8.0,
            None,
            DEFAULT_DRAWER_SIDE_HYSTERESIS_HALF_WIDTH,
        );
        assert_eq!(none_prev, baseline);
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

    #[test]
    fn snap_left_of_converges_in_bounded_steps_near_zero() {
        let cases = [
            (30.755_117_f32, 14.754_909_f32, 16.0_f32),
            (32.0_f32, 16.0_f32, 16.0_f32),
            (100.0_f32, 92.0_f32, 8.0_f32),
            (100.000_01_f32, 92.0_f32, 8.0_f32),
            (100.0_f32, 92.000_01_f32, 8.0_f32),
            (0.0_f32, 120.0_f32, 8.0_f32),
        ];
        for (obs_min, size, gap) in cases {
            let v = super::snap_left_of(obs_min, size, gap);
            assert!(
                v.is_finite(),
                "snap_left_of must stay finite for {obs_min}/{size}/{gap}"
            );
            assert!(
                v + size + gap <= obs_min,
                "snap_left_of violated invariant: {v} + {size} + {gap} > {obs_min}"
            );
        }

        // 端到端扫掠回归：贴近 0.0 零点边界的障碍物不会触发 ULP 退化死循环且无冲突。
        let safe = Rect::new(-20.0, 0.0, 400.0, 200.0);
        let obs = Rect::new(30.755_117, 20.0, 40.0, 40.0);
        let prev = Rect::new(-10.0, 20.0, 14.754_909, 40.0);
        let res = super::solve_drag_constraint(
            prev,
            Vec2::new(60.0, 20.0),
            safe,
            16.0,
            &[obs],
            super::DragBarrierPolicy::HardSlide,
        );
        assert!(res.blocked_x);
        assert!(
            !super::conflicts_with_gap(res.rect, obs, 16.0),
            "drag result must stay conflict-free near zero: {:?}",
            res.rect
        );
    }
}
