//! 视口级防震荡避让会话（`AvoidanceSession`）。
//!
//! 封装纯无状态四级渐进退让内核 [`LayeredAvoidanceSolver`] 与 [`AvoidanceRectAnimator`]，
//! 为视口内浮动 Chrome、HUD 与 `Flyout` 提供：
//! 1. **非对称滞回**：降级即时生效，升级必须跨越 `upgrade_margin`（默认 `20.0dp`）且满足
//!    `cooldown_ms`（默认 `200ms`）；
//! 2. **活跃缩放期锁定**：窗口处于连续 `resize` 期间只允许降级、禁止升级，并自动切换为
//!    动画瞬切模式避免控件滞后飞出安全区；
//! 3. **单向期望输入**：始终消费未受上帧压缩污染的 `desired_rect`，斩断布局-测量回环；
//! 4. **换边粘性惩罚**：同档位换边需相比上一帧侧位至少改善 `side_stickiness_dp`（默认 `16.0dp`）；
//! 5. **挂起态只读无冲突恢复探测**：处于 `AutoSuspended` 的节点不占 `placed` 空间，仅当以
//!    `desired_rect + upgrade_margin` 只读探测无冲突且不迫使同/高优先级节点降级时才恢复；
//! 6. **单向跨层 `ExclusionZone` 收集**：向下游 `place_adaptive_popup` 与求解器统一注入动态安全区。

use rustc_hash::FxHashMap;
use unbound_math::{Rect, Vec2};
use unbound_widgets::avoidance::{
    AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig,
    AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceSolution, AvoidanceSolvedItem,
    DEFAULT_AVOIDANCE_ANIMATION_SPEED, ExclusionZone, LayeredAvoidanceSolver,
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
    exclusion_zones: Vec<ExclusionZone>,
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
            exclusion_zones: Vec::new(),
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

    /// 清空本帧收集的单向跨层排除区列表。
    pub fn clear_exclusion_zones(&mut self) {
        self.exclusion_zones.clear();
    }

    /// 追加一条单向跨层排除区（忽略空或非有限矩形）。
    pub fn register_exclusion_zone(&mut self, zone: ExclusionZone) {
        if zone.rect.is_empty() || !zone.rect.is_finite() {
            return;
        }
        self.exclusion_zones.push(zone);
    }

    /// 批量替换单向跨层排除区列表。
    pub fn set_exclusion_zones(&mut self, zones: impl IntoIterator<Item = ExclusionZone>) {
        self.exclusion_zones.clear();
        for zone in zones {
            self.register_exclusion_zone(zone);
        }
    }

    /// 只读访问当前收集的单向跨层排除区列表。
    #[must_use]
    pub fn exclusion_zones(&self) -> &[ExclusionZone] {
        &self.exclusion_zones
    }

    /// 结合当前收集的单向跨层 `ExclusionZone`，从主视口扣减贴边安全区，
    /// 供 `place_adaptive_popup` 等浮层落位原语直接使用，替代手写底部/顶部魔数。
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
        for zone in &self.exclusion_zones {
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

            let wide_bar = r.width() >= vp_w * 0.35 || r.width() >= r.height();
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

    /// 清空全部滞回历史与动画缓存（用于页面重置或彻底重建场景）。
    pub fn clear(&mut self) {
        self.states.clear();
        self.animator.clear();
        self.exclusion_zones.clear();
        self.resizing = false;
    }

    /// 执行一次带非对称滞回、活跃 `resize` 锁、换边粘性与只读恢复探测的分层避让求解，
    /// 并同步步进 [`AvoidanceRectAnimator`]。
    pub fn solve(
        &mut self,
        items: &[AvoidanceItem],
        config: &AvoidanceLayoutConfig,
        now_ms: u64,
        dt_sec: f32,
        reduced_motion: bool,
    ) -> AvoidanceSessionOutput {
        // 合并配置自带排除区与会话级单向跨层排除区。
        let mut merged_config = config.clone();
        if !self.exclusion_zones.is_empty() {
            merged_config
                .exclusion_zones
                .extend(self.exclusion_zones.iter().copied());
        }

        // 单向期望输入：直接以原始 `items` 调用无状态纯求解内核。
        let raw_solution = LayeredAvoidanceSolver::solve(&merged_config, items);

        // 为只读无冲突探测与同层冲突检测建立索引。
        let item_by_id: FxHashMap<u64, &AvoidanceItem> =
            items.iter().map(|it| (it.id, it)).collect();

        let mut filtered_items: Vec<AvoidanceSolvedItem> =
            Vec::with_capacity(raw_solution.items.len());
        let mut placed_by_layer: FxHashMap<AvoidanceLayerId, Vec<(u64, Rect, f32)>> =
            FxHashMap::default();

        // 预先登记高优先级已稳定落位（未挂起）节点，便于后续做只读探测与侧位粘性验证。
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

        let upgrade_margin = self.config.upgrade_margin.max(0.0);
        let stickiness = self.config.side_stickiness_dp.max(0.0);

        for raw in &raw_solution.items {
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
                            item_by_id.get(&raw.id).copied(),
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
                        // 阻止升级：保持上一档位状态与安全矩形。
                        chosen = hold_previous_tier(
                            raw,
                            prev,
                            merged_config.safe_area,
                            item_by_id.get(&raw.id).copied(),
                        );
                    }
                } else {
                    // 同档位：检查 `+16.0dp` 换边粘性，消除临界对称抖动。
                    let side_changed = raw_side.is_some()
                        && prev.last_side.is_some()
                        && raw_side != prev.last_side;
                    if side_changed
                        && !chosen.is_suspended()
                        && prev.last_rect.size == chosen.resolved_rect.size
                    {
                        let item_gap = item_by_id
                            .get(&raw.id)
                            .and_then(|it| it.min_gap)
                            .unwrap_or(merged_config.default_gap)
                            .max(0.0);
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

            filtered_items.push(chosen);
        }

        // 清理已退出求解列表的陈旧节点状态。
        self.states
            .retain(|id, _| filtered_items.iter().any(|it| it.id == *id));

        let solution = AvoidanceSolution {
            items: filtered_items,
        };
        let animating = self
            .animator
            .step(&solution, dt_sec, reduced_motion, self.resizing);

        AvoidanceSessionOutput {
            solution,
            animating,
        }
    }

    /// 只读无冲突升级探测：校验节点升级至目标状态时是否具备至少 `upgrade_margin` 的安全余量。
    fn probe_upgrade_fits(
        &self,
        raw: &AvoidanceSolvedItem,
        prev_state: AvoidancePlacementState,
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

        // 构造带 `upgrade_margin` 余量膨胀的只读探测矩形。
        let half = upgrade_margin * 0.5;
        let probe_rect = if matches!(prev_state, AvoidancePlacementState::AutoSuspended) {
            // 挂起态恢复探测：使用完整期望尺寸 + upgrade_margin，对当前已落位节点做只读无冲突检查。
            let base = raw.resolved_rect;
            Rect::new(
                base.origin.x - half,
                base.origin.y - half,
                base.width() + upgrade_margin,
                base.height() + upgrade_margin,
            )
        } else {
            // Shrunk / Degraded 升级：目标尺寸外扩 upgrade_margin 仍须落在安全区内且无冲突。
            let base = raw.resolved_rect;
            Rect::new(
                base.origin.x - half,
                base.origin.y - half,
                base.width() + upgrade_margin,
                base.height() + upgrade_margin,
            )
        };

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
    use unbound_widgets::avoidance::{AvoidanceShrinkAxes, OverflowPolicy};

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
        let out1 = session.solve(core::slice::from_ref(&item), &wide_cfg, 1_000, 0.016, true);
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
            true,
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
            true,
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
            true,
        );
        assert_eq!(
            out4.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Shrunk
        );
        assert_eq!(session.transition_count(), 1);

        // 帧 5：视口恢复至 225dp（余量 25dp >= 20dp）且超过 200ms 冷却，允许升级回 Full。
        let ample_cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 225.0, 200.0));
        let out5 = session.solve(&[item], &ample_cfg, 1_300, 0.016, true);
        assert_eq!(
            out5.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Full
        );
        assert_eq!(session.transition_count(), 2);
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
        let _ = session.solve(core::slice::from_ref(&item), &ample, 0, 0.016, false);
        let out_down = session.solve(core::slice::from_ref(&item), &tight, 16, 0.016, false);
        assert_eq!(
            out_down.solution.get(2).expect("item 2").placement_state,
            AvoidancePlacementState::AutoSuspended
        );
        // 活跃 resize 期间动画必须瞬切（animating == false）。
        assert!(!out_down.animating);

        // 即使空间完全充足且过了 500ms，只要仍在 resize 中就禁止升级。
        let out_locked = session.solve(core::slice::from_ref(&item), &ample, 600, 0.016, false);
        assert_eq!(
            out_locked.solution.get(2).expect("item 2").placement_state,
            AvoidancePlacementState::AutoSuspended
        );
        assert_eq!(session.transition_count(), 1);

        // 结束 resize 后，只读探测通过，立即恢复 Full。
        session.set_resizing(false);
        let out_restored = session.solve(&[item], &ample, 616, 0.016, false);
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
        let out1 = session.solve(&[fixed.clone(), movable_left], &cfg, 0, 0.016, true);
        let rect1 = out1.solution.rect_of(11).expect("item 11");
        assert!(rect1.max().x <= fixed.desired_rect.origin.x);

        // 帧 2：期望轻微右移 4dp（距离改善不足 16dp 粘性阈值），应保持在左侧避免抖动。
        let movable_perturbed = AvoidanceItem::movable(
            11,
            AvoidanceLayerId::CHROME,
            50,
            Rect::new(152.0, 100.0, 80.0, 80.0),
        );
        let out2 = session.solve(&[fixed, movable_perturbed], &cfg, 16, 0.016, true);
        let rect2 = out2.solution.rect_of(11).expect("item 11");
        assert!((rect2.origin.x - rect1.origin.x).abs() < 1e-3);
    }
}
