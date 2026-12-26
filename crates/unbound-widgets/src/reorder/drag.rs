use unbound_math::{Rect, Vec2};
use unbound_workspace::{
    DEFAULT_GUARD_REORDER_DRAG_START_DP, DragGuardCancelReason, DragGuardConfig, DragGuardPhase,
    DragGuardProfile, DragGuardSession, DragGuardVisualState, DragSessionArbitrator, DropEffect,
    DropResponse, DropSafetyClass, DropTargetId,
};

pub const REORDER_DRAG_THRESHOLD_DP: f32 = DEFAULT_GUARD_REORDER_DRAG_START_DP as f32;

pub const REORDER_DROP_BEFORE_RATIO: f32 = 0.25;

pub const REORDER_DROP_AFTER_RATIO: f32 = 0.75;

pub const REORDER_AUTO_SCROLL_EDGE_DP: f32 = 24.0;

pub const REORDER_AUTO_SCROLL_MAX_SPEED_DP_PER_SEC: f32 = 360.0;

pub const REORDER_INSERTION_LINE_THICKNESS_DP: f32 = 2.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReorderAxis {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReorderMoveDirection {
    Up,
    Down,
    Top,
    Bottom,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DropPlacement {
    Before,
    IntoGroup,
    After,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinearDropPosition {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderDropTarget {
    pub target_id: String,
    pub placement: DropPlacement,
}

impl ReorderDropTarget {
    #[must_use]
    pub fn new(target_id: impl Into<String>, placement: DropPlacement) -> Self {
        Self {
            target_id: target_id.into(),
            placement,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DragPhase {
    #[default]
    Idle,
    Pending,
    Dragging,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DragUpdate {
    Idle,
    Pending,
    StartedDragging,
    Dragging,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragFinish {
    None,
    Click {
        item_id: String,
    },
    Drop {
        source_id: String,
        target: Option<ReorderDropTarget>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReorderDragSession {
    phase: DragPhase,
    source_id: Option<String>,
    press_origin: Vec2,
    current_pointer: Vec2,
    axis: ReorderAxis,
    drop_target: Option<ReorderDropTarget>,
    guard: DragGuardSession,
    last_cancel_reason: Option<DragGuardCancelReason>,
    drop_commit_revision: u64,
}

impl Default for ReorderDragSession {
    fn default() -> Self {
        Self::new(ReorderAxis::Vertical)
    }
}

impl ReorderDragSession {
    #[must_use]
    pub const fn new(axis: ReorderAxis) -> Self {
        Self {
            phase: DragPhase::Idle,
            source_id: None,
            press_origin: Vec2::new(0.0, 0.0),
            current_pointer: Vec2::new(0.0, 0.0),
            axis,
            drop_target: None,
            guard: DragGuardSession::new(),
            last_cancel_reason: None,
            drop_commit_revision: 0,
        }
    }

    #[must_use]
    pub fn with_threshold(axis: ReorderAxis, threshold_dp: f32) -> Self {
        let config = DragGuardConfig::default().with_reorder_drag_start_dp(f64::from(threshold_dp));
        Self::with_guard_config(axis, config)
    }

    #[must_use]
    pub fn with_guard_config(axis: ReorderAxis, config: DragGuardConfig) -> Self {
        Self {
            guard: DragGuardSession::with_config(config.sanitized()),
            ..Self::new(axis)
        }
    }

    #[must_use]
    pub const fn guard_session(&self) -> &DragGuardSession {
        &self.guard
    }

    #[must_use]
    pub fn guard_visual_state(&self, now_ms: u64) -> Option<DragGuardVisualState> {
        self.guard.visual_state(now_ms)
    }

    #[must_use]
    pub const fn last_cancel_reason(&self) -> Option<DragGuardCancelReason> {
        self.last_cancel_reason
    }

    #[must_use]
    pub const fn axis(&self) -> ReorderAxis {
        self.axis
    }

    #[must_use]
    pub const fn threshold_dp(&self) -> f32 {
        self.guard.config().reorder_drag_start_dp() as f32
    }

    #[must_use]
    pub const fn phase(&self) -> DragPhase {
        self.phase
    }

    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        matches!(self.phase, DragPhase::Dragging)
    }

    #[must_use]
    pub const fn is_pending(&self) -> bool {
        matches!(self.phase, DragPhase::Pending)
    }

    #[must_use]
    pub fn source_id(&self) -> Option<&str> {
        self.source_id.as_deref()
    }

    #[must_use]
    pub const fn press_origin(&self) -> Vec2 {
        self.press_origin
    }

    #[must_use]
    pub const fn current_pointer(&self) -> Vec2 {
        self.current_pointer
    }

    #[must_use]
    pub const fn drop_target(&self) -> Option<&ReorderDropTarget> {
        self.drop_target.as_ref()
    }

    pub fn begin_press_at(&mut self, source_id: impl Into<String>, pointer: Vec2, now_ms: u64) {
        self.phase = DragPhase::Pending;
        self.source_id = Some(source_id.into());
        self.press_origin = pointer;
        self.current_pointer = pointer;
        self.drop_target = None;
        self.last_cancel_reason = None;
        let _ = self.guard.begin_pointer_down(
            DragGuardProfile::LayoutReorder,
            [f64::from(pointer.x), f64::from(pointer.y)],
            now_ms,
            1,
            None,
            None,
        );
    }

    pub fn update_pointer_at(&mut self, pointer: Vec2, now_ms: u64) -> DragUpdate {
        if self.phase == DragPhase::Idle {
            return DragUpdate::Idle;
        }
        self.current_pointer = pointer;
        let guard_phase = self
            .guard
            .on_pointer_move([f64::from(pointer.x), f64::from(pointer.y)], now_ms);
        match self.phase {
            DragPhase::Idle => DragUpdate::Idle,
            DragPhase::Pending => {
                if matches!(guard_phase, DragGuardPhase::Arming | DragGuardPhase::Armed) {
                    self.phase = DragPhase::Dragging;
                    DragUpdate::StartedDragging
                } else {
                    DragUpdate::Pending
                }
            }
            DragPhase::Dragging => DragUpdate::Dragging,
        }
    }

    pub fn set_drop_target(&mut self, target: Option<ReorderDropTarget>) {
        if self.phase == DragPhase::Dragging {
            self.drop_target = target;
        }
    }

    pub fn cancel(&mut self) -> bool {
        let was_active = self.phase != DragPhase::Idle || self.guard.is_dragging();
        if was_active {
            self.last_cancel_reason = Some(self.guard.cancel());
        } else {
            let _ = self.guard.cancel();
        }
        self.phase = DragPhase::Idle;
        self.source_id = None;
        self.drop_target = None;
        was_active
    }

    pub fn cancel_with_arbitrator(&mut self, arbitrator: &mut DragSessionArbitrator) -> bool {
        let was_active = self.phase != DragPhase::Idle || self.guard.is_dragging();
        let _ = self.guard.cancel_with_arbitrator(arbitrator);
        if was_active {
            self.last_cancel_reason = Some(DragGuardCancelReason::ExplicitCancel);
        }
        self.phase = DragPhase::Idle;
        self.source_id = None;
        self.drop_target = None;
        was_active
    }

    pub fn finish_pointer_up_at(&mut self, now_ms: u64) -> DragFinish {
        let phase = self.phase;
        let source_id = self.source_id.take();
        let drop_target = self.drop_target.take();
        self.phase = DragPhase::Idle;

        match (phase, source_id) {
            (DragPhase::Pending, Some(item_id)) => {
                let _ = self.guard.cancel();
                DragFinish::Click { item_id }
            }
            (DragPhase::Dragging, Some(source_id)) => {
                let Some(target) = drop_target else {
                    let _ = self.guard.cancel();
                    return DragFinish::Drop {
                        source_id,
                        target: None,
                    };
                };
                let target_id = DropTargetId::new(1);
                let response = DropResponse::Accept {
                    effect: DropEffect::Move,
                    target_label: target.target_id.clone(),
                    highlight_rect: None,
                    safety: DropSafetyClass::InteractiveMenu,
                };
                let verdict = self.guard.evaluate_release(
                    [
                        f64::from(self.current_pointer.x),
                        f64::from(self.current_pointer.y),
                    ],
                    Some(target_id),
                    &response,
                    now_ms,
                );
                if verdict.is_commit() {
                    self.last_cancel_reason = None;
                    self.drop_commit_revision = self.drop_commit_revision.saturating_add(1);
                    DragFinish::Drop {
                        source_id,
                        target: Some(target),
                    }
                } else {
                    self.last_cancel_reason = verdict.cancel_reason();
                    DragFinish::Drop {
                        source_id,
                        target: None,
                    }
                }
            }
            _ => {
                let _ = self.guard.cancel();
                DragFinish::None
            }
        }
    }

    #[must_use]
    pub const fn drop_commit_revision(&self) -> u64 {
        self.drop_commit_revision
    }

    #[must_use]
    pub const fn layout_transition_suppression(
        &self,
        persisted_revision: u64,
    ) -> crate::layout_transition::ReorderSuppressionSignal {
        crate::layout_transition::ReorderSuppressionSignal::from_drag_session(
            self,
            persisted_revision,
        )
    }
}

#[must_use]
pub fn compute_drop_placement(
    pointer_axis_pos: f32,
    target_start: f32,
    target_extent: f32,
    allow_into_group: bool,
) -> DropPlacement {
    if !pointer_axis_pos.is_finite()
        || !target_start.is_finite()
        || !target_extent.is_finite()
        || target_extent <= 0.0
    {
        return DropPlacement::After;
    }

    let ratio = ((pointer_axis_pos - target_start) / target_extent).clamp(0.0, 1.0);
    if allow_into_group {
        if ratio < REORDER_DROP_BEFORE_RATIO {
            DropPlacement::Before
        } else if ratio <= REORDER_DROP_AFTER_RATIO {
            DropPlacement::IntoGroup
        } else {
            DropPlacement::After
        }
    } else if ratio < 0.5 {
        DropPlacement::Before
    } else {
        DropPlacement::After
    }
}

#[must_use]
pub fn compute_drop_placement_in_rect(
    pointer: Vec2,
    target_rect: Rect,
    axis: ReorderAxis,
    allow_into_group: bool,
) -> DropPlacement {
    match axis {
        ReorderAxis::Vertical => compute_drop_placement(
            pointer.y,
            target_rect.origin.y,
            target_rect.size.y,
            allow_into_group,
        ),
        ReorderAxis::Horizontal => compute_drop_placement(
            pointer.x,
            target_rect.origin.x,
            target_rect.size.x,
            allow_into_group,
        ),
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ReorderAutoScrollConfig {
    pub edge_zone_dp: f32,
    pub max_speed_dp_per_sec: f32,
}

impl Default for ReorderAutoScrollConfig {
    fn default() -> Self {
        Self {
            edge_zone_dp: REORDER_AUTO_SCROLL_EDGE_DP,
            max_speed_dp_per_sec: REORDER_AUTO_SCROLL_MAX_SPEED_DP_PER_SEC,
        }
    }
}

#[must_use]
pub fn compute_edge_auto_scroll_velocity(
    pointer_axis_pos: f32,
    viewport_start: f32,
    viewport_extent: f32,
    config: ReorderAutoScrollConfig,
) -> f32 {
    if !pointer_axis_pos.is_finite()
        || !viewport_start.is_finite()
        || !viewport_extent.is_finite()
        || !config.edge_zone_dp.is_finite()
        || !config.max_speed_dp_per_sec.is_finite()
        || viewport_extent <= 0.0
        || config.edge_zone_dp <= 0.0
        || config.max_speed_dp_per_sec <= 0.0
    {
        return 0.0;
    }

    let viewport_end = viewport_start + viewport_extent;
    if pointer_axis_pos < viewport_start || pointer_axis_pos > viewport_end {
        return 0.0;
    }

    let effective_edge = config.edge_zone_dp.min(viewport_extent * 0.5);
    if effective_edge <= 0.0 {
        return 0.0;
    }

    let dist_from_start = pointer_axis_pos - viewport_start;
    if dist_from_start < effective_edge {
        let factor = ((effective_edge - dist_from_start) / effective_edge).clamp(0.0, 1.0);
        return -factor * config.max_speed_dp_per_sec;
    }

    let dist_from_end = viewport_end - pointer_axis_pos;
    if dist_from_end < effective_edge {
        let factor = ((effective_edge - dist_from_end) / effective_edge).clamp(0.0, 1.0);
        return factor * config.max_speed_dp_per_sec;
    }

    0.0
}

#[must_use]
pub fn compute_edge_auto_scroll_delta(
    pointer_axis_pos: f32,
    viewport_start: f32,
    viewport_extent: f32,
    dt_secs: f32,
    config: ReorderAutoScrollConfig,
) -> f32 {
    if !dt_secs.is_finite() || dt_secs <= 0.0 {
        return 0.0;
    }
    compute_edge_auto_scroll_velocity(pointer_axis_pos, viewport_start, viewport_extent, config)
        * dt_secs
}
