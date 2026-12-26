use rustc_hash::FxHashMap;
use unbound_math::{Rect, Vec2};
use unbound_widgets::avoidance::{
    AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig,
    AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceRole, AvoidanceShrinkAxes,
    AvoidanceSolution, AvoidanceSolvedItem, DEFAULT_AVOIDANCE_ANIMATION_SPEED,
    DEFAULT_AVOIDANCE_GAP, ExclusionZone, LayeredAvoidanceSolver,
};

pub const DEFAULT_UPGRADE_MARGIN_DP: f32 = 20.0;
pub const DEFAULT_UPGRADE_COOLDOWN_MS: u64 = 200;
pub const DEFAULT_SIDE_STICKINESS_DP: f32 = 16.0;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AvoidanceSessionConfig {
    pub upgrade_margin: f32,
    pub cooldown_ms: u64,
    pub side_stickiness_dp: f32,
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

#[derive(Clone, Debug, PartialEq)]
pub struct DragBarrierSnapshot {
    pub safe_area: Rect,
    pub default_gap: f32,
    pub exclusion_zones: Vec<ExclusionZone>,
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

#[derive(Copy, Clone, Debug, PartialEq)]
struct NodeHysteresisState {
    last_state: AvoidancePlacementState,
    last_rect: Rect,
    last_side: Option<AvoidanceDirection>,
    last_transition_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AvoidanceSessionOutput {
    pub solution: AvoidanceSolution,
    pub animating: bool,
}

#[derive(Clone, Debug)]
pub struct AvoidanceSession {
    config: AvoidanceSessionConfig,
    states: FxHashMap<u64, NodeHysteresisState>,
    animator: AvoidanceRectAnimator,
    persistent_exclusion_zones: Vec<ExclusionZone>,
    frame_exclusion_zones: Vec<ExclusionZone>,
    merged_exclusion_zones: Vec<ExclusionZone>,
    last_config_exclusions: Vec<ExclusionZone>,
    last_safe_area: Rect,
    last_default_gap: f32,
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

    #[must_use]
    pub const fn config(&self) -> AvoidanceSessionConfig {
        self.config
    }

    pub fn set_config(&mut self, config: AvoidanceSessionConfig) {
        self.config = config;
    }

    pub fn set_resizing(&mut self, resizing: bool) {
        self.resizing = resizing;
    }

    #[must_use]
    pub const fn is_resizing(&self) -> bool {
        self.resizing
    }

    pub fn clear_exclusion_zones(&mut self) {
        self.persistent_exclusion_zones.clear();
        self.rebuild_merged_exclusion_zones();
    }

    pub fn register_exclusion_zone(&mut self, zone: ExclusionZone) {
        if zone.rect.is_empty() || !zone.rect.is_finite() {
            return;
        }
        self.persistent_exclusion_zones.push(zone);
        self.rebuild_merged_exclusion_zones();
    }

    pub fn set_exclusion_zones(&mut self, zones: impl IntoIterator<Item = ExclusionZone>) {
        self.persistent_exclusion_zones.clear();
        for zone in zones {
            if !zone.rect.is_empty() && zone.rect.is_finite() {
                self.persistent_exclusion_zones.push(zone);
            }
        }
        self.rebuild_merged_exclusion_zones();
    }

    pub fn clear_frame_exclusion_zones(&mut self) {
        self.frame_exclusion_zones.clear();
        self.rebuild_merged_exclusion_zones();
    }

    pub fn set_frame_exclusion_zones(&mut self, zones: impl IntoIterator<Item = ExclusionZone>) {
        self.frame_exclusion_zones.clear();
        for zone in zones {
            if !zone.rect.is_empty() && zone.rect.is_finite() {
                self.frame_exclusion_zones.push(zone);
            }
        }
        self.rebuild_merged_exclusion_zones();
    }

    #[must_use]
    pub fn persistent_exclusion_zones(&self) -> &[ExclusionZone] {
        &self.persistent_exclusion_zones
    }

    #[must_use]
    pub fn frame_exclusion_zones(&self) -> &[ExclusionZone] {
        &self.frame_exclusion_zones
    }

    #[must_use]
    pub fn exclusion_zones(&self) -> &[ExclusionZone] {
        &self.merged_exclusion_zones
    }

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

    #[must_use]
    pub const fn transition_count(&self) -> u64 {
        self.transition_count
    }

    pub fn reset_transition_count(&mut self) {
        self.transition_count = 0;
    }

    #[must_use]
    pub fn animated_rect_of(&self, id: u64) -> Option<Rect> {
        self.animator.rect_of(id)
    }

    #[must_use]
    pub const fn animator(&self) -> &AvoidanceRectAnimator {
        &self.animator
    }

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

    pub fn solve(
        &mut self,
        items: &[AvoidanceItem],
        config: &AvoidanceLayoutConfig,
        now_ms: u64,
        dt_sec: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> AvoidanceSessionOutput {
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

        let raw_solution = LayeredAvoidanceSolver::solve(&merged_config, items);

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

        self.states
            .retain(|id, _| filtered_items.iter().any(|it| it.id == *id));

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

const fn role_sort_rank(role: AvoidanceRole) -> u8 {
    match role {
        AvoidanceRole::Fixed => 0,
        AvoidanceRole::Dragging => 1,
        AvoidanceRole::Movable => 2,
    }
}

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

const fn state_rank(state: AvoidancePlacementState) -> usize {
    match state {
        AvoidancePlacementState::Full => 0,
        AvoidancePlacementState::Shrunk => 1,
        AvoidancePlacementState::Degraded(idx) => 2 + idx,
        AvoidancePlacementState::Overlapped => 10,
        AvoidancePlacementState::AutoSuspended => 11,
    }
}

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
        assert!(!out_down.animating);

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
        session.register_exclusion_zone(
            ExclusionZone::new(Rect::new(0.0, 0.0, 1280.0, 40.0)).with_gap(4.0),
        );
        session.register_exclusion_zone(
            ExclusionZone::new(Rect::new(300.0, 652.0, 680.0, 56.0)).with_gap(8.0),
        );

        let safe = session.compute_safe_viewport(Rect::new(0.0, 0.0, 1280.0, 720.0), 8.0);
        assert!((safe.origin.y - 44.0).abs() < 1e-3);
        assert!((safe.max().y - 644.0).abs() < 1e-3);
    }

    #[test]
    fn compute_safe_viewport_does_not_misclassify_corner_button_as_full_width_bar() {
        let mut session = AvoidanceSession::default();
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
        assert!((hard[0].origin.y - 512.0).abs() < 1e-3);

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
