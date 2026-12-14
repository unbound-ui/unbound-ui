//! 视口级防震荡避让会话（`AvoidanceSession`）。
//!
//! 封装纯无状态四级渐进退让内核 [`LayeredAvoidanceSolver`] 与 [`AvoidanceRectAnimator`]，
//! 为视口内浮动 Chrome、HUD 与 `Flyout` 提供：
//! 1. **非对称滞回**：降级即时生效，升级必须跨越 `upgrade_margin`（默认 `20.0dp`）且满足
//!    `cooldown_ms`（默认 `200ms`），并按 `AvoidanceShrinkAxes` 定向单轴外扩探测；
//! 2. **活跃缩放期锁定**：窗口处于连续 `resize` 期间只允许降级、禁止升级，并自动切换为
//!    动画瞬切模式避免控件滞后飞出安全区；
//! 3. **单向期望输入**：始终消费未受上帧压缩污染的 `desired_rect`，斩断布局-测量回环；
//! 4. **换边粘性与无重叠不变量**：同档位换边需改善 `side_stickiness_dp`（默认 `16.0dp`），
//!    滞回与粘性回退均经过同层实时碰撞重检并同步回写 `placed_by_layer` 与内部状态；
//! 5. **双轨跨层 `ExclusionZone` 生命周期**：分离持久命令式与帧级声明式排除区，帧级声明
//!    每帧清空重收，彻底消除障碍消失后的幽灵残留；
//! 6. **只读拖拽硬阻挡快照（`DragBarrierSnapshot`）**：聚合本帧 `safe_area`、全部生效
//!    `ExclusionZone` 与同层 `Fixed` 硬障碍，供事件期拖拽约束与布局期求解共享同一真相源。

use rustc_hash::FxHashMap;
use unbound_math::{Rect, Vec2};
use unbound_widgets::avoidance::{
    AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig,
    AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceRole, AvoidanceShrinkAxes,
    AvoidanceSolution, AvoidanceSolvedItem, DEFAULT_AVOIDANCE_ANIMATION_SPEED,
    DEFAULT_AVOIDANCE_GAP, ExclusionZone, LayeredAvoidanceSolver,
};

/// 默认升级滞回空间余量（逻辑像素）。
pub const DEFAULT_UPGRADE_MARGIN_DP: f32 = 20.0;
/// 默认升级最小冷却时间（毫秒）。
pub const DEFAULT_UPGRADE_COOLDOWN_MS: u64 = 200;
/// 默认同档位换边粘性阈值（逻辑像素）。
pub const DEFAULT_SIDE_STICKINESS_DP: f32 = 16.0;

/// [`AvoidanceSession`] 防震荡滞回与动画配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AvoidanceSessionConfig {
    /// 从较低档位恢复升级所需的额外可用空间余量（逻辑像素，默认 `20.0dp`）。
    pub upgrade_margin: f32,
    /// 状态切换后允许再次升级的最小冷却时间（毫秒，默认 `200ms`）。
    pub cooldown_ms: u64,
    /// 同档位发生换边位移时，相对上一帧侧位所需的最小改善距离（逻辑像素，默认 `16.0dp`）。
    pub side_stickiness_dp: f32,
    /// 矩形平滑过渡速率（指数阻尼系数）。
    pub animation_speed: f32,
}

impl Default for AvoidanceSessionConfig {
    fn default() -> Self {
        Self {
            upgrade_margin: DEFAULT_UPGRADE_MARGIN_DP,
            cooldown_ms: DEFAULT_UPGRADE_COOLDOWN_MS,
            side_stickiness_dp: DEFAULT_SIDE_STICKINESS_DP,
            animation_speed: DEFAULT_AVOIDANCE_ANIMATION_SPEED,
        }
    }
}

/// 供指针拖拽期与布局期共享的只读拖拽硬阻挡快照。
///
/// 聚合最近一次求解所用的视口安全区 `safe_area`、默认间距 `default_gap`、
/// 全部生效跨层 `ExclusionZone`（持久命令式 + 帧级声明式 + 求解配置附带）
/// 以及目标避让层上除 `exclude_id` 外的所有 `AvoidanceRole::Fixed` 硬障碍矩形。
#[derive(Clone, Debug, PartialEq)]
pub struct DragBarrierSnapshot {
    /// 当前帧避让求解使用的安全区矩形（逻辑像素）。
    pub safe_area: Rect,
    /// 当前帧默认避让间距（逻辑像素）。
    pub default_gap: f32,
    /// 当前帧生效的全部跨层排除区。
    pub exclusion_zones: Vec<ExclusionZone>,
    /// 指定避让层上的同层 `Fixed` 硬障碍矩形（已排除 `exclude_id`）。
    pub fixed_obstacles: Vec<Rect>,
}

impl Default for DragBarrierSnapshot {
    fn default() -> Self {
        Self {
            safe_area: Rect::ZERO,
            default_gap: DEFAULT_AVOIDANCE_GAP,
            exclusion_zones: Vec::new(),
            fixed_obstacles: Vec::new(),
        }
    }
}

impl DragBarrierSnapshot {
    /// 汇总全部硬障碍矩形（同层 `Fixed` 障碍与所有有效 `ExclusionZone` 矩形），
    /// 可直接传给 [`unbound_widgets::avoidance::solve_drag_constraint`]。
    ///
    /// 若某条 `ExclusionZone` 的自定义 `gap` 大于 `default_gap`，则提前将差值外扩到
    /// 对应硬障碍矩形四边，保证扫掠硬阻挡与避让求解器的留白契约一致、松手零回弹。
    #[must_use]
    pub fn hard_obstacles(&self) -> Vec<Rect> {
        let mut out = Vec::with_capacity(self.fixed_obstacles.len() + self.exclusion_zones.len());
        out.extend(
            self.fixed_obstacles
                .iter()
                .copied()
                .filter(|r| !r.is_empty() && r.is_finite()),
        );
        let base_gap = self.default_gap.max(0.0);
        for z in &self.exclusion_zones {
            if z.rect.is_empty() || !z.rect.is_finite() {
                continue;
            }
            let extra = (z.gap.unwrap_or(self.default_gap).max(0.0) - base_gap).max(0.0);
            let rect = if extra > 0.0 {
                Rect::new(
                    z.rect.origin.x - extra,
                    z.rect.origin.y - extra,
                    z.rect.size.x + extra * 2.0,
                    z.rect.size.y + extra * 2.0,
                )
            } else {
                z.rect
            };
            out.push(rect);
        }
        out
    }
}

/// 单节点滞回记忆状态。
#[derive(Copy, Clone, Debug, PartialEq)]
struct NodeHysteresisState {
    last_state: AvoidancePlacementState,
    last_rect: Rect,
    last_side: Option<AvoidanceDirection>,
    last_transition_ms: u64,
}

/// 单帧 [`AvoidanceSession::solve`] 的完整输出。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AvoidanceSessionOutput {
    /// 经过防震荡滞回滤波后的目标求解结果。
    pub solution: AvoidanceSolution,
    /// 本帧动画步进后是否仍有未收敛矩形需要继续调度重绘。
    pub animating: bool,
}

/// 视口级有状态防震荡避让会话。
#[derive(Clone, Debug)]
pub struct AvoidanceSession {
    config: AvoidanceSessionConfig,
    states: FxHashMap<u64, NodeHysteresisState>,
    animator: AvoidanceRectAnimator,
    /// 持久命令式跨层排除区（仅通过 `register_exclusion_zone` / `set_exclusion_zones` / `clear_exclusion_zones` 管理）。
    persistent_exclusion_zones: Vec<ExclusionZone>,
    /// 帧级声明式跨层排除区（每帧由布局管线无条件清空重收，绝不污染持久排除区）。
    frame_exclusion_zones: Vec<ExclusionZone>,
    /// 持久 + 帧级合并缓存，供 `exclusion_zones()` O(1) 返回切片。
    merged_exclusion_zones: Vec<ExclusionZone>,
    /// 最近一次 `solve` 时 `config.exclusion_zones` 中额外附带的排除区。
    last_config_exclusions: Vec<ExclusionZone>,
    /// 最近一次 `solve` 所用的安全区矩形。
    last_safe_area: Rect,
    /// 最近一次 `solve` 所用的默认间距。
    last_default_gap: f32,
    /// 最近一次 `solve` 按避让层收集的 `Fixed` 硬障碍 `(id, resolved_rect)`。
    last_fixed_by_layer: FxHashMap<AvoidanceLayerId, Vec<(u64, Rect)>>,
    resizing: bool,
    transition_count: u64,
}

impl Default for AvoidanceSession {
    fn default() -> Self {
        Self::new(AvoidanceSessionConfig::default())
    }
}

impl AvoidanceSession {
    /// 按指定防震荡配置创建避让会话。
    #[must_use]
    pub fn new(config: AvoidanceSessionConfig) -> Self {
        Self {
            animator: AvoidanceRectAnimator::new(config.animation_speed),
            config,
            states: FxHashMap::default(),
            persistent_exclusion_zones: Vec::new(),
            frame_exclusion_zones: Vec::new(),
            merged_exclusion_zones: Vec::new(),
            last_config_exclusions: Vec::new(),
            last_safe_area: Rect::ZERO,
            last_default_gap: DEFAULT_AVOIDANCE_GAP,
            last_fixed_by_layer: FxHashMap::default(),
            resizing: false,
            transition_count: 0,
        }
    }

    /// 获取当前滞回与动画配置。
    #[must_use]
    pub const fn config(&self) -> AvoidanceSessionConfig {
        self.config
    }

    /// 更新防震荡配置。
    pub fn set_config(&mut self, config: AvoidanceSessionConfig) {
        self.config = config;
    }

    /// 标记当前视口是否处于活跃 `resize` 拖拽期间（活跃期间只降不升且动画瞬切）。
    pub fn set_resizing(&mut self, resizing: bool) {
        self.resizing = resizing;
    }

    /// 查询当前是否处于活跃 `resize` 期间。
    #[must_use]
    pub const fn is_resizing(&self) -> bool {
        self.resizing
    }

    /// 清空持久命令式跨层排除区列表（不影响帧级声明式排除区）。
    pub fn clear_exclusion_zones(&mut self) {
        self.persistent_exclusion_zones.clear();
        self.rebuild_merged_exclusion_zones();
    }

    /// 追加一条持久命令式单向跨层排除区（忽略空或非有限矩形）。
    pub fn register_exclusion_zone(&mut self, zone: ExclusionZone) {
        if zone.rect.is_empty() || !zone.rect.is_finite() {
            return;
        }
        self.persistent_exclusion_zones.push(zone);
        self.rebuild_merged_exclusion_zones();
    }

    /// 批量替换持久命令式单向跨层排除区列表（不影响帧级声明式排除区）。
    pub fn set_exclusion_zones(&mut self, zones: impl IntoIterator<Item = ExclusionZone>) {
        self.persistent_exclusion_zones.clear();
        for zone in zones {
            if !zone.rect.is_empty() && zone.rect.is_finite() {
                self.persistent_exclusion_zones.push(zone);
            }
        }
        self.rebuild_merged_exclusion_zones();
    }

    /// 清空帧级声明式跨层排除区列表（不影响持久命令式排除区）。
    pub fn clear_frame_exclusion_zones(&mut self) {
        self.frame_exclusion_zones.clear();
        self.rebuild_merged_exclusion_zones();
    }

    /// 批量替换本帧声明式跨层排除区列表；传入空迭代器时立即清空上一帧残留，且不影响持久排除区。
    pub fn set_frame_exclusion_zones(&mut self, zones: impl IntoIterator<Item = ExclusionZone>) {
        self.frame_exclusion_zones.clear();
        for zone in zones {
            if !zone.rect.is_empty() && zone.rect.is_finite() {
                self.frame_exclusion_zones.push(zone);
            }
        }
        self.rebuild_merged_exclusion_zones();
    }

    /// 只读访问持久命令式排除区列表。
    #[must_use]
    pub fn persistent_exclusion_zones(&self) -> &[ExclusionZone] {
        &self.persistent_exclusion_zones
    }

    /// 只读访问当前帧声明式排除区列表。
    #[must_use]
    pub fn frame_exclusion_zones(&self) -> &[ExclusionZone] {
        &self.frame_exclusion_zones
    }

    /// 只读访问当前全部生效的单向跨层排除区列表（持久命令式 + 帧级声明式）。
    #[must_use]
    pub fn exclusion_zones(&self) -> &[ExclusionZone] {
        &self.merged_exclusion_zones
    }

    /// 导出供指针拖拽期消费的只读拖拽硬阻挡快照。
    ///
    /// 聚合本帧 `safe_area`、全部生效 `ExclusionZone` 及目标避让层上除 `exclude_id` 外的
    /// 所有 `AvoidanceRole::Fixed` 硬障碍矩形（不将 `Dragging` 节点计为硬障碍）。
    #[must_use]
    pub fn drag_barrier_snapshot(
        &self,
        layer: AvoidanceLayerId,
        exclude_id: Option<u64>,
    ) -> DragBarrierSnapshot {
        let mut exclusion_zones = Vec::with_capacity(
            self.merged_exclusion_zones.len() + self.last_config_exclusions.len(),
        );
        exclusion_zones.extend(self.merged_exclusion_zones.iter().copied());
        exclusion_zones.extend(self.last_config_exclusions.iter().copied());

        let fixed_obstacles = self
            .last_fixed_by_layer
            .get(&layer)
            .map(|entries| {
                entries
                    .iter()
                    .filter(|&&(id, rect)| {
                        Some(id) != exclude_id && !rect.is_empty() && rect.is_finite()
                    })
                    .map(|&(_, rect)| rect)
                    .collect()
            })
            .unwrap_or_default();

        DragBarrierSnapshot {
            safe_area: self.last_safe_area,
            default_gap: self.last_default_gap,
            exclusion_zones,
            fixed_obstacles,
        }
    }

    fn rebuild_merged_exclusion_zones(&mut self) {
        self.merged_exclusion_zones.clear();
        self.merged_exclusion_zones
            .reserve(self.persistent_exclusion_zones.len() + self.frame_exclusion_zones.len());
        self.merged_exclusion_zones
            .extend(self.persistent_exclusion_zones.iter().copied());
        self.merged_exclusion_zones
            .extend(self.frame_exclusion_zones.iter().copied());
    }

    /// 结合当前收集的单向跨层 `ExclusionZone`，从主视口扣减贴边横条/侧边栏安全区，
    /// 供 `place_adaptive_popup` 等不感知障碍物列表的浮层落位原语直接使用。
    ///
    /// 仅当排除区在贴边方向上达到全宽/全高横条比例（`>= 35%` 视口跨度且长边沿贴边方向）
    /// 时才执行整边内缩，避免把角落小按钮误判为全宽横条。
    #[must_use]
    pub fn compute_safe_viewport(&self, viewport: Rect, base_margin: f32) -> Rect {
        let margin = if base_margin.is_finite() && base_margin > 0.0 {
            base_margin
        } else {
            0.0
        };
        let mut top_inset = 0.0f32;
        let mut bottom_inset = 0.0f32;
        let mut left_inset = 0.0f32;
        let mut right_inset = 0.0f32;

        let vp_w = viewport.width().max(0.0);
        let vp_h = viewport.height().max(0.0);
        if vp_w <= 0.0 || vp_h <= 0.0 {
            return viewport;
        }

        let edge_snap_tol = 24.0;
        for zone in &self.merged_exclusion_zones {
            let r = zone.rect;
            if r.is_empty() || !r.is_finite() || !r.intersects(&viewport) {
                continue;
            }
            let gap = zone.gap.unwrap_or(0.0).max(0.0);
            let touches_top = (r.origin.y - viewport.origin.y).abs() <= edge_snap_tol
                || r.origin.y <= viewport.origin.y;
            let touches_bottom = (viewport.max().y - r.max().y).abs() <= edge_snap_tol
                || r.max().y >= viewport.max().y;
            let touches_left = (r.origin.x - viewport.origin.x).abs() <= edge_snap_tol
                || r.origin.x <= viewport.origin.x;
            let touches_right = (viewport.max().x - r.max().x).abs() <= edge_snap_tol
                || r.max().x >= viewport.max().x;

            let wide_bar = r.width() >= vp_w * 0.35 && r.width() >= r.height();
            let tall_bar = r.height() >= vp_h * 0.35 && r.height() > r.width();

            if touches_top && wide_bar && r.max().y < viewport.origin.y + vp_h * 0.5 {
                let inset = (r.max().y - viewport.origin.y + gap).max(0.0);
                top_inset = top_inset.max(inset);
            } else if touches_bottom && wide_bar && r.origin.y > viewport.origin.y + vp_h * 0.5 {
                let inset = (viewport.max().y - r.origin.y + gap).max(0.0);
                bottom_inset = bottom_inset.max(inset);
            } else if touches_left && tall_bar && r.max().x < viewport.origin.x + vp_w * 0.5 {
                let inset = (r.max().x - viewport.origin.x + gap).max(0.0);
                left_inset = left_inset.max(inset);
            } else if touches_right && tall_bar && r.origin.x > viewport.origin.x + vp_w * 0.5 {
                let inset = (viewport.max().x - r.origin.x + gap).max(0.0);
                right_inset = right_inset.max(inset);
            }
        }

        // 确保扣减后不会把安全视口压扁到负尺寸；极矮/极窄视口下保留最小可用安全空间。
        let max_v_inset = (vp_h - margin * 2.0).max(0.0);
        if top_inset + bottom_inset > max_v_inset * 0.65 && max_v_inset > 0.0 {
            let scale = (max_v_inset * 0.65) / (top_inset + bottom_inset);
            top_inset *= scale;
            bottom_inset *= scale;
        }
        let max_h_inset = (vp_w - margin * 2.0).max(0.0);
        if left_inset + right_inset > max_h_inset * 0.65 && max_h_inset > 0.0 {
            let scale = (max_h_inset * 0.65) / (left_inset + right_inset);
            left_inset *= scale;
            right_inset *= scale;
        }

        let x = viewport.origin.x + left_inset;
        let y = viewport.origin.y + top_inset;
        let w = (vp_w - left_inset - right_inset).max(0.0);
        let h = (vp_h - top_inset - bottom_inset).max(0.0);
        Rect::new(x, y, w, h)
    }

    /// 累计发生的确定性落位状态切换次数（供 CI 防震荡门禁断言）。
    #[must_use]
    pub const fn transition_count(&self) -> u64 {
        self.transition_count
    }

    /// 重置确定性状态切换计数器。
    pub fn reset_transition_count(&mut self) {
        self.transition_count = 0;
    }

    /// 查询指定节点当前平滑后的渲染矩形。
    #[must_use]
    pub fn animated_rect_of(&self, id: u64) -> Option<Rect> {
        self.animator.rect_of(id)
    }

    /// 只读访问底层 [`AvoidanceRectAnimator`]。
    #[must_use]
    pub const fn animator(&self) -> &AvoidanceRectAnimator {
        &self.animator
    }

    /// 清空全部滞回历史、快照与动画缓存（用于页面重置或彻底重建场景）。
    pub fn clear(&mut self) {
        self.states.clear();
        self.animator.clear();
        self.persistent_exclusion_zones.clear();
        self.frame_exclusion_zones.clear();
        self.merged_exclusion_zones.clear();
        self.last_config_exclusions.clear();
        self.last_safe_area = Rect::ZERO;
        self.last_default_gap = DEFAULT_AVOIDANCE_GAP;
        self.last_fixed_by_layer.clear();
        self.resizing = false;
    }

    /// 执行一次带非对称滞回、活跃 `resize` 锁、换边粘性与只读恢复探测的分层避让求解，
    /// 并同步步进 [`AvoidanceRectAnimator`] 与刷新 [`DragBarrierSnapshot`] 快照基线。
    pub fn solve(
        &mut self,
        items: &[AvoidanceItem],
        config: &AvoidanceLayoutConfig,
        now_ms: u64,
        dt_sec: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> AvoidanceSessionOutput {
        // 缓存配置自带排除区，并合并会话级持久+帧级单向跨层排除区。
        self.last_config_exclusions.clear();
        self.last_config_exclusions.extend(
            config
                .exclusion_zones
                .iter()
                .copied()
                .filter(|z| !z.rect.is_empty() && z.rect.is_finite()),
        );
        let mut merged_config = config.clone();
        if !self.merged_exclusion_zones.is_empty() {
            merged_config
                .exclusion_zones
                .extend(self.merged_exclusion_zones.iter().copied());
        }
        self.last_safe_area = merged_config.safe_area;
        self.last_default_gap = merged_config.default_gap.max(0.0);

        // 单向期望输入：直接以原始 `items` 调用无状态纯求解内核。
        let raw_solution = LayeredAvoidanceSolver::solve(&merged_config, items);

        // 为只读无冲突探测与同层冲突检测建立索引。
        let item_by_id: FxHashMap<u64, &AvoidanceItem> =
            items.iter().map(|it| (it.id, it)).collect();

        let mut placed_by_layer: FxHashMap<AvoidanceLayerId, Vec<(u64, Rect, f32)>> =
            FxHashMap::default();
        for solved in &raw_solution.items {
            if !solved.is_suspended() {
                let gap = item_by_id
                    .get(&solved.id)
                    .and_then(|it| it.min_gap)
                    .unwrap_or(merged_config.default_gap)
                    .max(0.0);
                placed_by_layer.entry(solved.layer).or_default().push((
                    solved.id,
                    solved.resolved_rect,
                    gap,
                ));
            }
        }

        // 按与求解器一致的优先级顺序（Fixed > Dragging > Movable，同角色 priority 降序）
        // 执行滞回与粘性决策，每决定一个节点立即同步更新 `placed_by_layer`，保证同层无重叠不变量。
        let mut order: Vec<usize> = (0..raw_solution.items.len()).collect();
        order.sort_by(|&a_idx, &b_idx| {
            let a_solved = &raw_solution.items[a_idx];
            let b_solved = &raw_solution.items[b_idx];
            let a_item = item_by_id.get(&a_solved.id).copied();
            let b_item = item_by_id.get(&b_solved.id).copied();
            let a_role = role_sort_rank(a_item.map_or(AvoidanceRole::Movable, |it| it.role));
            let b_role = role_sort_rank(b_item.map_or(AvoidanceRole::Movable, |it| it.role));
            let a_prio = a_item.map_or(0, |it| it.priority);
            let b_prio = b_item.map_or(0, |it| it.priority);
            a_role
                .cmp(&b_role)
                .then_with(|| b_prio.cmp(&a_prio))
                .then_with(|| a_solved.id.cmp(&b_solved.id))
        });

        let upgrade_margin = self.config.upgrade_margin.max(0.0);
        let stickiness = self.config.side_stickiness_dp.max(0.0);
        let mut filtered_slots: Vec<Option<AvoidanceSolvedItem>> =
            vec![None; raw_solution.items.len()];

        for idx in order {
            let raw = &raw_solution.items[idx];
            let item_opt = item_by_id.get(&raw.id).copied();
            let item_gap = item_opt
                .and_then(|it| it.min_gap)
                .unwrap_or(merged_config.default_gap)
                .max(0.0);
            let mut chosen = raw.clone();
            let raw_side = classify_displacement_side(raw.desired_rect, raw.resolved_rect);

            if let Some(&prev) = self.states.get(&raw.id) {
                let prev_rank = state_rank(prev.last_state);
                let new_rank = state_rank(raw.placement_state);

                if new_rank > prev_rank {
                    // 降级即时生效：保证零越界、零遮挡，记录状态切换。
                    self.transition_count = self.transition_count.saturating_add(1);
                    self.states.insert(
                        raw.id,
                        NodeHysteresisState {
                            last_state: chosen.placement_state,
                            last_rect: chosen.resolved_rect,
                            last_side: raw_side,
                            last_transition_ms: now_ms,
                        },
                    );
                } else if new_rank < prev_rank {
                    // 升级路径：必须同时满足非 resize 态、超过冷却时间、且跨过 upgrade_margin 探测。
                    let cooldown_ok =
                        now_ms.saturating_sub(prev.last_transition_ms) >= self.config.cooldown_ms;
                    let can_upgrade = if self.resizing || !cooldown_ok {
                        false
                    } else {
                        self.probe_upgrade_fits(
                            raw,
                            prev.last_state,
                            item_opt,
                            &merged_config,
                            placed_by_layer.get(&raw.layer),
                            upgrade_margin,
                        )
                    };

                    if can_upgrade {
                        self.transition_count = self.transition_count.saturating_add(1);
                        self.states.insert(
                            raw.id,
                            NodeHysteresisState {
                                last_state: chosen.placement_state,
                                last_rect: chosen.resolved_rect,
                                last_side: raw_side,
                                last_transition_ms: now_ms,
                            },
                        );
                    } else {
                        // 阻止升级：构造保持上一档位的候选矩形，并重检与同层已落位项及排除区的碰撞。
                        let held = hold_previous_tier(raw, prev, merged_config.safe_area, item_opt);
                        let held_is_valid = held.is_suspended()
                            || rect_fits_and_clear(
                                held.resolved_rect,
                                raw.id,
                                item_gap,
                                merged_config.safe_area,
                                &merged_config.exclusion_zones,
                                merged_config.default_gap,
                                placed_by_layer.get(&raw.layer),
                            );
                        if held_is_valid {
                            chosen = held;
                            let held_side = classify_displacement_side(
                                chosen.desired_rect,
                                chosen.resolved_rect,
                            );
                            self.states.insert(
                                raw.id,
                                NodeHysteresisState {
                                    last_state: chosen.placement_state,
                                    last_rect: chosen.resolved_rect,
                                    last_side: held_side.or(prev.last_side),
                                    last_transition_ms: prev.last_transition_ms,
                                },
                            );
                        } else {
                            // 回退旧槽位会产生重叠：优先守住无重叠不变量，接受本帧无冲突求解结果。
                            self.transition_count = self.transition_count.saturating_add(1);
                            self.states.insert(
                                raw.id,
                                NodeHysteresisState {
                                    last_state: chosen.placement_state,
                                    last_rect: chosen.resolved_rect,
                                    last_side: raw_side,
                                    last_transition_ms: now_ms,
                                },
                            );
                        }
                    }
                } else {
                    // 同档位：检查 `+16.0dp` 换边粘性，消除临界对称抖动（拖拽中节点跳过以保持跟手）。
                    let is_dragging = item_opt.is_some_and(|it| it.role == AvoidanceRole::Dragging);
                    let side_changed = !is_dragging
                        && raw_side.is_some()
                        && prev.last_side.is_some()
                        && raw_side != prev.last_side;
                    if side_changed
                        && !chosen.is_suspended()
                        && prev.last_rect.size == chosen.resolved_rect.size
                    {
                        let prev_still_clear = rect_fits_and_clear(
                            prev.last_rect,
                            raw.id,
                            item_gap,
                            merged_config.safe_area,
                            &merged_config.exclusion_zones,
                            merged_config.default_gap,
                            placed_by_layer.get(&raw.layer),
                        );
                        if prev_still_clear {
                            let prev_dist =
                                (prev.last_rect.origin - raw.desired_rect.origin).length();
                            let new_dist =
                                (chosen.resolved_rect.origin - raw.desired_rect.origin).length();
                            if prev_dist - new_dist < stickiness {
                                chosen.resolved_rect = prev.last_rect;
                                chosen.offset = prev.last_rect.origin - raw.desired_rect.origin;
                                chosen.displaced = chosen.offset.length() > 1e-3;
                            }
                        }
                    }

                    let final_side =
                        classify_displacement_side(chosen.desired_rect, chosen.resolved_rect);
                    self.states.insert(
                        raw.id,
                        NodeHysteresisState {
                            last_state: chosen.placement_state,
                            last_rect: chosen.resolved_rect,
                            last_side: final_side.or(prev.last_side),
                            last_transition_ms: prev.last_transition_ms,
                        },
                    );
                }
            } else {
                // 首次出现节点：登记初始状态，不计为状态震荡切换。
                self.states.insert(
                    raw.id,
                    NodeHysteresisState {
                        last_state: chosen.placement_state,
                        last_rect: chosen.resolved_rect,
                        last_side: raw_side,
                        last_transition_ms: now_ms,
                    },
                );
            }

            // 同步回写 `placed_by_layer`，确保后续低优先级节点看到的是本节点最终落位（或挂起释放）。
            sync_placed_entry(
                placed_by_layer.entry(chosen.layer).or_default(),
                chosen.id,
                chosen.is_suspended(),
                chosen.resolved_rect,
                item_gap,
            );
            filtered_slots[idx] = Some(chosen);
        }

        let filtered_items: Vec<AvoidanceSolvedItem> =
            filtered_slots.into_iter().flatten().collect();

        // 清理已退出求解列表的陈旧节点状态。
        self.states
            .retain(|id, _| filtered_items.iter().any(|it| it.id == *id));

        // 刷新同层 `Fixed` 硬障碍快照（仅采集 `AvoidanceRole::Fixed`，不把 `Dragging` 当硬障碍）。
        self.last_fixed_by_layer.clear();
        for solved in &filtered_items {
            if solved.is_suspended() {
                continue;
            }
            if let Some(item) = item_by_id.get(&solved.id)
                && item.role == AvoidanceRole::Fixed
                && !solved.resolved_rect.is_empty()
                && solved.resolved_rect.is_finite()
            {
                self.last_fixed_by_layer
                    .entry(solved.layer)
                    .or_default()
                    .push((solved.id, solved.resolved_rect));
            }
        }

        let solution = AvoidanceSolution {
            items: filtered_items,
        };

        let animating = self.animator.step(&solution, dt_sec, policy, self.resizing);

        AvoidanceSessionOutput {
            solution,
            animating,
        }
    }

    /// 只读无冲突升级探测：按 [`AvoidanceShrinkAxes`] 定向在可伸缩轴方向外扩 `upgrade_margin`，
    /// 校验节点升级至目标状态时是否具备足够安全余量且不与同层已落位项/排除区冲突。
    fn probe_upgrade_fits(
        &self,
        raw: &AvoidanceSolvedItem,
        _prev_state: AvoidancePlacementState,
        item: Option<&AvoidanceItem>,
        config: &AvoidanceLayoutConfig,
        layer_placed: Option<&Vec<(u64, Rect, f32)>>,
        upgrade_margin: f32,
    ) -> bool {
        if raw.overlapped || raw.is_suspended() {
            return false;
        }
        let item_gap = item
            .and_then(|it| it.min_gap)
            .unwrap_or(config.default_gap)
            .max(0.0);

        // 按 `AvoidanceShrinkAxes` 定向分配单轴或双轴外扩余量，
        // 避免满高（Horizontal）或满宽（Vertical）节点因非伸缩轴越界而永久无法恢复 Full。
        let axes = item.map_or(AvoidanceShrinkAxes::Both, |it| it.shrink_axes);
        let (margin_x, margin_y) = match axes {
            AvoidanceShrinkAxes::Horizontal => (upgrade_margin, 0.0),
            AvoidanceShrinkAxes::Vertical => (0.0, upgrade_margin),
            AvoidanceShrinkAxes::Both | AvoidanceShrinkAxes::None => {
                (upgrade_margin, upgrade_margin)
            }
        };

        let base = raw.resolved_rect;
        let probe_rect = Rect::new(
            base.origin.x - margin_x * 0.5,
            base.origin.y - margin_y * 0.5,
            base.width() + margin_x,
            base.height() + margin_y,
        );

        // 检查探测矩形是否完整位于安全区内（若安全区本身可容纳膨胀后尺寸，允许平移对齐安全区边缘）。
        let safe = config.safe_area;
        if probe_rect.width() > safe.width() + 1e-3 || probe_rect.height() > safe.height() + 1e-3 {
            return false;
        }
        let clamped_x = probe_rect.origin.x.clamp(
            safe.origin.x,
            (safe.max().x - probe_rect.width()).max(safe.origin.x),
        );
        let clamped_y = probe_rect.origin.y.clamp(
            safe.origin.y,
            (safe.max().y - probe_rect.height()).max(safe.origin.y),
        );
        let shifted_probe = Rect::new(
            clamped_x,
            clamped_y,
            probe_rect.width(),
            probe_rect.height(),
        );

        rect_fits_and_clear(
            shifted_probe,
            raw.id,
            item_gap,
            safe,
            &config.exclusion_zones,
            config.default_gap,
            layer_placed,
        )
    }
}

/// 求解顺序中的角色优先级排名：`Fixed(0) < Dragging(1) < Movable(2)`。
const fn role_sort_rank(role: AvoidanceRole) -> u8 {
    match role {
        AvoidanceRole::Fixed => 0,
        AvoidanceRole::Dragging => 1,
        AvoidanceRole::Movable => 2,
    }
}

/// 同步更新同层 `placed` 表中的单节点记录（挂起时移除，否则覆盖为最新落位矩形）。
fn sync_placed_entry(
    entries: &mut Vec<(u64, Rect, f32)>,
    id: u64,
    suspended: bool,
    rect: Rect,
    gap: f32,
) {
    if suspended {
        entries.retain(|&(entry_id, _, _)| entry_id != id);
    } else if let Some(existing) = entries.iter_mut().find(|(entry_id, _, _)| *entry_id == id) {
        existing.1 = rect;
        existing.2 = gap;
    } else {
        entries.push((id, rect, gap));
    }
}

/// 将四级落位状态映射为单调递增的降级等级（数值越大表示降级越深）。
const fn state_rank(state: AvoidancePlacementState) -> usize {
    match state {
        AvoidancePlacementState::Full => 0,
        AvoidancePlacementState::Shrunk => 1,
        AvoidancePlacementState::Degraded(idx) => 2 + idx,
        AvoidancePlacementState::Overlapped => 10,
        AvoidancePlacementState::AutoSuspended => 11,
    }
}

/// 根据相对期望位置的位移方向归类主要偏移侧。
fn classify_displacement_side(desired: Rect, resolved: Rect) -> Option<AvoidanceDirection> {
    let delta = resolved.origin - desired.origin;
    if delta.length() <= 1.0 {
        return None;
    }
    if delta.x.abs() >= delta.y.abs() {
        if delta.x < 0.0 {
            Some(AvoidanceDirection::Left)
        } else {
            Some(AvoidanceDirection::Right)
        }
    } else if delta.y < 0.0 {
        Some(AvoidanceDirection::Up)
    } else {
        Some(AvoidanceDirection::Down)
    }
}

/// 阻止升级时构造保持上一档位的输出条目。
fn hold_previous_tier(
    raw: &AvoidanceSolvedItem,
    prev: NodeHysteresisState,
    safe_area: Rect,
    item: Option<&AvoidanceItem>,
) -> AvoidanceSolvedItem {
    if matches!(prev.last_state, AvoidancePlacementState::AutoSuspended) {
        return AvoidanceSolvedItem {
            id: raw.id,
            layer: raw.layer,
            desired_rect: raw.desired_rect,
            resolved_rect: Rect::new(
                raw.desired_rect.origin.x,
                raw.desired_rect.origin.y,
                0.0,
                0.0,
            ),
            offset: Vec2::ZERO,
            displaced: false,
            overlapped: false,
            overlap_area: 0.0,
            placement_state: AvoidancePlacementState::AutoSuspended,
        };
    }

    // 保持上一档位尺寸，同时将位置平滑钳制至当前安全区内，防止窗口微调时越界。
    let held_w = match prev.last_state {
        AvoidancePlacementState::Degraded(idx) => item
            .and_then(|it| it.degraded_variants.get(idx))
            .map_or(prev.last_rect.width(), |sz| sz.x),
        _ => prev.last_rect.width(),
    }
    .min(safe_area.width().max(0.0));
    let held_h = match prev.last_state {
        AvoidancePlacementState::Degraded(idx) => item
            .and_then(|it| it.degraded_variants.get(idx))
            .map_or(prev.last_rect.height(), |sz| sz.y),
        _ => prev.last_rect.height(),
    }
    .min(safe_area.height().max(0.0));

    let max_x = (safe_area.max().x - held_w).max(safe_area.origin.x);
    let max_y = (safe_area.max().y - held_h).max(safe_area.origin.y);
    let x = prev.last_rect.origin.x.clamp(safe_area.origin.x, max_x);
    let y = prev.last_rect.origin.y.clamp(safe_area.origin.y, max_y);
    let resolved_rect = Rect::new(x, y, held_w, held_h);
    let offset = resolved_rect.origin - raw.desired_rect.origin;

    AvoidanceSolvedItem {
        id: raw.id,
        layer: raw.layer,
        desired_rect: raw.desired_rect,
        resolved_rect,
        offset,
        displaced: offset.length() > 1e-3,
        overlapped: false,
        overlap_area: 0.0,
        placement_state: prev.last_state,
    }
}

/// 校验矩形是否完整落在安全区内，且与全部跨层排除区及同层其他已落位节点无冲突。
fn rect_fits_and_clear(
    rect: Rect,
    self_id: u64,
    self_gap: f32,
    safe_area: Rect,
    exclusion_zones: &[ExclusionZone],
    default_gap: f32,
    layer_placed: Option<&Vec<(u64, Rect, f32)>>,
) -> bool {
    let eps = 1e-3;
    if rect.origin.x < safe_area.origin.x - eps
        || rect.origin.y < safe_area.origin.y - eps
        || rect.max().x > safe_area.max().x + eps
        || rect.max().y > safe_area.max().y + eps
    {
        return false;
    }

    for zone in exclusion_zones {
        if zone.rect.is_empty() || !zone.rect.is_finite() {
            continue;
        }
        let gap = zone.gap.unwrap_or(default_gap).max(self_gap).max(0.0);
        if rects_conflict_with_gap(rect, zone.rect, gap) {
            return false;
        }
    }

    if let Some(placed) = layer_placed {
        for &(other_id, other_rect, other_gap) in placed {
            if other_id == self_id || other_rect.is_empty() {
                continue;
            }
            let gap = self_gap.max(other_gap).max(0.0);
            if rects_conflict_with_gap(rect, other_rect, gap) {
                return false;
            }
        }
    }

    true
}

/// 判断两个矩形在包含 `gap` 最小安全间距时是否发生冲突。
fn rects_conflict_with_gap(a: Rect, b: Rect, gap: f32) -> bool {
    let g = gap.max(0.0);
    let expanded_b = Rect::new(
        b.origin.x - g,
        b.origin.y - g,
        b.width() + g * 2.0,
        b.height() + g * 2.0,
    );
    a.intersects(&expanded_b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_widgets::avoidance::OverflowPolicy;

    #[test]
    fn asymmetric_hysteresis_downgrades_immediately_and_gates_upgrade_by_margin_and_cooldown() {
        let mut session = AvoidanceSession::default();
        let item = AvoidanceItem::movable(
            1,
            AvoidanceLayerId::CHROME,
            10,
            Rect::new(0.0, 0.0, 200.0, 100.0),
        )
        .with_min_size(Vec2::new(100.0, 80.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Horizontal);

        // 帧 1：宽视口，完整落位。
        let wide_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 300.0, 200.0));
        let out1 = session.solve(
            core::slice::from_ref(&item),
            &wide_cfg,
            1_000,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        assert_eq!(
            out1.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Full
        );
        assert_eq!(session.transition_count(), 0);

        // 帧 2：视口收窄至 160dp，立即降级为 Shrunk（无需等待冷却）。
        let narrow_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 160.0, 200.0));
        let out2 = session.solve(
            core::slice::from_ref(&item),
            &narrow_cfg,
            1_016,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        assert_eq!(
            out2.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Shrunk
        );
        assert_eq!(session.transition_count(), 1);

        // 帧 3：视口恢复至 205dp（余量仅 5dp < 20dp）且冷却仅 50ms，禁止升级。
        let borderline_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 205.0, 200.0));
        let out3 = session.solve(
            core::slice::from_ref(&item),
            &borderline_cfg,
            1_066,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        assert_eq!(
            out3.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Shrunk
        );
        assert_eq!(session.transition_count(), 1);

        // 帧 4：时间已过 250ms，但余量仍仅 5dp < 20dp，依旧保持 Shrunk。
        let out4 = session.solve(
            core::slice::from_ref(&item),
            &borderline_cfg,
            1_300,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        assert_eq!(
            out4.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Shrunk
        );
        assert_eq!(session.transition_count(), 1);

        // 帧 5：视口恢复至 225dp（余量 25dp >= 20dp）且超过 200ms 冷却，允许升级回 Full。
        let ample_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 225.0, 200.0));
        let out5 = session.solve(
            &[item],
            &ample_cfg,
            1_300,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        assert_eq!(
            out5.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Full
        );
        assert_eq!(session.transition_count(), 2);
    }

    #[test]
    fn full_height_horizontal_shrink_item_upgrades_back_to_full() {
        let mut session = AvoidanceSession::default();
        // 高度贴满安全区（200dp），仅允许水平压缩的节点。
        let item = AvoidanceItem::movable(
            7,
            AvoidanceLayerId::CHROME,
            10,
            Rect::new(0.0, 0.0, 200.0, 200.0),
        )
        .with_min_size(Vec2::new(100.0, 200.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Horizontal);

        let wide_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 300.0, 200.0));
        let narrow_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 150.0, 200.0));
        let ample_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 230.0, 200.0));

        let _ = session.solve(
            core::slice::from_ref(&item),
            &wide_cfg,
            0,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        let shrunk = session.solve(
            core::slice::from_ref(&item),
            &narrow_cfg,
            16,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        assert_eq!(
            shrunk.solution.get(7).expect("item 7").placement_state,
            AvoidancePlacementState::Shrunk
        );

        // 仅水平轴增加余量（高度始终为 200dp 满高），冷却过后必须成功恢复 Full。
        let restored = session.solve(
            &[item],
            &ample_cfg,
            300,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        assert_eq!(
            restored.solution.get(7).expect("item 7").placement_state,
            AvoidancePlacementState::Full
        );
    }

    #[test]
    fn active_resize_locks_upgrades_until_resize_ends() {
        let mut session = AvoidanceSession::default();
        let item = AvoidanceItem::movable(
            2,
            AvoidanceLayerId::CHROME,
            10,
            Rect::new(0.0, 0.0, 200.0, 100.0),
        )
        .with_overflow_policy(OverflowPolicy::Suspend);

        let tight = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 120.0, 200.0));
        let ample = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 400.0, 200.0));

        // 活跃 resize 期间降级至 AutoSuspended。
        session.set_resizing(true);
        let _ = session.solve(
            core::slice::from_ref(&item),
            &ample,
            0,
            0.016,
            unbound_anim::MotionPolicy::reduced(),
        );
        let out_down = session.solve(
            core::slice::from_ref(&item),
            &tight,
            16,
            0.016,
            unbound_anim::MotionPolicy::reduced(),
        );
        assert_eq!(
            out_down.solution.get(2).expect("item 2").placement_state,
            AvoidancePlacementState::AutoSuspended
        );
        // 活跃 resize 期间动画必须瞬切（animating == false）。
        assert!(!out_down.animating);

        // 即使空间完全充足且过了 500ms，只要仍在 resize 中就禁止升级。
        let out_locked = session.solve(
            core::slice::from_ref(&item),
            &ample,
            600,
            0.016,
            unbound_anim::MotionPolicy::reduced(),
        );
        assert_eq!(
            out_locked.solution.get(2).expect("item 2").placement_state,
            AvoidancePlacementState::AutoSuspended
        );
        assert_eq!(session.transition_count(), 1);

        // 结束 resize 后，只读探测通过，立即恢复 Full。
        session.set_resizing(false);
        let out_restored = session.solve(
            &[item],
            &ample,
            616,
            0.016,
            unbound_anim::MotionPolicy::reduced(),
        );
        assert_eq!(
            out_restored
                .solution
                .get(2)
                .expect("item 2")
                .placement_state,
            AvoidancePlacementState::Full
        );
        assert_eq!(session.transition_count(), 2);
    }

    #[test]
    fn compute_safe_viewport_subtracts_bottom_and_top_exclusion_zones() {
        let mut session = AvoidanceSession::default();
        // 顶部 40dp 标题栏 + 底部 56dp 导航浮岛（距底 12dp，gap 8dp）。
        session.register_exclusion_zone(
            ExclusionZone::new(Rect::new(0.0, 0.0, 1280.0, 40.0)).with_gap(4.0),
        );
        session.register_exclusion_zone(
            ExclusionZone::new(Rect::new(300.0, 652.0, 680.0, 56.0)).with_gap(8.0),
        );

        let safe = session.compute_safe_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0), 8.0);
        assert!((safe.origin.y - 44.0).abs() < 1e-3);
        // 底部安全区应扣除 720 - 652 + 8 = 76dp，使 max.y = 644dp。
        assert!((safe.max().y - 644.0).abs() < 1e-3);
    }

    #[test]
    fn compute_safe_viewport_does_not_misclassify_corner_button_as_full_width_bar() {
        let mut session = AvoidanceSession::default();
        // 右下角 60x36 小按钮（w >= h 但宽远小于 35% 视口宽度），不得把整个视口底部切掉。
        session.register_exclusion_zone(
            ExclusionZone::new(Rect::new(1210.0, 676.0, 60.0, 36.0)).with_gap(8.0),
        );
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let safe = session.compute_safe_viewport(viewport, 8.0);
        assert_eq!(safe, viewport);
    }

    #[test]
    fn dual_track_exclusion_zones_clear_frame_zones_without_losing_persistent_ones() {
        let mut session = AvoidanceSession::default();
        let persistent = ExclusionZone::new(Rect::new(0.0, 0.0, 1280.0, 40.0)).with_gap(4.0);
        let frame_bar = ExclusionZone::new(Rect::new(200.0, 660.0, 880.0, 52.0)).with_gap(8.0);

        session.register_exclusion_zone(persistent);
        session.set_frame_exclusion_zones([frame_bar]);
        assert_eq!(session.exclusion_zones().len(), 2);

        // 下一帧声明式排除区为空时，仅清空帧级排除区，持久排除区完好保留。
        session.set_frame_exclusion_zones(core::iter::empty());
        assert_eq!(session.exclusion_zones(), &[persistent]);
        assert!(session.frame_exclusion_zones().is_empty());
        assert_eq!(session.persistent_exclusion_zones(), &[persistent]);
    }

    #[test]
    fn drag_barrier_snapshot_aggregates_safe_area_exclusions_and_same_layer_fixed_only() {
        let mut session = AvoidanceSession::default();
        let persistent = ExclusionZone::new(Rect::new(0.0, 0.0, 800.0, 36.0));
        let frame_zone = ExclusionZone::new(Rect::new(0.0, 560.0, 800.0, 40.0));
        session.register_exclusion_zone(persistent);
        session.set_frame_exclusion_zones([frame_zone]);

        let fixed_a = AvoidanceItem::fixed(
            1,
            AvoidanceLayerId::CHROME,
            100,
            Rect::new(10.0, 50.0, 120.0, 40.0),
        );
        let fixed_b = AvoidanceItem::fixed(
            2,
            AvoidanceLayerId::CHROME,
            90,
            Rect::new(650.0, 50.0, 120.0, 40.0),
        );
        let dragging = AvoidanceItem::dragging(
            3,
            AvoidanceLayerId::CHROME,
            Rect::new(300.0, 200.0, 100.0, 60.0),
        );
        let other_layer_fixed = AvoidanceItem::fixed(
            4,
            AvoidanceLayerId::POPUP,
            100,
            Rect::new(200.0, 200.0, 80.0, 80.0),
        );

        let safe = Rect::new(8.0, 8.0, 784.0, 584.0);
        let mut cfg = AvoidanceLayoutConfig::new(safe);
        cfg.default_gap = 10.0;
        let _ = session.solve(
            &[fixed_a, fixed_b, dragging, other_layer_fixed],
            &cfg,
            0,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );

        let snap = session.drag_barrier_snapshot(AvoidanceLayerId::CHROME, Some(1));
        assert_eq!(snap.safe_area, safe);
        assert!((snap.default_gap - 10.0).abs() < 1e-3);
        assert_eq!(snap.exclusion_zones, vec![persistent, frame_zone]);
        // 排除了 id=1、不包含 Dragging(id=3) 与跨层 Fixed(id=4)，仅剩 fixed_b(id=2)。
        assert_eq!(
            snap.fixed_obstacles,
            vec![Rect::new(650.0, 50.0, 120.0, 40.0)]
        );
        assert_eq!(snap.hard_obstacles().len(), 3);
    }

    #[test]
    fn hard_obstacles_preserves_custom_exclusion_zone_gap_with_zero_release_snapback() {
        let mut session = AvoidanceSession::default();
        let bottom_bar = ExclusionZone::new(Rect::new(0.0, 520.0, 800.0, 80.0)).with_gap(16.0);
        session.register_exclusion_zone(bottom_bar);

        let cfg = AvoidanceLayoutConfig::new(Rect::new(8.0, 8.0, 784.0, 584.0));
        let start = Rect::new(200.0, 360.0, 160.0, 60.0);
        let item = AvoidanceItem::dragging(10, AvoidanceLayerId::CHROME, start);
        let _ = session.solve(
            &[item],
            &cfg,
            0,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );

        let snap = session.drag_barrier_snapshot(AvoidanceLayerId::CHROME, Some(10));
        let hard = snap.hard_obstacles();
        assert_eq!(hard.len(), 1);
        // extra = 16.0 - 8.0 = 8.0，顶边应预外扩至 520.0 - 8.0 = 512.0。
        assert!((hard[0].origin.y - 512.0).abs() < 1e-3);

        // 沿 Y 轴拖入底栏：solve_drag_constraint 叠加 default_gap=8.0 后总留白恰好为 16.0（max.y <= 504.0）。
        let drag_res = unbound_widgets::avoidance::solve_drag_constraint(
            start,
            Vec2::new(200.0, 500.0),
            snap.safe_area,
            snap.default_gap,
            &hard,
            unbound_widgets::avoidance::DragBarrierPolicy::HardSlide,
        );
        assert!(drag_res.blocked_y);
        assert!(
            drag_res.rect.max().y <= 504.0 + 1e-3,
            "drag must stop 16dp above bottom bar, got {:?}",
            drag_res.rect
        );

        // 松手切回 Movable 提交给 AvoidanceSession：落位应零回弹。
        let released = AvoidanceItem::movable(10, AvoidanceLayerId::CHROME, 50, drag_res.rect);
        let after = session.solve(
            &[released],
            &cfg,
            16,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        let solved = after.solution.get(10).expect("solved released item");
        assert!(
            (solved.resolved_rect.origin - drag_res.rect.origin).length() < 1e-2,
            "release after custom-gap drag must have zero snap-back: drag={:?}, solved={:?}",
            drag_res.rect,
            solved.resolved_rect
        );
    }

    #[test]
    fn hysteresis_hold_never_overlaps_newly_placed_exclusion_or_sibling() {
        let mut session = AvoidanceSession::default();
        let mut cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 400.0, 300.0));
        cfg.default_gap = 8.0;
        let movable = AvoidanceItem::movable(
            1,
            AvoidanceLayerId::CHROME,
            10,
            Rect::new(10.0, 10.0, 200.0, 80.0),
        )
        .with_min_size(Vec2::new(100.0, 80.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Horizontal);

        // 帧 1：在窄视口下降级至 Shrunk，落位在 (0, 10, 150, 80)。
        let mut tight_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 150.0, 300.0));
        tight_cfg.default_gap = 8.0;
        let out1 = session.solve(
            core::slice::from_ref(&movable),
            &tight_cfg,
            0,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        let shrunk_rect = out1.solution.rect_of(1).expect("item 1");
        assert_eq!(
            out1.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Shrunk
        );

        // 帧 2（冷却期内 16ms）：视口放宽，但在旧 Shrunk 槽位出现一个新 Fixed 障碍。
        // 滞回不得把节点强行留在与新障碍重叠的旧槽位。
        let blocker = AvoidanceItem::fixed(2, AvoidanceLayerId::CHROME, 100, shrunk_rect);
        let out2 = session.solve(
            &[blocker, movable],
            &cfg,
            16,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        let final_rect = out2.solution.rect_of(1).expect("item 1");
        assert!(
            !rects_conflict_with_gap(final_rect, shrunk_rect, 8.0),
            "hysteresis hold must not overlap new obstacle: final={final_rect:?}, blocker={shrunk_rect:?}"
        );
    }

    #[test]
    fn side_stickiness_prevents_oscillation_under_small_perturbations() {
        let mut session = AvoidanceSession::default();
        let fixed = AvoidanceItem::fixed(
            10,
            AvoidanceLayerId::CHROME,
            100,
            Rect::new(150.0, 100.0, 100.0, 100.0),
        );
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 400.0, 300.0));

        // 帧 1：期望在 fixed 略偏左侧（148），避让向左侧滑移。
        let movable_left = AvoidanceItem::movable(
            11,
            AvoidanceLayerId::CHROME,
            50,
            Rect::new(148.0, 100.0, 80.0, 80.0),
        );
        let out1 = session.solve(
            &[fixed.clone(), movable_left],
            &cfg,
            0,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        let rect1 = out1.solution.rect_of(11).expect("item 11");
        assert!(rect1.max().x <= fixed.desired_rect.origin.x);

        // 帧 2：期望轻微右移 4dp（距离改善不足 16dp 粘性阈值），应保持在左侧避免抖动。
        let movable_perturbed = AvoidanceItem::movable(
            11,
            AvoidanceLayerId::CHROME,
            50,
            Rect::new(152.0, 100.0, 80.0, 80.0),
        );
        let out2 = session.solve(
            &[fixed, movable_perturbed],
            &cfg,
            16,
            0.016,
            unbound_anim::MotionPolicy::normal(),
        );
        let rect2 = out2.solution.rect_of(11).expect("item 11");
        assert!((rect2.origin.x - rect1.origin.x).abs() < 1e-3);
    }
}
