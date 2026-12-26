use std::fmt;
use std::sync::Arc;

use unbound_anim::{
    CollapsiblePaneAnimator, GhostPolicy, MotionCategory, MotionPolicy, MotionToken,
    PresenceMotion, PresenceMotionOptions, PresenceSuppressionReason,
};
use unbound_math::Rect;
use unbound_widgets::{DrawerSide, SplitPaneDesc, SplitSide, TreeViewState};
use unbound_workspace::SplitOrientation;

use crate::DirtyFlags;
use crate::presence::{GhostSnapshotPayload, OrientationCrossFadeState};

const SPLIT_FIRST_KEY_MASK: u64 = 0x5350_4C54_5F31u64;

const SPLIT_SPACER_KEY_MASK: u64 = 0x5350_4C54_5F47u64;

const SPLIT_SECOND_KEY_MASK: u64 = 0x5350_4C54_5F32u64;

const SPLIT_INNER_KEY_MASK: u64 = 0x5350_4C54_5F49u64;

const SIDE_PANE_SLOT_KEY_MASK: u64 = 0x5349_4445_5F53u64;

const SIDE_PANE_INNER_KEY_MASK: u64 = 0x5349_4445_5F49u64;

const TRANSITION_MIN_OPACITY: f32 = 0.65;

const SETTLED_EPSILON: f32 = 1e-5;

#[must_use]
pub const fn collapsible_split_first_key(key: u64) -> u64 {
    key ^ SPLIT_FIRST_KEY_MASK
}

#[must_use]
pub const fn collapsible_split_spacer_key(key: u64) -> u64 {
    key ^ SPLIT_SPACER_KEY_MASK
}

#[must_use]
pub const fn collapsible_split_second_key(key: u64) -> u64 {
    key ^ SPLIT_SECOND_KEY_MASK
}

#[must_use]
pub const fn collapsible_split_inner_key(key: u64) -> u64 {
    key ^ SPLIT_INNER_KEY_MASK
}

#[must_use]
pub const fn collapsible_side_pane_slot_key(key: u64) -> u64 {
    key ^ SIDE_PANE_SLOT_KEY_MASK
}

#[must_use]
pub const fn collapsible_side_pane_inner_key(key: u64) -> u64 {
    key ^ SIDE_PANE_INNER_KEY_MASK
}

pub type CollapsiblePaneSettledCallback = Arc<dyn Fn(bool) + Send + Sync>;

#[derive(Clone, Default)]
pub struct CollapsiblePaneOptions {
    pub appear_on_mount: bool,
    pub collapsed_extent: f32,
    pub ghost_policy: GhostPolicy,
    pub external_viewport: bool,
    pub on_settled: Option<CollapsiblePaneSettledCallback>,
}

impl fmt::Debug for CollapsiblePaneOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollapsiblePaneOptions")
            .field("appear_on_mount", &self.appear_on_mount)
            .field("collapsed_extent", &self.collapsed_extent)
            .field("ghost_policy", &self.ghost_policy)
            .field("external_viewport", &self.external_viewport)
            .field("has_on_settled", &self.on_settled.is_some())
            .finish()
    }
}

impl CollapsiblePaneOptions {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn with_appear_on_mount(mut self, appear_on_mount: bool) -> Self {
        self.appear_on_mount = appear_on_mount;
        self
    }

    #[must_use]
    pub fn with_collapsed_extent(mut self, collapsed_extent: f32) -> Self {
        self.collapsed_extent = sanitize_non_negative(collapsed_extent);
        self
    }

    #[must_use]
    pub const fn with_ghost_policy(mut self, ghost_policy: GhostPolicy) -> Self {
        self.ghost_policy = ghost_policy;
        self
    }

    #[must_use]
    pub const fn with_external_viewport(mut self, external_viewport: bool) -> Self {
        self.external_viewport = external_viewport;
        self
    }

    #[must_use]
    pub const fn effective_ghost_policy(&self) -> GhostPolicy {
        if self.external_viewport && matches!(self.ghost_policy, GhostPolicy::Snapshot) {
            GhostPolicy::ShellPlaceholder
        } else {
            self.ghost_policy
        }
    }

    #[must_use]
    pub fn with_on_settled(mut self, callback: impl Fn(bool) + Send + Sync + 'static) -> Self {
        self.on_settled = Some(Arc::new(callback));
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CollapsiblePaneMode {
    #[default]
    Push,
    Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapsibleSplitConfig {
    pub side: SplitSide,
    pub collapsed_extent: f32,
}

impl Default for CollapsibleSplitConfig {
    fn default() -> Self {
        Self {
            side: SplitSide::First,
            collapsed_extent: 0.0,
        }
    }
}

impl CollapsibleSplitConfig {
    #[must_use]
    pub const fn new(side: SplitSide) -> Self {
        Self {
            side,
            collapsed_extent: 0.0,
        }
    }

    #[must_use]
    pub fn with_collapsed_extent(mut self, collapsed_extent: f32) -> Self {
        self.collapsed_extent = sanitize_non_negative(collapsed_extent);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapsibleSplitGeometry {
    pub side: SplitSide,
    pub mount_collapsible: bool,
    pub mount_first: bool,
    pub mount_second: bool,
    pub transitioning: bool,
    pub progress: f32,
    pub target_extent: f32,
    pub collapsed_extent: f32,
    pub slot_extent: f32,
    pub inner_axial_offset: f32,
    pub pane_opacity: f32,
    pub first_slot_rect: Rect,
    pub gutter_rect: Rect,
    pub second_rect: Rect,
}

impl CollapsibleSplitGeometry {
    #[must_use]
    pub const fn collapsible_slot_rect(&self) -> Rect {
        match self.side {
            SplitSide::First => self.first_slot_rect,
            SplitSide::Second => self.second_rect,
        }
    }

    #[must_use]
    pub const fn main_rect(&self) -> Rect {
        match self.side {
            SplitSide::First => self.second_rect,
            SplitSide::Second => self.first_slot_rect,
        }
    }
}

#[must_use]
pub fn compute_collapsible_split_geometry(
    desc: &SplitPaneDesc,
    effective_ratio: f32,
    animator: &CollapsiblePaneAnimator,
    config: CollapsibleSplitConfig,
) -> CollapsibleSplitGeometry {
    let rect = desc.rect;
    let is_horizontal = desc.is_horizontal();
    let total_extent = if is_horizontal {
        rect.width().max(0.0)
    } else {
        rect.height().max(0.0)
    };
    let handle_size = if total_extent <= 0.0 {
        0.0
    } else {
        desc.handle_size.clamp(0.0, total_extent)
    };
    let available = (total_extent - handle_size).max(0.0);
    let ratio = desc.clamp_ratio(effective_ratio);
    let target_extent = match config.side {
        SplitSide::First => (available * ratio).max(0.0),
        SplitSide::Second => (available * (1.0 - ratio)).max(0.0),
    };
    let collapsed_extent = sanitize_non_negative(config.collapsed_extent).min(target_extent);
    let has_compact_collapsed = collapsed_extent > 0.0;
    let progress = animator.progress().clamp(0.0, 1.0);
    let mount_collapsible = has_compact_collapsed || animator.should_mount_content();

    if !mount_collapsible {
        let (first_slot_rect, gutter_rect, second_rect) = match config.side {
            SplitSide::First => {
                let zero = if is_horizontal {
                    Rect::new(rect.origin.x, rect.origin.y, 0.0, rect.height())
                } else {
                    Rect::new(rect.origin.x, rect.origin.y, rect.width(), 0.0)
                };
                (zero, zero, rect)
            }
            SplitSide::Second => {
                let zero = if is_horizontal {
                    Rect::new(rect.max().x, rect.origin.y, 0.0, rect.height())
                } else {
                    Rect::new(rect.origin.x, rect.max().y, rect.width(), 0.0)
                };
                (rect, zero, zero)
            }
        };
        let inner_axial_offset = match config.side {
            SplitSide::First => -target_extent,
            SplitSide::Second => 0.0,
        };
        return CollapsibleSplitGeometry {
            side: config.side,
            mount_collapsible: false,
            mount_first: config.side == SplitSide::Second,
            mount_second: config.side == SplitSide::First,
            transitioning: false,
            progress: 0.0,
            target_extent,
            collapsed_extent: 0.0,
            slot_extent: 0.0,
            inner_axial_offset,
            pane_opacity: TRANSITION_MIN_OPACITY,
            first_slot_rect,
            gutter_rect,
            second_rect,
        };
    }

    let settled_expanded = !animator.is_animating() && progress >= 1.0 - SETTLED_EPSILON;
    let settled_compact =
        has_compact_collapsed && !animator.is_animating() && progress <= SETTLED_EPSILON;
    let eff_progress = if settled_expanded {
        1.0
    } else if settled_compact {
        0.0
    } else {
        progress
    };
    let slot_extent = (collapsed_extent + (target_extent - collapsed_extent) * eff_progress)
        .clamp(collapsed_extent, target_extent);

    let inner_axial_offset = if settled_expanded || has_compact_collapsed {
        0.0
    } else {
        match config.side {
            SplitSide::First => -(target_extent - slot_extent),
            SplitSide::Second => 0.0,
        }
    };
    let pane_opacity = if settled_expanded || has_compact_collapsed {
        1.0
    } else {
        (TRANSITION_MIN_OPACITY + (1.0 - TRANSITION_MIN_OPACITY) * eff_progress).clamp(0.0, 1.0)
    };

    let main_extent = (total_extent - slot_extent - handle_size).max(0.0);
    let (first_slot_rect, gutter_rect, second_rect) = match config.side {
        SplitSide::First => {
            if is_horizontal {
                (
                    Rect::new(rect.origin.x, rect.origin.y, slot_extent, rect.height()),
                    Rect::new(
                        rect.origin.x + slot_extent,
                        rect.origin.y,
                        handle_size,
                        rect.height(),
                    ),
                    Rect::new(
                        rect.origin.x + slot_extent + handle_size,
                        rect.origin.y,
                        main_extent,
                        rect.height(),
                    ),
                )
            } else {
                (
                    Rect::new(rect.origin.x, rect.origin.y, rect.width(), slot_extent),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + slot_extent,
                        rect.width(),
                        handle_size,
                    ),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + slot_extent + handle_size,
                        rect.width(),
                        main_extent,
                    ),
                )
            }
        }
        SplitSide::Second => {
            if is_horizontal {
                (
                    Rect::new(rect.origin.x, rect.origin.y, main_extent, rect.height()),
                    Rect::new(
                        rect.origin.x + main_extent,
                        rect.origin.y,
                        handle_size,
                        rect.height(),
                    ),
                    Rect::new(
                        rect.origin.x + main_extent + handle_size,
                        rect.origin.y,
                        slot_extent,
                        rect.height(),
                    ),
                )
            } else {
                (
                    Rect::new(rect.origin.x, rect.origin.y, rect.width(), main_extent),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + main_extent,
                        rect.width(),
                        handle_size,
                    ),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + main_extent + handle_size,
                        rect.width(),
                        slot_extent,
                    ),
                )
            }
        }
    };

    CollapsibleSplitGeometry {
        side: config.side,
        mount_collapsible: true,
        mount_first: true,
        mount_second: true,
        transitioning: !settled_expanded && !settled_compact,
        progress: eff_progress,
        target_extent,
        collapsed_extent,
        slot_extent,
        inner_axial_offset,
        pane_opacity,
        first_slot_rect,
        gutter_rect,
        second_rect,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapsibleSidePaneGeometry {
    pub side: DrawerSide,
    pub mount_content: bool,
    pub transitioning: bool,
    pub progress: f32,
    pub target_extent: f32,
    pub collapsed_extent: f32,
    pub slot_extent: f32,
    pub inner_axial_offset: f32,
    pub pane_opacity: f32,
}

#[must_use]
pub fn compute_collapsible_side_pane_geometry(
    side: DrawerSide,
    target_extent: f32,
    collapsed_extent: f32,
    animator: &CollapsiblePaneAnimator,
) -> CollapsibleSidePaneGeometry {
    let target_extent = sanitize_non_negative(target_extent);
    let collapsed_extent = sanitize_non_negative(collapsed_extent).min(target_extent);
    let has_compact_collapsed = collapsed_extent > 0.0;
    let progress = animator.progress().clamp(0.0, 1.0);
    let mount_content = has_compact_collapsed || animator.should_mount_content();

    if !mount_content {
        let inner_axial_offset = match side {
            DrawerSide::Left | DrawerSide::Top => -target_extent,
            DrawerSide::Right | DrawerSide::Bottom => 0.0,
        };
        return CollapsibleSidePaneGeometry {
            side,
            mount_content: false,
            transitioning: false,
            progress: 0.0,
            target_extent,
            collapsed_extent: 0.0,
            slot_extent: 0.0,
            inner_axial_offset,
            pane_opacity: TRANSITION_MIN_OPACITY,
        };
    }

    let settled_expanded = !animator.is_animating() && progress >= 1.0 - SETTLED_EPSILON;
    let settled_compact =
        has_compact_collapsed && !animator.is_animating() && progress <= SETTLED_EPSILON;
    let eff_progress = if settled_expanded {
        1.0
    } else if settled_compact {
        0.0
    } else {
        progress
    };
    let slot_extent = (collapsed_extent + (target_extent - collapsed_extent) * eff_progress)
        .clamp(collapsed_extent, target_extent);
    let inner_axial_offset = if settled_expanded || has_compact_collapsed {
        0.0
    } else {
        match side {
            DrawerSide::Left | DrawerSide::Top => -(target_extent - slot_extent),
            DrawerSide::Right | DrawerSide::Bottom => 0.0,
        }
    };
    let pane_opacity = if settled_expanded || has_compact_collapsed {
        1.0
    } else {
        (TRANSITION_MIN_OPACITY + (1.0 - TRANSITION_MIN_OPACITY) * eff_progress).clamp(0.0, 1.0)
    };

    CollapsibleSidePaneGeometry {
        side,
        mount_content: true,
        transitioning: !settled_expanded && !settled_compact,
        progress: eff_progress,
        target_extent,
        collapsed_extent,
        slot_extent,
        inner_axial_offset,
        pane_opacity,
    }
}

pub struct CollapsiblePaneStepOutcome {
    pub changed: bool,
    pub needs_layout: bool,
    pub still_animating: bool,
    pub settled: Option<(bool, Option<CollapsiblePaneSettledCallback>)>,
}

pub struct CollapsiblePaneRuntimeState {
    animator: CollapsiblePaneAnimator,
    ghost_exit: PresenceMotion,
    ghost_payload: GhostSnapshotPayload,
    orientation_fade: OrientationCrossFadeState,
    last_open: Option<bool>,
    collapsed_extent: f32,
    effective_ghost_policy: GhostPolicy,
    on_settled: Option<CollapsiblePaneSettledCallback>,
    just_settled: bool,
    last_slot_bounds: Rect,
    last_slot_primitives: Vec<unbound_gpu::data::GpuPrimitiveInstance>,
    last_slot_payloads: Vec<unbound_gpu::data::GpuPayload>,
}

impl Default for CollapsiblePaneRuntimeState {
    fn default() -> Self {
        let opts = PresenceMotionOptions::new(
            MotionToken::OverlayEnter,
            MotionToken::OverlayExit,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            GhostPolicy::Snapshot,
        );
        Self {
            animator: CollapsiblePaneAnimator::default(),
            ghost_exit: PresenceMotion::settled(false, opts),
            ghost_payload: GhostSnapshotPayload::Suppressed,
            orientation_fade: OrientationCrossFadeState::new(),
            last_open: None,
            collapsed_extent: 0.0,
            effective_ghost_policy: GhostPolicy::Snapshot,
            on_settled: None,
            just_settled: false,
            last_slot_bounds: Rect::ZERO,
            last_slot_primitives: Vec::new(),
            last_slot_payloads: Vec::new(),
        }
    }
}

impl fmt::Debug for CollapsiblePaneRuntimeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollapsiblePaneRuntimeState")
            .field("animator", &self.animator)
            .field("ghost_exit", &self.ghost_exit)
            .field("ghost_active", &self.ghost_payload.is_active())
            .field(
                "orientation_fade_active",
                &self.orientation_fade.is_active(),
            )
            .field("last_open", &self.last_open)
            .field("collapsed_extent", &self.collapsed_extent)
            .field("effective_ghost_policy", &self.effective_ghost_policy)
            .field("just_settled", &self.just_settled)
            .field("has_on_settled", &self.on_settled.is_some())
            .finish()
    }
}

impl CollapsiblePaneRuntimeState {
    pub fn sync_declarative(
        &mut self,
        open: bool,
        options: &CollapsiblePaneOptions,
        policy: MotionPolicy,
    ) -> Option<(bool, CollapsiblePaneSettledCallback)> {
        self.sync_declarative_split(
            open,
            None,
            options,
            policy,
            PresenceSuppressionReason::NONE,
            Rect::ZERO,
        )
    }

    pub fn record_slot_snapshot(
        &mut self,
        bounds: Rect,
        primitives: &[unbound_gpu::data::GpuPrimitiveInstance],
    ) {
        self.last_slot_bounds = bounds;
        self.last_slot_payloads.clear();
        if self.effective_ghost_policy.captures_primitives() {
            self.last_slot_primitives.clear();
            self.last_slot_primitives.extend_from_slice(primitives);
        } else {
            self.last_slot_primitives.clear();
        }
    }

    pub fn record_slot_snapshot_with_payloads(
        &mut self,
        bounds: Rect,
        primitives: &[unbound_gpu::data::GpuPrimitiveInstance],
        collector_payloads: &[unbound_gpu::data::GpuPayload],
    ) {
        self.last_slot_bounds = bounds;
        if self.effective_ghost_policy.captures_primitives() {
            crate::presence::collect_primitives_with_payloads(
                primitives,
                collector_payloads,
                &mut self.last_slot_primitives,
                &mut self.last_slot_payloads,
            );
        } else {
            self.last_slot_primitives.clear();
            self.last_slot_payloads.clear();
        }
    }

    pub fn sync_declarative_split(
        &mut self,
        open: bool,
        orientation: Option<SplitOrientation>,
        options: &CollapsiblePaneOptions,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
        bounds: Rect,
    ) -> Option<(bool, CollapsiblePaneSettledCallback)> {
        self.collapsed_extent = sanitize_non_negative(options.collapsed_extent);
        self.effective_ghost_policy = options.effective_ghost_policy();
        self.on_settled = options.on_settled.clone();
        self.just_settled = false;

        let ghost_policy = self.effective_ghost_policy;
        let effective_bounds = if bounds.size.x > 0.0 || bounds.size.y > 0.0 {
            bounds
        } else {
            self.last_slot_bounds
        };
        let orientation_changed = orientation.is_some_and(|ori| {
            self.orientation_fade.sync_orientation_with_payloads(
                ori,
                ghost_policy,
                policy,
                suppression,
                effective_bounds,
                &self.last_slot_primitives,
                &self.last_slot_payloads,
            )
        });

        let should_snap_move = policy.should_snap_for(MotionCategory::Movement, false);

        if orientation_changed {
            self.last_open = Some(open);
            self.animator.snap_to(if open { 1.0 } else { 0.0 });
            self.ghost_exit.snap_to(open);
            self.ghost_payload.clear();
            if !self.orientation_fade.is_active() {
                self.just_settled = true;
                return self.on_settled.clone().map(|cb| (open, cb));
            }
            return None;
        }

        let ghost_opts = PresenceMotionOptions::new(
            MotionToken::OverlayEnter,
            MotionToken::OverlayExit,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            ghost_policy,
        );

        match self.last_open {
            None => {
                self.last_open = Some(open);
                if open && options.appear_on_mount {
                    if should_snap_move || suppression.suppresses_enter() {
                        self.animator = CollapsiblePaneAnimator::settled(1.0);
                        self.ghost_exit = PresenceMotion::settled(true, ghost_opts);
                        self.ghost_payload.clear();
                        self.just_settled = true;
                        return self.on_settled.clone().map(|cb| (true, cb));
                    }
                    self.animator = CollapsiblePaneAnimator::settled(0.0);
                    self.animator.appear();
                    self.ghost_exit = PresenceMotion::settled(true, ghost_opts);
                    self.ghost_payload.clear();
                } else {
                    self.animator = CollapsiblePaneAnimator::settled(if open { 1.0 } else { 0.0 });
                    self.ghost_exit = PresenceMotion::settled(open, ghost_opts);
                    self.ghost_payload.clear();
                }
                None
            }
            Some(prev_open) if prev_open != open => {
                self.last_open = Some(open);
                if open {
                    let reopen_from = if self.ghost_exit.is_active() {
                        let p = self.ghost_exit.raw_progress();
                        let _ = self.ghost_exit.reverse_to_enter(
                            MotionCategory::Movement,
                            MotionCategory::SurfaceFade,
                            policy,
                            suppression,
                        );
                        self.ghost_payload.clear();
                        Some(p)
                    } else {
                        self.ghost_exit.snap_to(true);
                        self.ghost_payload.clear();
                        None
                    };
                    if should_snap_move || suppression.suppresses_enter() {
                        self.animator.snap_to(1.0);
                        self.ghost_exit.snap_to(true);
                        self.just_settled = true;
                        return self.on_settled.clone().map(|cb| (true, cb));
                    }
                    if let Some(p) = reopen_from {
                        self.animator.snap_to(p);
                    }
                    self.animator.set_expanded(true);
                    None
                } else if self.collapsed_extent > 0.0 {
                    self.ghost_exit.snap_to(false);
                    self.ghost_payload.clear();
                    if should_snap_move || suppression.suppresses_exit() {
                        self.animator.snap_to(0.0);
                        self.just_settled = true;
                        return self.on_settled.clone().map(|cb| (false, cb));
                    }
                    self.animator.set_expanded(false);
                    None
                } else {
                    let start_progress = self.animator.progress().clamp(0.0, 1.0);
                    self.animator.snap_to(0.0);
                    if should_snap_move
                        || suppression.suppresses_exit()
                        || !ghost_policy.allows_ghost()
                    {
                        self.ghost_exit.snap_to(false);
                        self.ghost_payload.clear();
                        self.just_settled = true;
                        return self.on_settled.clone().map(|cb| (false, cb));
                    }
                    self.ghost_exit = PresenceMotion::settled(start_progress > 0.01, ghost_opts);
                    let outcome = self.ghost_exit.reverse_to_exit(
                        MotionCategory::Movement,
                        MotionCategory::SurfaceFade,
                        policy,
                        suppression,
                    );
                    if outcome.keep_animating {
                        self.ghost_payload = if self.last_slot_payloads.is_empty() {
                            GhostSnapshotPayload::capture_for_policy(
                                ghost_policy,
                                effective_bounds,
                                &self.last_slot_primitives,
                            )
                        } else {
                            GhostSnapshotPayload::capture_for_policy_with_payloads(
                                ghost_policy,
                                effective_bounds,
                                &self.last_slot_primitives,
                                &self.last_slot_payloads,
                            )
                        };
                        None
                    } else {
                        self.ghost_payload.clear();
                        self.just_settled = true;
                        self.on_settled.clone().map(|cb| (false, cb))
                    }
                }
            }
            Some(_) => {
                if self.is_transitioning()
                    && (should_snap_move
                        || (!open && !ghost_policy.allows_ghost() && self.collapsed_extent == 0.0)
                        || suppression.should_snap_for_target(open))
                {
                    let target_open = if self.orientation_fade.is_active() {
                        open
                    } else if self.ghost_exit.is_active() {
                        self.ghost_exit.target_present()
                    } else {
                        self.animator.is_expanded_target()
                    };
                    self.animator.snap_to(if target_open { 1.0 } else { 0.0 });
                    self.ghost_exit.snap_to(target_open);
                    self.ghost_payload.clear();
                    self.orientation_fade.snap();
                    self.just_settled = true;
                    return self.on_settled.clone().map(|cb| (target_open, cb));
                }
                None
            }
        }
    }

    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> CollapsiblePaneStepOutcome {
        let was_transitioning = self.is_transitioning();
        if !was_transitioning {
            self.just_settled = false;
            return CollapsiblePaneStepOutcome {
                changed: false,
                needs_layout: false,
                still_animating: false,
                settled: None,
            };
        }

        let mut changed = false;
        let (ori_changed, ori_still) = self.orientation_fade.step(dt, policy);
        changed |= ori_changed;

        let anim_changed = if self.animator.is_animating() {
            self.animator.step(dt, policy)
        } else {
            false
        };
        changed |= anim_changed;
        let anim_still = self.animator.is_animating();

        let ghost_still = if self.ghost_exit.is_active() {
            let outcome = self.ghost_exit.step(
                dt,
                MotionCategory::Movement,
                MotionCategory::SurfaceFade,
                policy,
                PresenceSuppressionReason::NONE,
            );
            changed = true;
            if outcome.clear_ghost || !outcome.keep_animating {
                self.ghost_payload.clear();
            }
            outcome.keep_animating
        } else {
            false
        };

        let still_animating = ori_still || anim_still || ghost_still;
        let settled = if changed && !still_animating {
            self.just_settled = true;
            let target_open = self
                .last_open
                .unwrap_or_else(|| self.animator.is_expanded_target());
            Some((target_open, self.on_settled.clone()))
        } else {
            self.just_settled = false;
            None
        };

        CollapsiblePaneStepOutcome {
            changed,
            needs_layout: changed && !still_animating,
            still_animating,
            settled,
        }
    }

    pub fn snap_to_target(&mut self) -> bool {
        if !self.is_transitioning() {
            return false;
        }
        let target = if let Some(open) = self.last_open {
            if open { 1.0 } else { 0.0 }
        } else {
            self.animator.target()
        };
        self.animator.snap_to(target);
        self.ghost_exit.snap_to(target >= 0.5);
        self.ghost_payload.clear();
        self.orientation_fade.snap();
        self.just_settled = false;
        true
    }

    pub fn preempt_to_expanded(&mut self) -> bool {
        let progress = self.animator.progress();
        let in_transition = self.is_transitioning()
            || (progress > SETTLED_EPSILON && progress < 1.0 - SETTLED_EPSILON);
        if !in_transition {
            return false;
        }
        self.animator.snap_to(1.0);
        self.ghost_exit.snap_to(true);
        self.ghost_payload.clear();
        self.orientation_fade.snap();
        self.last_open = Some(true);
        self.just_settled = false;
        true
    }

    #[must_use]
    pub const fn animator(&self) -> &CollapsiblePaneAnimator {
        &self.animator
    }

    #[must_use]
    pub const fn is_transitioning(&self) -> bool {
        self.animator.is_animating()
            || self.ghost_exit.is_active()
            || self.orientation_fade.is_active()
    }

    #[must_use]
    pub const fn is_ghost_exiting(&self) -> bool {
        self.ghost_exit.is_active()
    }

    #[must_use]
    pub const fn is_orientation_fading(&self) -> bool {
        self.orientation_fade.is_active()
    }

    #[must_use]
    pub const fn orientation_fade(&self) -> &OrientationCrossFadeState {
        &self.orientation_fade
    }

    #[must_use]
    pub const fn ghost_payload(&self) -> &GhostSnapshotPayload {
        &self.ghost_payload
    }

    #[must_use]
    pub fn ghost_exit_opacity(&self, policy: MotionPolicy) -> f32 {
        if !self.ghost_exit.is_active() {
            return 0.0;
        }
        self.ghost_exit
            .sample(
                MotionCategory::Movement,
                MotionCategory::SurfaceFade,
                policy,
            )
            .opacity
            .clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.ghost_exit.is_active() {
            self.ghost_exit.raw_progress()
        } else {
            self.animator.progress()
        }
    }

    #[must_use]
    pub const fn effective_ghost_policy(&self) -> GhostPolicy {
        self.effective_ghost_policy
    }

    #[must_use]
    pub const fn just_settled(&self) -> bool {
        self.just_settled
    }
}

#[must_use]
pub fn step_tree_view_animations_dirty(
    state: &mut TreeViewState,
    dt: f32,
    policy: MotionPolicy,
) -> DirtyFlags {
    if state.step_animations(dt, policy) {
        DirtyFlags::PAINT
    } else {
        DirtyFlags::NONE
    }
}

#[inline]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn horiz_desc() -> SplitPaneDesc {
        SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, 1000.0, 600.0))
            .with_handle(6.0)
            .with_ratio_bounds(0.15, 0.85)
    }

    fn vert_desc() -> SplitPaneDesc {
        SplitPaneDesc::vertical(Rect::new(0.0, 0.0, 800.0, 600.0))
            .with_handle(6.0)
            .with_ratio_bounds(0.15, 0.85)
    }

    #[test]
    fn symmetric_second_side_horizontal_hugs_divider_with_zero_offset_and_zero_jump() {
        let desc = horiz_desc();
        let ratio = 0.70;
        let available = 1000.0 - 6.0;
        let expected_second = available * (1.0 - ratio);
        let cfg = CollapsibleSplitConfig::new(SplitSide::Second);

        let collapsed = CollapsiblePaneAnimator::settled(0.0);
        let g0 = compute_collapsible_split_geometry(&desc, ratio, &collapsed, cfg);
        assert!(!g0.mount_collapsible);
        assert!(g0.mount_first);
        assert!(!g0.mount_second);
        assert!(!g0.transitioning);
        assert!((g0.first_slot_rect.width() - 1000.0).abs() < 1e-3);
        assert!((g0.second_rect.width() - 0.0).abs() < 1e-3);

        let mut mid = CollapsiblePaneAnimator::settled(0.0);
        mid.expand();
        let _ = mid.step(0.09, MotionPolicy::normal());
        let gm = compute_collapsible_split_geometry(&desc, ratio, &mid, cfg);
        assert!(gm.mount_collapsible && gm.mount_first && gm.mount_second);
        assert!(gm.transitioning);
        assert_eq!(gm.inner_axial_offset, 0.0);
        assert!((gm.target_extent - expected_second).abs() < 1e-3);
        assert!((gm.slot_extent - expected_second * gm.progress).abs() < 1e-3);
        assert!((gm.second_rect.width() - gm.slot_extent).abs() < 1e-3);
        assert!((gm.gutter_rect.max().x - gm.second_rect.origin.x).abs() < 1e-3);
        assert!((gm.first_slot_rect.max().x - gm.gutter_rect.origin.x).abs() < 1e-3);
        assert!(
            (gm.first_slot_rect.width() + gm.gutter_rect.width() + gm.second_rect.width() - 1000.0)
                .abs()
                < 1e-3
        );

        let expanded = CollapsiblePaneAnimator::settled(1.0);
        let g1 = compute_collapsible_split_geometry(&desc, ratio, &expanded, cfg);
        assert!(!g1.transitioning);
        assert_eq!(g1.inner_axial_offset, 0.0);
        assert_eq!(g1.pane_opacity, 1.0);
        assert!((g1.first_slot_rect.width() - available * ratio).abs() < 1e-3);
        assert!((g1.gutter_rect.origin.x - available * ratio).abs() < 1e-3);
        assert!((g1.second_rect.width() - expected_second).abs() < 1e-3);
    }

    #[test]
    fn symmetric_vertical_first_and_second_and_compact_collapsed_extent() {
        let desc = vert_desc();
        let ratio = 0.75;
        let cfg = CollapsibleSplitConfig::new(SplitSide::Second).with_collapsed_extent(48.0);

        let collapsed = CollapsiblePaneAnimator::settled(0.0);
        let g0 = compute_collapsible_split_geometry(&desc, ratio, &collapsed, cfg);
        assert!(g0.mount_collapsible);
        assert!(g0.mount_second);
        assert!(!g0.transitioning);
        assert_eq!(g0.inner_axial_offset, 0.0);
        assert_eq!(g0.pane_opacity, 1.0);
        assert!((g0.slot_extent - 48.0).abs() < 1e-3);
        assert!((g0.second_rect.height() - 48.0).abs() < 1e-3);
        assert!((g0.first_slot_rect.height() - (600.0 - 6.0 - 48.0)).abs() < 1e-3);

        let first_cfg = CollapsibleSplitConfig::new(SplitSide::First).with_collapsed_extent(48.0);
        let mut anim = CollapsiblePaneAnimator::settled(0.0);
        anim.expand();
        let _ = anim.step(0.09, MotionPolicy::normal());
        let gm = compute_collapsible_split_geometry(&desc, 0.35, &anim, first_cfg);
        assert!(gm.transitioning);
        assert!(gm.slot_extent > 48.0 && gm.slot_extent < gm.target_extent);
        assert_eq!(gm.inner_axial_offset, 0.0);
        assert_eq!(gm.pane_opacity, 1.0);
    }

    #[test]
    fn runtime_state_handles_appear_toggle_snap_and_preempt() {
        let mut rt_state = CollapsiblePaneRuntimeState::default();
        let policy = MotionPolicy::normal();

        let opts = CollapsiblePaneOptions::new().with_appear_on_mount(true);
        assert!(rt_state.sync_declarative(true, &opts, policy).is_none());
        assert!(rt_state.is_transitioning());

        assert!(rt_state.snap_to_target());
        assert!(!rt_state.is_transitioning());
        assert!((rt_state.progress() - 1.0).abs() < 1e-6);

        assert!(rt_state.sync_declarative(false, &opts, policy).is_none());
        assert!(rt_state.is_transitioning());
        let step1 = rt_state.step(0.06, policy);
        assert!(step1.changed && step1.still_animating);
        assert!(rt_state.preempt_to_expanded());
        assert!(!rt_state.is_transitioning());
        assert!((rt_state.progress() - 1.0).abs() < 1e-6);
    }
}
