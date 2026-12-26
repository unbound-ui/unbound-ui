use std::fmt;

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_anim::{
    DurationToken, GhostPolicy, MAX_ANIMATED_ITEMS, MotionCategory, MotionPolicy, MotionToken,
    PresenceMotion, PresenceMotionOptions, PresencePhase, PresenceSample,
    PresenceSuppressionReason,
};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance};
use unbound_math::Rect;
use unbound_workspace::SplitOrientation;

use crate::collapsible_split_pane::CollapsiblePaneSettledCallback;

pub const DEFAULT_ORIENTATION_CROSS_FADE_SECS: f32 = 0.15;

#[derive(Clone, Debug, Default)]
pub struct TransitionScopeContext {
    active_keys: Vec<u64>,
}

impl TransitionScopeContext {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            active_keys: Vec::new(),
        }
    }

    #[inline]
    pub fn push(&mut self, scope_key: u64) {
        self.active_keys.push(scope_key);
    }

    #[inline]
    pub fn pop(&mut self) -> Option<u64> {
        self.active_keys.pop()
    }

    #[inline]
    #[must_use]
    pub fn is_in_layout_transition(&self) -> bool {
        !self.active_keys.is_empty()
    }

    #[inline]
    #[must_use]
    pub fn contains_key(&self, key: u64) -> bool {
        self.active_keys.contains(&key)
    }

    #[inline]
    #[must_use]
    pub fn depth(&self) -> usize {
        self.active_keys.len()
    }
}

#[derive(Clone, Debug, Default)]
pub enum GhostSnapshotPayload {
    #[default]
    Suppressed,
    ShellPlaceholder {
        bounds: Rect,
    },
    Snapshot {
        bounds: Rect,
        primitives: Vec<GpuPrimitiveInstance>,
        payloads: Vec<GpuPayload>,
    },
}

impl GhostSnapshotPayload {
    #[must_use]
    pub fn capture_for_policy(
        policy: GhostPolicy,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
    ) -> Self {
        match policy {
            GhostPolicy::Suppress => Self::Suppressed,
            GhostPolicy::ShellPlaceholder => Self::ShellPlaceholder { bounds },
            GhostPolicy::Snapshot => Self::Snapshot {
                bounds,
                primitives: primitives.to_vec(),
                payloads: Vec::new(),
            },
        }
    }

    #[must_use]
    pub fn capture_for_policy_with_payloads(
        policy: GhostPolicy,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
    ) -> Self {
        match policy {
            GhostPolicy::Suppress => Self::Suppressed,
            GhostPolicy::ShellPlaceholder => Self::ShellPlaceholder { bounds },
            GhostPolicy::Snapshot => {
                let mut out_primitives = Vec::with_capacity(primitives.len());
                let mut out_payloads = Vec::new();
                collect_primitives_with_payloads(
                    primitives,
                    collector_payloads,
                    &mut out_primitives,
                    &mut out_payloads,
                );
                Self::Snapshot {
                    bounds,
                    primitives: out_primitives,
                    payloads: out_payloads,
                }
            }
        }
    }

    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self, Self::Suppressed)
    }

    #[inline]
    #[must_use]
    pub const fn has_primitives(&self) -> bool {
        matches!(self, Self::Snapshot { .. })
    }

    #[inline]
    pub fn clear(&mut self) {
        *self = Self::Suppressed;
    }
}

pub(crate) fn collect_primitives_with_payloads(
    src_primitives: &[GpuPrimitiveInstance],
    src_payloads: &[GpuPayload],
    out_primitives: &mut Vec<GpuPrimitiveInstance>,
    out_payloads: &mut Vec<GpuPayload>,
) {
    out_primitives.clear();
    out_payloads.clear();
    out_primitives.reserve(src_primitives.len());
    for &raw in src_primitives {
        let mut p = raw;
        if unbound_widgets::WidgetOutput::primitive_uses_payload(&p) {
            let Some(&payload) = src_payloads.get(p.extra_payload_idx as usize) else {
                continue;
            };
            let local_idx = u32::try_from(out_payloads.len()).unwrap_or(u32::MAX);
            out_payloads.push(payload);
            p.extra_payload_idx = local_idx;
        }
        out_primitives.push(p);
    }
}

#[must_use]
pub(crate) fn make_shell_placeholder_prim(
    bounds: Rect,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let r = unbound_math::f16::f32_to_f16(6.0);
    GpuPrimitiveInstance {
        local_pos: [bounds.origin.x, bounds.origin.y],
        size: [bounds.size.x.max(0.0), bounds.size.y.max(0.0)],
        corner_radii: [r, r, r, r],
        fill_token_or_uv: u32::from(unbound_theme::Token::SURFACE.raw()),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0)),
        prim_type_and_flags: u32::from(unbound_gpu::data::PrimType::RoundedRect as u8),
        clip_idx: unbound_gpu::data::CLIP_NONE,
        ..Default::default()
    }
}

pub(crate) fn replay_ghost_payload_into_collector(
    collector: &mut unbound_widgets::SceneCollector,
    payload: &GhostSnapshotPayload,
    z_fallback: u16,
    opacity_scale: f32,
) -> usize {
    let op = opacity_scale.clamp(0.0, 1.0);
    if op <= 1e-4 {
        return 0;
    }
    match payload {
        GhostSnapshotPayload::Suppressed => 0,
        GhostSnapshotPayload::ShellPlaceholder { bounds } => {
            if bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
                return 0;
            }
            collector
                .primitives
                .push(make_shell_placeholder_prim(*bounds, z_fallback, op));
            1
        }
        GhostSnapshotPayload::Snapshot {
            bounds: _,
            primitives,
            payloads,
        } => {
            let clip_idx = collector.active_clip_index();
            let tx_idx = collector.active_transform_index();
            let payload_base = u32::try_from(collector.payloads.len()).unwrap_or(u32::MAX);
            if !payloads.is_empty() {
                collector.payloads.extend_from_slice(payloads);
            }
            let mut replayed = 0usize;
            for &raw in primitives {
                let mut p = raw;
                if unbound_widgets::WidgetOutput::primitive_uses_payload(&p) {
                    if (p.extra_payload_idx as usize) >= payloads.len() {
                        continue;
                    }
                    p.extra_payload_idx = p.extra_payload_idx.saturating_add(payload_base);
                }
                p.clip_idx = clip_idx;
                p.transform_idx = tx_idx;
                let scaled = (p.opacity() * op).clamp(0.0, 1.0);
                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), scaled);
                collector.primitives.push(p);
                replayed += 1;
            }
            replayed
        }
    }
}

pub struct PresenceRuntimeStepOutcome {
    pub changed: bool,
    pub still_animating: bool,
    pub clear_ghost: bool,
    pub suppression: PresenceSuppressionReason,
    pub settled: Option<(bool, Option<CollapsiblePaneSettledCallback>)>,
}

pub struct PresenceRuntimeState {
    motion: PresenceMotion,
    options: PresenceMotionOptions,
    last_open: Option<bool>,
    last_suppression: PresenceSuppressionReason,
    on_settled: Option<CollapsiblePaneSettledCallback>,
    just_settled: bool,
}

impl fmt::Debug for PresenceRuntimeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PresenceRuntimeState")
            .field("motion", &self.motion)
            .field("options", &self.options)
            .field("last_open", &self.last_open)
            .field("last_suppression", &self.last_suppression)
            .field("just_settled", &self.just_settled)
            .field("has_on_settled", &self.on_settled.is_some())
            .finish()
    }
}

impl Default for PresenceRuntimeState {
    fn default() -> Self {
        let options = PresenceMotionOptions::default();
        Self {
            motion: PresenceMotion::settled(false, options),
            options,
            last_open: None,
            last_suppression: PresenceSuppressionReason::NONE,
            on_settled: None,
            just_settled: false,
        }
    }
}

impl PresenceRuntimeState {
    #[must_use]
    pub const fn new(open: bool, options: PresenceMotionOptions) -> Self {
        Self {
            motion: PresenceMotion::settled(open, options),
            options,
            last_open: None,
            last_suppression: PresenceSuppressionReason::NONE,
            on_settled: None,
            just_settled: false,
        }
    }

    pub fn sync_declarative(
        &mut self,
        open: bool,
        options: PresenceMotionOptions,
        appear_on_mount: bool,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
        on_settled: Option<CollapsiblePaneSettledCallback>,
    ) -> Option<(bool, CollapsiblePaneSettledCallback)> {
        self.options = options;
        self.on_settled = on_settled;
        self.just_settled = false;
        self.last_suppression = suppression;

        let should_snap_both = policy.should_snap_for(options.movement_category, false)
            && policy.should_snap_for(options.fade_category, false);

        match self.last_open {
            None => {
                self.last_open = Some(open);
                if open && appear_on_mount {
                    self.motion = PresenceMotion::settled(false, options);
                    let outcome = self.motion.reverse_to_enter(
                        options.movement_category,
                        options.fade_category,
                        policy,
                        suppression,
                    );
                    if !outcome.keep_animating {
                        self.last_suppression = outcome.suppression;
                        self.just_settled = true;
                        return self.on_settled.clone().map(|cb| (true, cb));
                    }
                } else {
                    self.motion = PresenceMotion::settled(open, options);
                }
                None
            }
            Some(prev_open) if prev_open != open => {
                self.last_open = Some(open);
                let outcome = self.motion.set_present(
                    open,
                    options.movement_category,
                    options.fade_category,
                    policy,
                    suppression,
                );
                self.last_suppression = outcome.suppression;
                if !outcome.keep_animating {
                    self.just_settled = true;
                    return self.on_settled.clone().map(|cb| (open, cb));
                }
                None
            }
            Some(_) => {
                if self.motion.is_active()
                    && (should_snap_both || suppression.should_snap_for_target(open))
                {
                    let target_open = self.motion.target_present();
                    self.motion.snap_to(target_open);
                    self.last_suppression = if should_snap_both {
                        suppression | PresenceSuppressionReason::POLICY_DISABLED
                    } else {
                        suppression
                    };
                    self.just_settled = true;
                    return self.on_settled.clone().map(|cb| (target_open, cb));
                }
                None
            }
        }
    }

    pub fn step(
        &mut self,
        dt: f32,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceRuntimeStepOutcome {
        let was_active = self.motion.is_active();
        if !was_active {
            self.just_settled = false;
            return PresenceRuntimeStepOutcome {
                changed: false,
                still_animating: false,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                settled: None,
            };
        }

        let outcome = self.motion.step(
            dt,
            self.options.movement_category,
            self.options.fade_category,
            policy,
            suppression,
        );
        self.last_suppression = outcome.suppression;
        let settled = if !outcome.keep_animating {
            self.just_settled = true;
            Some((self.motion.target_present(), self.on_settled.clone()))
        } else {
            self.just_settled = false;
            None
        };

        PresenceRuntimeStepOutcome {
            changed: true,
            still_animating: outcome.keep_animating,
            clear_ghost: outcome.clear_ghost,
            suppression: outcome.suppression,
            settled,
        }
    }

    pub fn snap_to_target(&mut self) -> bool {
        if !self.motion.is_active() {
            return false;
        }
        let target = self.motion.target_present();
        self.motion.snap_to(target);
        self.last_suppression = PresenceSuppressionReason::SCOPED_FREEZE;
        self.just_settled = false;
        true
    }

    pub fn preempt_to(&mut self, present: bool) -> bool {
        let p = self.motion.raw_progress();
        let in_transition = self.motion.is_active() || (p > 1e-5 && p < 1.0 - 1e-5);
        if !in_transition {
            return false;
        }
        self.motion.snap_to(present);
        self.last_open = Some(present);
        self.just_settled = false;
        true
    }

    #[must_use]
    pub fn sample(&self, policy: MotionPolicy) -> PresenceSample {
        self.motion.sample(
            self.options.movement_category,
            self.options.fade_category,
            policy,
        )
    }

    #[inline]
    #[must_use]
    pub const fn phase(&self) -> PresencePhase {
        self.motion.phase()
    }

    #[inline]
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.motion.raw_progress()
    }

    #[inline]
    #[must_use]
    pub const fn is_transitioning(&self) -> bool {
        self.motion.is_active()
    }

    #[inline]
    #[must_use]
    pub const fn target_present(&self) -> bool {
        self.motion.target_present()
    }

    #[inline]
    #[must_use]
    pub const fn ghost_policy(&self) -> GhostPolicy {
        self.options.ghost_policy
    }

    #[inline]
    #[must_use]
    pub const fn last_suppression(&self) -> PresenceSuppressionReason {
        self.last_suppression
    }

    #[inline]
    #[must_use]
    pub const fn just_settled(&self) -> bool {
        self.just_settled
    }

    #[inline]
    #[must_use]
    pub const fn motion(&self) -> &PresenceMotion {
        &self.motion
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PresenceMotionOutput {
    pub sample: PresenceSample,
    pub ghost_policy: GhostPolicy,
    pub suppression: PresenceSuppressionReason,
    pub should_mount_live: bool,
    pub should_emit_ghost: bool,
}

impl PresenceMotionOutput {
    #[inline]
    #[must_use]
    pub const fn phase(self) -> PresencePhase {
        self.sample.phase
    }

    #[inline]
    #[must_use]
    pub const fn progress(self) -> f32 {
        self.sample.progress
    }

    #[inline]
    #[must_use]
    pub const fn movement_progress(self) -> f32 {
        self.sample.movement_progress
    }

    #[inline]
    #[must_use]
    pub const fn opacity(self) -> f32 {
        self.sample.opacity
    }

    #[inline]
    #[must_use]
    pub const fn is_active(self) -> bool {
        self.sample.active
    }
}

#[derive(Clone, Debug, Default)]
pub struct OrientationCrossFadeState {
    last_orientation: Option<SplitOrientation>,
    active: bool,
    elapsed: f32,
    duration: f32,
    progress: f32,
    outgoing_ghost: GhostSnapshotPayload,
}

impl OrientationCrossFadeState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_orientation: None,
            active: false,
            elapsed: 0.0,
            duration: DEFAULT_ORIENTATION_CROSS_FADE_SECS,
            progress: 1.0,
            outgoing_ghost: GhostSnapshotPayload::Suppressed,
        }
    }

    pub fn sync_orientation(
        &mut self,
        orientation: SplitOrientation,
        ghost_policy: GhostPolicy,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
    ) -> bool {
        self.sync_orientation_with_payloads(
            orientation,
            ghost_policy,
            policy,
            suppression,
            bounds,
            primitives,
            &[],
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn sync_orientation_with_payloads(
        &mut self,
        orientation: SplitOrientation,
        ghost_policy: GhostPolicy,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        payloads: &[GpuPayload],
    ) -> bool {
        match self.last_orientation {
            None => {
                self.last_orientation = Some(orientation);
                false
            }
            Some(prev) if prev == orientation => {
                if self.active
                    && (policy.should_snap_for(MotionCategory::SurfaceFade, false)
                        || suppression.suppresses_exit()
                        || !ghost_policy.allows_ghost())
                {
                    self.snap();
                }
                false
            }
            Some(_) => {
                self.last_orientation = Some(orientation);
                let snap = policy.should_snap_for(MotionCategory::SurfaceFade, false)
                    || suppression.suppresses_exit()
                    || !ghost_policy.allows_ghost();
                if snap {
                    self.snap();
                    return true;
                }
                self.outgoing_ghost = if payloads.is_empty() {
                    GhostSnapshotPayload::capture_for_policy(ghost_policy, bounds, primitives)
                } else {
                    GhostSnapshotPayload::capture_for_policy_with_payloads(
                        ghost_policy,
                        bounds,
                        primitives,
                        payloads,
                    )
                };
                self.active = true;
                self.elapsed = 0.0;
                self.duration = DEFAULT_ORIENTATION_CROSS_FADE_SECS;
                self.progress = 0.0;
                true
            }
        }
    }

    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> (bool, bool) {
        if !self.active {
            return (false, false);
        }
        if policy.should_snap_for(MotionCategory::SurfaceFade, false) {
            self.snap();
            return (true, false);
        }
        let dur = policy
            .effective_duration_for(MotionCategory::SurfaceFade, DurationToken::PopupSlide)
            .max(1e-4);
        self.elapsed += dt.max(0.0);
        if self.elapsed >= dur {
            self.snap();
            (true, false)
        } else {
            self.progress = (self.elapsed / dur).clamp(0.0, 1.0);
            (true, true)
        }
    }

    pub fn snap(&mut self) {
        self.active = false;
        self.elapsed = 0.0;
        self.progress = 1.0;
        self.outgoing_ghost.clear();
    }

    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    #[must_use]
    pub const fn progress(&self) -> f32 {
        self.progress
    }

    #[inline]
    #[must_use]
    pub const fn incoming_opacity(&self) -> f32 {
        if self.active { self.progress } else { 1.0 }
    }

    #[inline]
    #[must_use]
    pub const fn outgoing_opacity(&self) -> f32 {
        if self.active {
            1.0 - self.progress
        } else {
            0.0
        }
    }

    #[inline]
    #[must_use]
    pub const fn scale_x(&self) -> f32 {
        1.0
    }

    #[inline]
    #[must_use]
    pub const fn scale_y(&self) -> f32 {
        1.0
    }

    #[inline]
    #[must_use]
    pub const fn outgoing_ghost(&self) -> &GhostSnapshotPayload {
        &self.outgoing_ghost
    }

    #[inline]
    #[must_use]
    pub const fn last_orientation(&self) -> Option<SplitOrientation> {
        self.last_orientation
    }
}

pub struct DynamicSplitPaneEntry<'a> {
    pub key: u64,
    pub weight: f32,
    pub min_extent: f32,
    pub ghost_policy: Option<GhostPolicy>,
    pub external_viewport: bool,
    pub build: Box<dyn FnOnce(&mut crate::ViewBuilder<'_>) + 'a>,
}

impl<'a> DynamicSplitPaneEntry<'a> {
    #[must_use]
    pub fn new(key: u64, build: impl FnOnce(&mut crate::ViewBuilder<'_>) + 'a) -> Self {
        Self {
            key,
            weight: 1.0,
            min_extent: 0.0,
            ghost_policy: None,
            external_viewport: false,
            build: Box::new(build),
        }
    }

    #[must_use]
    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = if weight.is_finite() && weight > 0.0 {
            weight
        } else {
            1.0
        };
        self
    }

    #[must_use]
    pub fn with_min_extent(mut self, min_extent: f32) -> Self {
        self.min_extent = if min_extent.is_finite() && min_extent > 0.0 {
            min_extent
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub const fn with_ghost_policy(mut self, policy: GhostPolicy) -> Self {
        self.ghost_policy = Some(policy);
        self
    }

    #[must_use]
    pub const fn with_external_viewport(mut self, external: bool) -> Self {
        self.external_viewport = external;
        self
    }

    #[must_use]
    pub const fn resolve_ghost_policy(&self, default_policy: GhostPolicy) -> GhostPolicy {
        let base = match self.ghost_policy {
            Some(p) => p,
            None => default_policy,
        };
        if self.external_viewport && matches!(base, GhostPolicy::Snapshot) {
            GhostPolicy::ShellPlaceholder
        } else {
            base
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DynamicSplitPanesConfig {
    pub orientation: SplitOrientation,
    pub handle_size: f32,
    pub ghost_policy: GhostPolicy,
    pub dataset_epoch: u64,
    pub suppressed: bool,
}

impl Default for DynamicSplitPanesConfig {
    fn default() -> Self {
        Self::new(SplitOrientation::Horizontal)
    }
}

impl DynamicSplitPanesConfig {
    #[must_use]
    pub const fn new(orientation: SplitOrientation) -> Self {
        Self {
            orientation,
            handle_size: 4.0,
            ghost_policy: GhostPolicy::Snapshot,
            dataset_epoch: 0,
            suppressed: false,
        }
    }

    #[must_use]
    pub fn with_handle_size(mut self, handle_size: f32) -> Self {
        self.handle_size = if handle_size.is_finite() && handle_size >= 0.0 {
            handle_size
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub const fn with_ghost_policy(mut self, policy: GhostPolicy) -> Self {
        self.ghost_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_dataset_epoch(mut self, dataset_epoch: u64) -> Self {
        self.dataset_epoch = dataset_epoch;
        self
    }

    #[must_use]
    pub const fn with_suppressed(mut self, suppressed: bool) -> Self {
        self.suppressed = suppressed;
        self
    }
}

#[derive(Clone, Debug)]
pub struct DynamicExitingPane {
    pub key: u64,
    pub motion: PresenceMotion,
    pub ghost: GhostSnapshotPayload,
}

#[derive(Clone, Debug, Default)]
pub struct DynamicSplitPanesSyncOutcome {
    pub is_transitioning: bool,
    pub orientation_preempted: bool,
    pub content_opacity: f32,
}

#[derive(Clone, Debug, Default)]
pub struct DynamicSplitPanesRuntimeState {
    last_order: Vec<u64>,
    last_policies: FxHashMap<u64, GhostPolicy>,
    last_dataset_epoch: Option<u64>,
    entering_panes: FxHashMap<u64, PresenceMotion>,
    exiting_panes: Vec<DynamicExitingPane>,
    reordering_keys: FxHashSet<u64>,
    reorder_elapsed: f32,
    reorder_duration: f32,
    orientation_fade: OrientationCrossFadeState,
    needs_layout_align: bool,
    last_container_bounds: Rect,
    last_container_primitives: Vec<GpuPrimitiveInstance>,
    last_container_payloads: Vec<GpuPayload>,
    last_pane_snapshots: FxHashMap<u64, (Rect, Vec<GpuPrimitiveInstance>, Vec<GpuPayload>)>,
}

impl DynamicSplitPanesRuntimeState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_container_snapshot(
        &mut self,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        policy: GhostPolicy,
    ) {
        self.last_container_bounds = bounds;
        self.last_container_payloads.clear();
        if policy.captures_primitives() {
            self.last_container_primitives.clear();
            self.last_container_primitives.extend_from_slice(primitives);
        } else {
            self.last_container_primitives.clear();
        }
    }

    pub fn record_container_snapshot_with_payloads(
        &mut self,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
        policy: GhostPolicy,
    ) {
        self.last_container_bounds = bounds;
        if policy.captures_primitives() {
            collect_primitives_with_payloads(
                primitives,
                collector_payloads,
                &mut self.last_container_primitives,
                &mut self.last_container_payloads,
            );
        } else {
            self.last_container_primitives.clear();
            self.last_container_payloads.clear();
        }
    }

    pub fn record_pane_snapshot(
        &mut self,
        pane_key: u64,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        policy: GhostPolicy,
    ) {
        let entry = self
            .last_pane_snapshots
            .entry(pane_key)
            .or_insert_with(|| (Rect::ZERO, Vec::new(), Vec::new()));
        entry.0 = bounds;
        entry.2.clear();
        if policy.captures_primitives() {
            entry.1.clear();
            entry.1.extend_from_slice(primitives);
        } else {
            entry.1.clear();
        }
    }

    pub fn record_pane_snapshot_with_payloads(
        &mut self,
        pane_key: u64,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
        policy: GhostPolicy,
    ) {
        let entry = self
            .last_pane_snapshots
            .entry(pane_key)
            .or_insert_with(|| (Rect::ZERO, Vec::new(), Vec::new()));
        entry.0 = bounds;
        if policy.captures_primitives() {
            collect_primitives_with_payloads(
                primitives,
                collector_payloads,
                &mut entry.1,
                &mut entry.2,
            );
        } else {
            entry.1.clear();
            entry.2.clear();
        }
    }

    pub fn sync_panes(
        &mut self,
        panes: &[(u64, GhostPolicy)],
        config: &DynamicSplitPanesConfig,
        policy: MotionPolicy,
        external_suppression: PresenceSuppressionReason,
    ) -> DynamicSplitPanesSyncOutcome {
        let mut seen_keys = FxHashSet::with_capacity_and_hasher(panes.len(), Default::default());
        for &(k, _) in panes {
            debug_assert!(
                seen_keys.insert(k),
                "DynamicSplitPanesRuntimeState::sync_panes: duplicate pane_key {k:#x}"
            );
        }
        let mut suppression = external_suppression;
        if config.suppressed {
            suppression |= PresenceSuppressionReason::DRAG_PREEMPT;
        }
        let is_first_frame = self.last_dataset_epoch.is_none();
        if let Some(prev_epoch) = self.last_dataset_epoch {
            if prev_epoch != config.dataset_epoch {
                suppression |= PresenceSuppressionReason::DATASET_EPOCH_CHANGE;
            }
        }
        self.last_dataset_epoch = Some(config.dataset_epoch);

        let orientation_preempted = self.orientation_fade.sync_orientation_with_payloads(
            config.orientation,
            config.ghost_policy,
            policy,
            suppression,
            self.last_container_bounds,
            &self.last_container_primitives,
            &self.last_container_payloads,
        );

        let current_order: Vec<u64> = panes.iter().map(|(k, _)| *k).collect();
        let current_set: FxHashSet<u64> = current_order.iter().copied().collect();

        if is_first_frame {
            self.last_order = current_order;
            self.last_policies = panes.iter().copied().collect();
            return DynamicSplitPanesSyncOutcome {
                is_transitioning: self.is_transitioning(),
                orientation_preempted,
                content_opacity: self.orientation_fade.incoming_opacity(),
            };
        }

        if orientation_preempted || suppression.suppresses_exit() {
            self.entering_panes.clear();
            self.exiting_panes.clear();
            self.reordering_keys.clear();
            self.reorder_elapsed = 0.0;
            self.last_order = current_order;
            self.last_policies = panes.iter().copied().collect();
            return DynamicSplitPanesSyncOutcome {
                is_transitioning: self.orientation_fade.is_active(),
                orientation_preempted,
                content_opacity: self.orientation_fade.incoming_opacity(),
            };
        }

        let prev_positions: FxHashMap<u64, usize> = self
            .last_order
            .iter()
            .enumerate()
            .map(|(i, &k)| (k, i))
            .collect();

        let mut animated_budget =
            self.entering_panes.len() + self.exiting_panes.len() + self.reordering_keys.len();

        let removed_keys: Vec<u64> = self
            .last_order
            .iter()
            .copied()
            .filter(|k| !current_set.contains(k))
            .collect();
        for removed_key in removed_keys {
            self.entering_panes.remove(&removed_key);
            self.reordering_keys.remove(&removed_key);
            let prev_snapshot = self.last_pane_snapshots.remove(&removed_key);
            let pane_policy = self
                .last_policies
                .get(&removed_key)
                .copied()
                .unwrap_or(config.ghost_policy);
            if !pane_policy.allows_ghost() || animated_budget >= MAX_ANIMATED_ITEMS {
                continue;
            }
            let opts = PresenceMotionOptions::new(
                MotionToken::OverlayEnter,
                MotionToken::OverlayExit,
                MotionCategory::LayoutTransition,
                MotionCategory::SurfaceFade,
                pane_policy,
            );
            let mut motion = PresenceMotion::settled(true, opts);
            let outcome = motion.reverse_to_exit(
                opts.movement_category,
                opts.fade_category,
                policy,
                suppression,
            );
            if outcome.keep_animating {
                let (pane_bounds, pane_prims, pane_payloads) = prev_snapshot
                    .as_ref()
                    .map_or((Rect::ZERO, &[][..], &[][..]), |(b, p, pl)| {
                        (*b, p.as_slice(), pl.as_slice())
                    });
                let ghost = if pane_payloads.is_empty() {
                    GhostSnapshotPayload::capture_for_policy(pane_policy, pane_bounds, pane_prims)
                } else {
                    GhostSnapshotPayload::capture_for_policy_with_payloads(
                        pane_policy,
                        pane_bounds,
                        pane_prims,
                        pane_payloads,
                    )
                };
                if ghost.is_active() {
                    self.exiting_panes.retain(|e| e.key != removed_key);
                    self.exiting_panes.push(DynamicExitingPane {
                        key: removed_key,
                        motion,
                        ghost,
                    });
                    animated_budget += 1;
                }
            }
        }

        for (idx, &(pane_key, pane_policy)) in panes.iter().enumerate() {
            if let Some(exiting_pos) = self.exiting_panes.iter().position(|e| e.key == pane_key) {
                let mut exiting = self.exiting_panes.remove(exiting_pos);
                let outcome = exiting.motion.reverse_to_enter(
                    MotionCategory::LayoutTransition,
                    MotionCategory::SurfaceFade,
                    policy,
                    suppression,
                );
                if outcome.keep_animating {
                    self.entering_panes.insert(pane_key, exiting.motion);
                }
                continue;
            }
            match prev_positions.get(&pane_key).copied() {
                None => {
                    if animated_budget >= MAX_ANIMATED_ITEMS {
                        continue;
                    }
                    let opts = PresenceMotionOptions::new(
                        MotionToken::OverlayEnter,
                        MotionToken::OverlayExit,
                        MotionCategory::LayoutTransition,
                        MotionCategory::SurfaceFade,
                        pane_policy,
                    );
                    let mut motion = PresenceMotion::settled(false, opts);
                    let outcome = motion.reverse_to_enter(
                        opts.movement_category,
                        opts.fade_category,
                        policy,
                        suppression,
                    );
                    if outcome.keep_animating {
                        self.entering_panes.insert(pane_key, motion);
                        animated_budget += 1;
                    }
                }
                Some(prev_idx) if prev_idx != idx => {
                    if !policy.should_snap_for(MotionCategory::LayoutTransition, false)
                        && animated_budget < MAX_ANIMATED_ITEMS
                        && self.reordering_keys.insert(pane_key)
                    {
                        self.reorder_elapsed = 0.0;
                        self.reorder_duration = DEFAULT_ORIENTATION_CROSS_FADE_SECS;
                        animated_budget += 1;
                    }
                }
                Some(_) => {}
            }
        }

        self.last_order = current_order;
        self.last_policies = panes.iter().copied().collect();

        DynamicSplitPanesSyncOutcome {
            is_transitioning: self.is_transitioning(),
            orientation_preempted,
            content_opacity: self.orientation_fade.incoming_opacity(),
        }
    }

    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> (bool, bool, bool) {
        let mut changed = false;

        let (fade_changed, fade_still) = self.orientation_fade.step(dt, policy);
        changed |= fade_changed;

        let mut settled_entering = Vec::new();
        for (&k, motion) in &mut self.entering_panes {
            let outcome = motion.step(
                dt,
                MotionCategory::LayoutTransition,
                MotionCategory::SurfaceFade,
                policy,
                PresenceSuppressionReason::NONE,
            );
            changed = true;
            if !outcome.keep_animating {
                settled_entering.push(k);
            }
        }
        for k in settled_entering {
            self.entering_panes.remove(&k);
        }

        if !self.exiting_panes.is_empty() {
            let mut still_exiting = Vec::with_capacity(self.exiting_panes.len());
            for mut exiting in self.exiting_panes.drain(..) {
                let outcome = exiting.motion.step(
                    dt,
                    MotionCategory::LayoutTransition,
                    MotionCategory::SurfaceFade,
                    policy,
                    PresenceSuppressionReason::NONE,
                );
                changed = true;
                if outcome.keep_animating && !outcome.clear_ghost {
                    still_exiting.push(exiting);
                }
            }
            self.exiting_panes = still_exiting;
        }

        if !self.reordering_keys.is_empty() {
            changed = true;
            if policy.should_snap_for(MotionCategory::LayoutTransition, false) {
                self.reordering_keys.clear();
                self.reorder_elapsed = 0.0;
            } else {
                let dur = policy
                    .effective_duration_for(
                        MotionCategory::LayoutTransition,
                        DurationToken::PopupSlide,
                    )
                    .max(1e-4);
                self.reorder_elapsed += dt.max(0.0);
                if self.reorder_elapsed >= dur {
                    self.reordering_keys.clear();
                    self.reorder_elapsed = 0.0;
                }
            }
        }

        let still_animating = fade_still
            || !self.entering_panes.is_empty()
            || !self.exiting_panes.is_empty()
            || !self.reordering_keys.is_empty();
        let needs_layout = changed && !still_animating;
        if needs_layout {
            self.needs_layout_align = true;
        }
        (changed, still_animating, needs_layout)
    }

    pub fn snap_all(&mut self) -> bool {
        let was_active = self.is_transitioning();
        self.orientation_fade.snap();
        self.entering_panes.clear();
        self.exiting_panes.clear();
        self.reordering_keys.clear();
        self.reorder_elapsed = 0.0;
        was_active
    }

    #[inline]
    #[must_use]
    pub fn is_transitioning(&self) -> bool {
        self.orientation_fade.is_active()
            || !self.entering_panes.is_empty()
            || !self.exiting_panes.is_empty()
            || !self.reordering_keys.is_empty()
    }

    #[inline]
    #[must_use]
    pub fn exiting_pane_count(&self) -> usize {
        self.exiting_panes.len()
    }

    #[inline]
    #[must_use]
    pub fn entering_pane_count(&self) -> usize {
        self.entering_panes.len()
    }

    #[inline]
    #[must_use]
    pub fn reordering_pane_count(&self) -> usize {
        self.reordering_keys.len()
    }

    #[inline]
    #[must_use]
    pub fn exiting_panes(&self) -> &[DynamicExitingPane] {
        &self.exiting_panes
    }

    #[inline]
    #[must_use]
    pub const fn orientation_fade(&self) -> &OrientationCrossFadeState {
        &self.orientation_fade
    }

    #[must_use]
    pub fn pane_enter_opacity(&self, pane_key: u64, policy: MotionPolicy) -> f32 {
        let enter_op = self.entering_panes.get(&pane_key).map_or(1.0, |m| {
            m.sample(
                MotionCategory::LayoutTransition,
                MotionCategory::SurfaceFade,
                policy,
            )
            .opacity
        });
        (enter_op * self.orientation_fade.incoming_opacity()).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghost_snapshot_payload_preserves_and_relocates_glyph_payloads() {
        let mut src_payloads = vec![GpuPayload::default(); 8];
        let uv_payload = GpuPayload {
            p0: [0.25, 0.5],
            p1: [0.375, 0.625],
            ..Default::default()
        };
        src_payloads.push(uv_payload);
        let glyph = GpuPrimitiveInstance {
            prim_type_and_flags: u32::from(unbound_gpu::data::PrimType::Glyph as u8),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
            extra_payload_idx: 8,
            ..Default::default()
        };
        let ghost = GhostSnapshotPayload::capture_for_policy_with_payloads(
            GhostPolicy::Snapshot,
            Rect::new(0.0, 0.0, 120.0, 80.0),
            &[glyph],
            &src_payloads,
        );
        let mut collector = unbound_widgets::SceneCollector::new(0);
        collector.payloads.push(GpuPayload {
            p0: [7.0, 7.0],
            p1: [8.0, 8.0],
            ..Default::default()
        });
        let replayed = replay_ghost_payload_into_collector(&mut collector, &ghost, 10, 0.5);
        assert_eq!(replayed, 1);
        assert_eq!(collector.primitives.len(), 1);
        let idx = collector.primitives[0].extra_payload_idx as usize;
        assert_eq!(idx, 1);
        let got = collector.payloads[idx];
        assert_eq!((got.p0, got.p1), (uv_payload.p0, uv_payload.p1));
    }
}
