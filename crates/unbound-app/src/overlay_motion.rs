use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::hash_map::Entry;
use unbound_anim::{
    GhostPolicy, MotionCategory, MotionPolicy, PopupSlideMotion, PopupSlideSample,
    PresenceSuppressionReason, SlideEdge, satisfies_no_double_image, shadow_safe_clip_rect,
};
use unbound_gpu::GpuTransform;
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_widgets::{OverlayMotionKind, Placement, SceneCollector, WidgetOutput};

pub(crate) const POPUP_SLIDE_SCOPE_BEGIN_SALT: u64 = 0x5053_4C42;

pub(crate) const POPUP_SLIDE_SCOPE_END_SALT: u64 = 0x5053_4C45;

pub(crate) const OVERLAY_ATOMIC_Z_SPAN: u16 = 63;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OverlayMotionTickResult {
    pub active: bool,
    pub any_changed: bool,
    pub converged_this_frame: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct OverlayMotionGroup {
    pub root_key: u64,
    pub depth: u16,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OverlayGhostSnapshot {
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub canvas_primitives: Vec<GpuPrimitiveInstance>,
    pub payloads: Vec<GpuPayload>,
    pub panel_rect: Rect,
    pub parent_clip_rect: Option<Rect>,
    pub edge: SlideEdge,
    pub z_base: u16,
    pub shell_placeholder: bool,
}

#[derive(Clone, Debug)]
struct OverlayMotionEntry {
    motion: PopupSlideMotion,
    ghost: Option<OverlayGhostSnapshot>,
    ghost_captured: bool,
    live_mounted: bool,
    panel_rect: Rect,
    parent_clip_rect: Option<Rect>,
    edge: SlideEdge,
    z_base: u16,
    ghost_policy: GhostPolicy,
    group: Option<OverlayMotionGroup>,
}

impl OverlayMotionEntry {
    #[inline]
    fn has_active_ghost(&self) -> bool {
        !self.live_mounted && self.ghost_captured && self.ghost.is_some()
    }

    #[inline]
    fn active_ghost(&self) -> Option<&OverlayGhostSnapshot> {
        self.ghost_captured.then_some(self.ghost.as_ref()).flatten()
    }

    #[inline]
    fn assert_no_double_image(&self) {
        debug_assert!(
            satisfies_no_double_image(self.live_mounted, self.has_active_ghost()),
            "OverlayMotion invariant violated: live_mounted={} and ghost_active={} cannot both be true",
            self.live_mounted,
            self.has_active_ghost()
        );
    }
}

fn ghost_slice_matches_cached(
    raw_slice: &[GpuPrimitiveInstance],
    cached_slice: &[GpuPrimitiveInstance],
    collector_payloads: &[GpuPayload],
    cached_payloads: &[GpuPayload],
    payload_cursor: &mut usize,
) -> bool {
    let mut cached_idx = 0usize;
    for &raw in raw_slice {
        let mut expected = raw;
        if WidgetOutput::primitive_uses_payload(&expected) {
            let Some(&raw_payload) = collector_payloads.get(expected.extra_payload_idx as usize)
            else {
                continue;
            };
            let Some(&cached_payload) = cached_payloads.get(*payload_cursor) else {
                return false;
            };
            if cached_payload != raw_payload {
                return false;
            }
            expected.extra_payload_idx = u32::try_from(*payload_cursor).unwrap_or(u32::MAX);
            *payload_cursor += 1;
        }
        expected.transform_idx = 0;
        expected.clip_idx = CLIP_NONE;
        let Some(&cached_prim) = cached_slice.get(cached_idx) else {
            return false;
        };
        if cached_prim != expected {
            return false;
        }
        cached_idx += 1;
    }
    cached_idx == cached_slice.len()
}

#[inline]
#[must_use]
pub(crate) const fn slide_edge_from_placement(placement: Option<Placement>) -> SlideEdge {
    match placement {
        Some(Placement::Top | Placement::TopStart | Placement::TopEnd) => SlideEdge::FromBottom,
        _ => SlideEdge::FromTop,
    }
}

#[inline]
#[must_use]
pub(crate) const fn resolve_overlay_channels(policy: MotionPolicy) -> (bool, bool) {
    let move_enabled = !policy.should_snap_for(MotionCategory::Movement, false);
    let fade_enabled = !policy.should_snap_for(MotionCategory::SurfaceFade, false);
    (move_enabled, fade_enabled)
}

#[inline]
#[must_use]
pub(crate) const fn driving_category(policy: MotionPolicy) -> Option<MotionCategory> {
    let (move_enabled, fade_enabled) = resolve_overlay_channels(policy);
    if move_enabled {
        Some(MotionCategory::Movement)
    } else if fade_enabled {
        Some(MotionCategory::SurfaceFade)
    } else {
        None
    }
}

#[inline]
#[must_use]
pub(crate) fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let min_x = a.origin.x.max(b.origin.x);
    let min_y = a.origin.y.max(b.origin.y);
    let max_x = a.max().x.min(b.max().x);
    let max_y = a.max().y.min(b.max().y);
    (max_x > min_x && max_y > min_y).then(|| Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

#[inline]
#[must_use]
pub(crate) fn resolve_shadow_safe_clip_with_parent(
    panel_rect: Rect,
    edge: SlideEdge,
    parent_clip_rect: Option<Rect>,
) -> Option<Rect> {
    let safe_clip = shadow_safe_clip_rect(panel_rect, edge);
    match parent_clip_rect {
        Some(parent) => intersect_rect(safe_clip, parent),
        None => Some(safe_clip),
    }
}

#[inline]
#[must_use]
pub(crate) fn current_parent_clip_rect(collector: &SceneCollector) -> Option<Rect> {
    let idx = collector.active_clip_index();
    if idx == CLIP_NONE {
        return None;
    }
    let node = collector.clips.get(idx as usize)?;
    let [min_x, min_y, max_x, max_y] = node.aabb_clip;
    if !min_x.is_finite()
        || !min_y.is_finite()
        || !max_x.is_finite()
        || !max_y.is_finite()
        || max_x <= min_x
        || max_y <= min_y
        || (max_x - min_x) > 1.0e7
        || (max_y - min_y) > 1.0e7
    {
        return None;
    }
    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

#[inline]
#[must_use]
fn sample_orthogonal(
    motion: &PopupSlideMotion,
    panel_rect: Rect,
    edge: SlideEdge,
    parent_clip_rect: Option<Rect>,
    policy: MotionPolicy,
) -> Option<(PopupSlideSample, bool)> {
    let (move_enabled, fade_enabled) = resolve_overlay_channels(policy);
    if !motion.is_active() || (!move_enabled && !fade_enabled) {
        return None;
    }
    let raw = motion.sample(panel_rect);
    let (offset, clip_rect, fully_clipped) = if move_enabled {
        match resolve_shadow_safe_clip_with_parent(panel_rect, edge, parent_clip_rect) {
            Some(c) => (raw.offset, Some(c), false),
            None => (raw.offset, None, true),
        }
    } else {
        (Vec2::ZERO, parent_clip_rect, false)
    };
    let opacity = if fade_enabled { raw.opacity } else { 1.0 };
    Some((
        PopupSlideSample {
            progress: raw.progress,
            offset,
            opacity,
            clip_rect,
        },
        fully_clipped,
    ))
}

#[inline]
fn clamp_ghost_primitive_z_and_opacity(
    raw: GpuPrimitiveInstance,
    z_base: u16,
    opacity_scale: f32,
) -> GpuPrimitiveInstance {
    let mut p = raw;
    let z_max = z_base.saturating_add(OVERLAY_ATOMIC_Z_SPAN);
    let clamped_z = p.depth_u16().clamp(z_base, z_max);
    let new_op = (p.opacity() * opacity_scale).clamp(0.0, 1.0);
    p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(clamped_z, new_op);
    p
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OverlayMotionRuntime {
    entries: FxHashMap<u64, OverlayMotionEntry>,
    seen_this_frame: FxHashSet<u64>,
    scratch_keys: Vec<u64>,
    frame_newly_started: Vec<(u64, Rect, Option<OverlayMotionGroup>)>,
    active_count: usize,
    active_exiting_count: usize,
    last_viewport: Option<Vec2>,
    frame_suppression: PresenceSuppressionReason,
    last_replayed_ghost_count: usize,
    #[cfg(test)]
    last_replayed_clips: FxHashMap<u64, Option<Rect>>,
    #[cfg(test)]
    ghost_snapshot_rebuilds: usize,
}

impl OverlayMotionRuntime {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    fn is_entry_active_exiting(entry: &OverlayMotionEntry) -> bool {
        entry.has_active_ghost() && entry.motion.is_active()
    }

    #[inline]
    fn update_counters_delta(
        &mut self,
        was_active: bool,
        now_active: bool,
        was_exiting: bool,
        now_exiting: bool,
    ) {
        match (was_active, now_active) {
            (false, true) => self.active_count += 1,
            (true, false) => self.active_count -= 1,
            _ => {}
        }
        match (was_exiting, now_exiting) {
            (false, true) => self.active_exiting_count += 1,
            (true, false) => self.active_exiting_count -= 1,
            _ => {}
        }
    }

    #[inline]
    fn remove_entry_and_update_counters(&mut self, key: u64) {
        if let Some(removed) = self.entries.remove(&key) {
            if removed.motion.is_active() {
                self.active_count -= 1;
            }
            if Self::is_entry_active_exiting(&removed) {
                self.active_exiting_count -= 1;
            }
        }
    }

    #[inline]
    fn assert_counters_sync(&self) {
        #[cfg(debug_assertions)]
        {
            let actual_active = self
                .entries
                .values()
                .filter(|e| e.motion.is_active())
                .count();
            let actual_exiting = self
                .entries
                .values()
                .filter(|e| Self::is_entry_active_exiting(e))
                .count();
            debug_assert_eq!(
                self.active_count, actual_active,
                "OverlayMotionRuntime active_count out of sync"
            );
            debug_assert_eq!(
                self.active_exiting_count, actual_exiting,
                "OverlayMotionRuntime active_exiting_count out of sync"
            );
        }
    }

    #[inline]
    fn should_cancel_exiting_overlay(
        new_key: u64,
        new_rect: Rect,
        new_group: Option<OverlayMotionGroup>,
        exiting_key: u64,
        exiting_rect: Rect,
        exiting_group: Option<OverlayMotionGroup>,
    ) -> bool {
        if exiting_key == new_key {
            return false;
        }
        if let (Some(ng), Some(eg)) = (new_group, exiting_group) {
            if ng.root_key == eg.root_key {
                return eg.depth >= ng.depth;
            }
        }
        intersect_rect(new_rect, exiting_rect).is_some()
    }

    #[cfg(test)]
    pub(crate) fn begin_frame(&mut self) {
        self.begin_frame_with_context(None, PresenceSuppressionReason::NONE);
    }

    pub(crate) fn begin_frame_with_context(
        &mut self,
        viewport: Option<Vec2>,
        suppression: PresenceSuppressionReason,
    ) {
        self.seen_this_frame.clear();
        self.frame_newly_started.clear();
        self.last_replayed_ghost_count = 0;
        #[cfg(test)]
        self.last_replayed_clips.clear();

        let mut effective = suppression;
        if let Some(vp) = viewport {
            if let Some(prev) = self.last_viewport {
                if (prev.x - vp.x).abs() > 0.5 || (prev.y - vp.y).abs() > 0.5 {
                    effective |= PresenceSuppressionReason::RESIZE;
                }
            }
            self.last_viewport = Some(vp);
        }
        self.frame_suppression = effective;
        if effective.suppresses_exit() {
            self.invalidate_exiting_ghosts(effective);
        }
    }

    pub(crate) fn invalidate_exiting_ghosts(&mut self, reason: PresenceSuppressionReason) {
        if !reason.suppresses_exit() {
            return;
        }
        let mut removed_active = 0usize;
        let mut removed_exiting = 0usize;
        self.entries.retain(|_, entry| {
            if entry.live_mounted {
                entry.ghost_captured = false;
                true
            } else {
                if entry.motion.is_active() {
                    removed_active += 1;
                }
                if Self::is_entry_active_exiting(entry) {
                    removed_exiting += 1;
                }
                false
            }
        });
        self.active_count -= removed_active;
        self.active_exiting_count -= removed_exiting;
        self.assert_counters_sync();
    }

    #[cfg(test)]
    pub(crate) fn end_frame(&mut self) {
        let policy = MotionPolicy::normal();
        let suppression = self.frame_suppression;
        self.reconcile_end_frame(policy, suppression);
    }

    pub(crate) fn end_frame_and_replay(
        &mut self,
        collector: &mut SceneCollector,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> usize {
        let combined_suppression = self.frame_suppression | suppression;
        self.reconcile_end_frame(policy, combined_suppression);
        if combined_suppression.suppresses_exit() || driving_category(policy).is_none() {
            self.invalidate_exiting_ghosts(PresenceSuppressionReason::POLICY_DISABLED);
            self.last_replayed_ghost_count = 0;
            return 0;
        }
        if self.active_exiting_count == 0 {
            self.last_replayed_ghost_count = 0;
            self.assert_counters_sync();
            return 0;
        }

        let saved_z_guard = collector.active_z_guard();
        let mut replayed = 0usize;
        self.scratch_keys.clear();
        for (&key, entry) in &self.entries {
            entry.assert_no_double_image();
            if entry.live_mounted {
                continue;
            }
            let Some(ghost) = entry.active_ghost() else {
                self.scratch_keys.push(key);
                continue;
            };
            if !entry.motion.is_active() {
                self.scratch_keys.push(key);
                continue;
            }
            let Some((sample, fully_clipped)) = sample_orthogonal(
                &entry.motion,
                ghost.panel_rect,
                ghost.edge,
                ghost.parent_clip_rect,
                policy,
            ) else {
                self.scratch_keys.push(key);
                continue;
            };
            #[cfg(test)]
            self.last_replayed_clips.insert(key, sample.clip_rect);
            if fully_clipped {
                continue;
            }
            if !ghost.shell_placeholder
                && ghost.primitives.is_empty()
                && ghost.canvas_primitives.is_empty()
            {
                continue;
            }
            Self::replay_ghost_into_collector(collector, ghost, sample);
            replayed += 1;
        }
        collector.set_active_z_guard(saved_z_guard);
        while let Some(key) = self.scratch_keys.pop() {
            self.remove_entry_and_update_counters(key);
        }
        self.last_replayed_ghost_count = replayed;
        self.assert_counters_sync();
        replayed
    }

    fn reconcile_end_frame(
        &mut self,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) {
        let drive_cat = driving_category(policy);
        let suppress_exit = suppression.suppresses_exit() || drive_cat.is_none();
        self.scratch_keys.clear();

        let mut active_delta: isize = 0;
        let mut exiting_delta: isize = 0;

        for (&key, entry) in &mut self.entries {
            if self.seen_this_frame.contains(&key) {
                let was_exiting = Self::is_entry_active_exiting(entry);
                entry.live_mounted = true;
                let now_exiting = Self::is_entry_active_exiting(entry);
                if was_exiting && !now_exiting {
                    exiting_delta -= 1;
                }
                continue;
            }
            let was_active = entry.motion.is_active();
            let was_exiting = Self::is_entry_active_exiting(entry);

            if suppress_exit || !entry.ghost_policy.allows_ghost() {
                entry.ghost_captured = false;
                self.scratch_keys.push(key);
            } else if entry.live_mounted {
                entry.live_mounted = false;
                let exiting_rect = entry
                    .active_ghost()
                    .map_or(entry.panel_rect, |g| g.panel_rect);
                let cancelled_by_new =
                    self.frame_newly_started
                        .iter()
                        .any(|&(new_key, new_rect, new_group)| {
                            Self::should_cancel_exiting_overlay(
                                new_key,
                                new_rect,
                                new_group,
                                key,
                                exiting_rect,
                                entry.group,
                            )
                        });
                if cancelled_by_new || !entry.ghost_captured || entry.ghost.is_none() {
                    entry.ghost_captured = false;
                    self.scratch_keys.push(key);
                } else {
                    let cat = drive_cat.unwrap_or(MotionCategory::Movement);
                    let exiting = entry.motion.reverse_to_exit(cat, policy);
                    if !exiting {
                        entry.ghost_captured = false;
                        self.scratch_keys.push(key);
                    }
                }
            } else if !entry.motion.is_active() || !entry.ghost_captured || entry.ghost.is_none() {
                entry.ghost_captured = false;
                self.scratch_keys.push(key);
            }

            let now_active = entry.motion.is_active();
            let now_exiting = Self::is_entry_active_exiting(entry);
            active_delta += (now_active as isize) - (was_active as isize);
            exiting_delta += (now_exiting as isize) - (was_exiting as isize);
        }

        self.active_count = self
            .active_count
            .checked_add_signed(active_delta)
            .expect("OverlayMotionRuntime active_count underflow/overflow");
        self.active_exiting_count = self
            .active_exiting_count
            .checked_add_signed(exiting_delta)
            .expect("OverlayMotionRuntime active_exiting_count underflow/overflow");

        while let Some(key) = self.scratch_keys.pop() {
            self.remove_entry_and_update_counters(key);
        }
        self.assert_counters_sync();
    }

    fn replay_ghost_into_collector(
        collector: &mut SceneCollector,
        ghost: &OverlayGhostSnapshot,
        sample: PopupSlideSample,
    ) {
        let z_band = crate::z_band_for_base(ghost.z_base);
        collector.set_active_z_guard(Some((ghost.z_base, z_band)));

        let clip_idx = if let Some(clip_rect) = sample.clip_rect {
            collector.push_visual_clip(
                GpuClipNode::from_aabb(clip_rect.to_min_max_array()),
                clip_rect,
            );
            collector.active_clip_index()
        } else {
            CLIP_NONE
        };

        let tx_idx = if sample.offset.x.abs() > 1e-4 || sample.offset.y.abs() > 1e-4 {
            collector.push_visual_transform(GpuTransform::from_affine(Affine2::translation(
                sample.offset,
            )));
            collector.active_transform_index()
        } else {
            0
        };

        let opacity_scale = sample.opacity.clamp(0.0, 1.0);
        if opacity_scale > 1e-4 {
            if ghost.shell_placeholder {
                if ghost.panel_rect.size.x > 0.0 && ghost.panel_rect.size.y > 0.0 {
                    let mut p = crate::presence::make_shell_placeholder_prim(
                        ghost.panel_rect,
                        ghost.z_base,
                        opacity_scale,
                    );
                    p.clip_idx = clip_idx;
                    p.transform_idx = tx_idx;
                    collector.primitives.push(p);
                }
            } else {
                let payload_base = u32::try_from(collector.payloads.len()).unwrap_or(u32::MAX);
                if !ghost.payloads.is_empty() {
                    collector.payloads.extend_from_slice(&ghost.payloads);
                }
                for &raw in &ghost.primitives {
                    let mut p =
                        clamp_ghost_primitive_z_and_opacity(raw, ghost.z_base, opacity_scale);
                    p.clip_idx = clip_idx;
                    p.transform_idx = tx_idx;
                    if WidgetOutput::primitive_uses_payload(&p) {
                        p.extra_payload_idx = p.extra_payload_idx.saturating_add(payload_base);
                    }
                    collector.primitives.push(p);
                }
                for &raw in &ghost.canvas_primitives {
                    let mut p =
                        clamp_ghost_primitive_z_and_opacity(raw, ghost.z_base, opacity_scale);
                    p.clip_idx = clip_idx;
                    p.transform_idx = tx_idx;
                    if WidgetOutput::primitive_uses_payload(&p) {
                        p.extra_payload_idx = p.extra_payload_idx.saturating_add(payload_base);
                    }
                    collector.canvas_primitives.push(p);
                }
            }
        }

        if tx_idx != 0 {
            collector.pop_transform();
        }
        if clip_idx != CLIP_NONE {
            collector.pop_clip();
        }
    }

    pub(crate) fn sample_or_start(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        policy: MotionPolicy,
    ) -> Option<PopupSlideSample> {
        self.sample_or_start_with_meta(
            panel_key,
            panel_rect,
            edge,
            0,
            None,
            GhostPolicy::Snapshot,
            policy,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn sample_or_start_with_meta(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        z_base: u16,
        parent_clip_rect: Option<Rect>,
        ghost_policy: GhostPolicy,
        policy: MotionPolicy,
    ) -> Option<PopupSlideSample> {
        self.sample_or_start_with_group(
            panel_key,
            panel_rect,
            edge,
            z_base,
            parent_clip_rect,
            ghost_policy,
            None,
            policy,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn sample_or_start_with_group(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        z_base: u16,
        parent_clip_rect: Option<Rect>,
        ghost_policy: GhostPolicy,
        group: Option<OverlayMotionGroup>,
        policy: MotionPolicy,
    ) -> Option<PopupSlideSample> {
        self.seen_this_frame.insert(panel_key);
        let drive_cat = driving_category(policy);
        let mut newly_started_or_recovered = false;

        let sample = match self.entries.entry(panel_key) {
            Entry::Vacant(slot) => {
                newly_started_or_recovered = true;
                let motion = if let Some(cat) = drive_cat {
                    PopupSlideMotion::start(edge, cat, policy)
                } else {
                    PopupSlideMotion::settled(edge, true, MotionCategory::Movement)
                };
                let is_active = motion.is_active();
                let sample = sample_orthogonal(&motion, panel_rect, edge, parent_clip_rect, policy)
                    .map(|(s, _)| s);
                slot.insert(OverlayMotionEntry {
                    motion,
                    ghost: None,
                    ghost_captured: false,
                    live_mounted: true,
                    panel_rect,
                    parent_clip_rect,
                    edge,
                    z_base,
                    ghost_policy,
                    group,
                });
                if is_active {
                    self.active_count += 1;
                }
                sample
            }
            Entry::Occupied(mut slot) => {
                let entry = slot.get_mut();
                let was_active = entry.motion.is_active();
                let was_exiting_counted = Self::is_entry_active_exiting(entry);
                let was_non_live = !entry.live_mounted;
                let was_exiting = was_non_live || entry.motion.phase().is_exiting();
                if was_non_live {
                    newly_started_or_recovered = true;
                }
                entry.live_mounted = true;
                if was_non_live || was_exiting {
                    entry.ghost_captured = false;
                }
                entry.panel_rect = panel_rect;
                entry.parent_clip_rect = parent_clip_rect;
                entry.edge = edge;
                if z_base > 0 {
                    entry.z_base = z_base;
                }
                entry.ghost_policy = ghost_policy;
                entry.group = group;
                entry.motion.set_edge(edge);

                if was_exiting {
                    if let Some(cat) = drive_cat {
                        let _ = entry.motion.reverse_to_enter(cat, policy);
                    } else {
                        entry.motion.snap_to_end();
                    }
                } else if entry.motion.is_active() && drive_cat.is_none() {
                    entry.motion.snap_to_end();
                }

                let now_active = entry.motion.is_active();
                let now_exiting_counted = Self::is_entry_active_exiting(entry);
                entry.assert_no_double_image();
                let s =
                    sample_orthogonal(&entry.motion, panel_rect, edge, parent_clip_rect, policy)
                        .map(|(s, _)| s);
                self.update_counters_delta(
                    was_active,
                    now_active,
                    was_exiting_counted,
                    now_exiting_counted,
                );
                s
            }
        };

        if newly_started_or_recovered {
            self.frame_newly_started
                .push((panel_key, panel_rect, group));
            if self.active_exiting_count > 0 {
                self.scratch_keys.clear();
                for (&key, entry) in &self.entries {
                    if !Self::is_entry_active_exiting(entry) {
                        continue;
                    }
                    let exiting_rect = entry
                        .active_ghost()
                        .map_or(entry.panel_rect, |g| g.panel_rect);
                    if Self::should_cancel_exiting_overlay(
                        panel_key,
                        panel_rect,
                        group,
                        key,
                        exiting_rect,
                        entry.group,
                    ) {
                        self.scratch_keys.push(key);
                    }
                }
                while let Some(key) = self.scratch_keys.pop() {
                    self.remove_entry_and_update_counters(key);
                }
            }
        }

        self.assert_counters_sync();
        sample
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn capture_ghost_snapshot(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: SlideEdge,
        z_base: u16,
        parent_clip_rect: Option<Rect>,
        ghost_policy: GhostPolicy,
        primitives: &[GpuPrimitiveInstance],
        canvas_primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
        pushed_opacity: f32,
        policy: MotionPolicy,
    ) {
        if driving_category(policy).is_none()
            || !ghost_policy.allows_ghost()
            || self.frame_suppression.suppresses_exit()
        {
            if let Some(entry) = self.entries.get_mut(&panel_key) {
                let was_exiting = Self::is_entry_active_exiting(entry);
                entry.ghost_captured = false;
                if was_exiting {
                    self.active_exiting_count -= 1;
                }
            }
            self.assert_counters_sync();
            return;
        }
        let Some(entry) = self.entries.get_mut(&panel_key) else {
            return;
        };
        if !entry.live_mounted {
            return;
        }
        let is_shell_placeholder = ghost_policy == GhostPolicy::ShellPlaceholder;
        let restore_opacity = pushed_opacity.is_finite()
            && pushed_opacity > 0.01
            && (pushed_opacity - 1.0).abs() > 1e-4;

        if !restore_opacity && entry.ghost_captured {
            if let Some(cached) = entry.ghost.as_ref() {
                let meta_matches = cached.panel_rect == panel_rect
                    && cached.parent_clip_rect == parent_clip_rect
                    && cached.edge == edge
                    && cached.z_base == z_base
                    && cached.shell_placeholder == is_shell_placeholder;
                if meta_matches {
                    let content_matches = if is_shell_placeholder {
                        true
                    } else {
                        let mut payload_cursor = 0usize;
                        ghost_slice_matches_cached(
                            primitives,
                            &cached.primitives,
                            collector_payloads,
                            &cached.payloads,
                            &mut payload_cursor,
                        ) && ghost_slice_matches_cached(
                            canvas_primitives,
                            &cached.canvas_primitives,
                            collector_payloads,
                            &cached.payloads,
                            &mut payload_cursor,
                        ) && payload_cursor == cached.payloads.len()
                    };
                    if content_matches {
                        entry.panel_rect = panel_rect;
                        entry.parent_clip_rect = parent_clip_rect;
                        entry.edge = edge;
                        if z_base > 0 {
                            entry.z_base = z_base;
                        }
                        entry.ghost_policy = ghost_policy;
                        return;
                    }
                }
            }
        }

        let normalize = |slice: &[GpuPrimitiveInstance],
                         out: &mut Vec<GpuPrimitiveInstance>,
                         out_payloads: &mut Vec<GpuPayload>| {
            out.clear();
            if out.capacity() < slice.len() {
                out.reserve(slice.len() - out.capacity());
            }
            for &raw in slice {
                let mut p = raw;
                if WidgetOutput::primitive_uses_payload(&p) {
                    let Some(&payload) = collector_payloads.get(p.extra_payload_idx as usize)
                    else {
                        continue;
                    };
                    let local_idx = u32::try_from(out_payloads.len()).unwrap_or(u32::MAX);
                    out_payloads.push(payload);
                    p.extra_payload_idx = local_idx;
                }
                p.transform_idx = 0;
                p.clip_idx = CLIP_NONE;
                if restore_opacity {
                    let base_op = (p.opacity() / pushed_opacity).clamp(0.0, 1.0);
                    p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), base_op);
                }
                out.push(p);
            }
        };

        let ghost = entry
            .ghost
            .get_or_insert_with(OverlayGhostSnapshot::default);
        ghost.panel_rect = panel_rect;
        ghost.parent_clip_rect = parent_clip_rect;
        ghost.edge = edge;
        ghost.z_base = z_base;
        ghost.shell_placeholder = is_shell_placeholder;
        ghost.primitives.clear();
        ghost.canvas_primitives.clear();
        ghost.payloads.clear();
        if !is_shell_placeholder {
            normalize(primitives, &mut ghost.primitives, &mut ghost.payloads);
            normalize(
                canvas_primitives,
                &mut ghost.canvas_primitives,
                &mut ghost.payloads,
            );
        }

        entry.panel_rect = panel_rect;
        entry.parent_clip_rect = parent_clip_rect;
        entry.edge = edge;
        if z_base > 0 {
            entry.z_base = z_base;
        }
        entry.ghost_policy = ghost_policy;
        entry.ghost_captured = true;
        #[cfg(test)]
        {
            self.ghost_snapshot_rebuilds += 1;
        }
        self.assert_counters_sync();
    }

    pub(crate) fn tick(&mut self, dt_secs: f32, policy: MotionPolicy) -> OverlayMotionTickResult {
        let mut res = OverlayMotionTickResult::default();
        if self.active_count == 0 {
            self.assert_counters_sync();
            return res;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            res.active = self.has_active_animations();
            return res;
        }
        let drive_cat = driving_category(policy);
        self.scratch_keys.clear();
        let mut finished_active = 0usize;
        let mut finished_exiting = 0usize;

        for (&key, entry) in &mut self.entries {
            if !entry.motion.is_active() {
                continue;
            }
            let was_exiting = Self::is_entry_active_exiting(entry);
            let still_active = if let Some(cat) = drive_cat {
                entry.motion.step(dt_secs, cat, policy)
            } else {
                if entry.live_mounted {
                    entry.motion.snap_to_end();
                } else {
                    entry.motion.snap_to_hidden();
                }
                false
            };
            res.any_changed = true;
            if still_active {
                res.active = true;
            } else {
                res.converged_this_frame = true;
                finished_active += 1;
                if was_exiting {
                    finished_exiting += 1;
                }
                if !entry.live_mounted {
                    self.scratch_keys.push(key);
                }
            }
        }
        self.active_count -= finished_active;
        self.active_exiting_count -= finished_exiting;
        while let Some(key) = self.scratch_keys.pop() {
            self.entries.remove(&key);
        }
        self.assert_counters_sync();
        res
    }

    #[inline]
    #[must_use]
    pub(crate) fn has_active_animations(&self) -> bool {
        self.assert_counters_sync();
        self.active_count > 0
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn ghost_snapshot_rebuilds(&self) -> usize {
        self.ghost_snapshot_rebuilds
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_ghost_count(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.has_active_ghost())
            .count()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_ghost_active(&self, panel_key: u64) -> bool {
        self.entries
            .get(&panel_key)
            .is_some_and(OverlayMotionEntry::has_active_ghost)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_live_mounted(&self, panel_key: u64) -> bool {
        self.entries.get(&panel_key).is_some_and(|e| e.live_mounted)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn phase_of(&self, panel_key: u64) -> Option<unbound_anim::PresencePhase> {
        self.entries.get(&panel_key).map(|e| e.motion.phase())
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn progress_of(&self, panel_key: u64) -> Option<f32> {
        self.entries
            .get(&panel_key)
            .map(|e| e.motion.eased_progress())
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn ghost_z_base(&self, panel_key: u64) -> Option<u16> {
        self.entries
            .get(&panel_key)
            .and_then(|e| e.active_ghost().map(|g| g.z_base))
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn last_replayed_clip(&self, panel_key: u64) -> Option<Option<Rect>> {
        self.last_replayed_clips.get(&panel_key).copied()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn tracked_panel_count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn apply_to_widget_overlays(
        &mut self,
        output: &mut WidgetOutput,
        policy: MotionPolicy,
    ) {
        for overlay in &mut output.overlays {
            if overlay.motion == OverlayMotionKind::PopupSlide && overlay.key != 0 {
                let edge = slide_edge_from_placement(overlay.placement);
                overlay.slide_sample =
                    self.sample_or_start(overlay.key, overlay.bounds, edge, policy);
            }
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct PopupSlideScopeGuard {
    pushed_clip: bool,
    pushed_transform: bool,
    pushed_opacity: bool,
    pushed_opacity_value: Option<f32>,
}

impl PopupSlideScopeGuard {
    #[inline]
    #[must_use]
    pub(crate) const fn pushed_opacity(&self) -> f32 {
        match self.pushed_opacity_value {
            Some(v) => v,
            None => 1.0,
        }
    }

    pub(crate) fn pop(self, collector: &mut SceneCollector) {
        if self.pushed_opacity {
            collector.pop_opacity();
        }
        if self.pushed_transform {
            collector.pop_transform();
        }
        if self.pushed_clip {
            collector.pop_clip();
        }
    }
}

#[must_use]
pub(crate) fn push_popup_slide_scope(
    collector: &mut SceneCollector,
    sample: PopupSlideSample,
) -> PopupSlideScopeGuard {
    let mut guard = PopupSlideScopeGuard::default();
    if let Some(clip_rect) = sample.clip_rect {
        collector.push_visual_clip(
            GpuClipNode::from_aabb(clip_rect.to_min_max_array()),
            clip_rect,
        );
        guard.pushed_clip = true;
    }
    if sample.offset.x.abs() > 1e-4 || sample.offset.y.abs() > 1e-4 {
        collector.push_visual_transform(GpuTransform::from_affine(Affine2::translation(
            sample.offset,
        )));
        guard.pushed_transform = true;
    }
    if sample.opacity < 0.9999 {
        collector.push_opacity(sample.opacity);
        guard.pushed_opacity = true;
        guard.pushed_opacity_value = Some(sample.opacity);
    }
    guard
}

#[cfg(test)]
pub(crate) fn with_popup_slide_scope<R>(
    runtime: &mut OverlayMotionRuntime,
    collector: &mut SceneCollector,
    policy: MotionPolicy,
    panel_key: u64,
    panel_rect: Rect,
    edge: SlideEdge,
    emit: impl FnOnce(&mut SceneCollector) -> R,
) -> R {
    with_popup_slide_scope_with_z(
        runtime,
        collector,
        policy,
        panel_key,
        panel_rect,
        edge,
        0,
        GhostPolicy::Snapshot,
        emit,
    )
}

#[cfg(test)]
#[expect(clippy::too_many_arguments)]
pub(crate) fn with_popup_slide_scope_with_z<R>(
    runtime: &mut OverlayMotionRuntime,
    collector: &mut SceneCollector,
    policy: MotionPolicy,
    panel_key: u64,
    panel_rect: Rect,
    edge: SlideEdge,
    z_base: u16,
    ghost_policy: GhostPolicy,
    emit: impl FnOnce(&mut SceneCollector) -> R,
) -> R {
    with_popup_slide_scope_with_group(
        runtime,
        collector,
        policy,
        panel_key,
        panel_rect,
        edge,
        z_base,
        ghost_policy,
        None,
        emit,
    )
}

#[expect(clippy::too_many_arguments)]
pub(crate) fn with_popup_slide_scope_with_group<R>(
    runtime: &mut OverlayMotionRuntime,
    collector: &mut SceneCollector,
    policy: MotionPolicy,
    panel_key: u64,
    panel_rect: Rect,
    edge: SlideEdge,
    z_base: u16,
    ghost_policy: GhostPolicy,
    group: Option<OverlayMotionGroup>,
    emit: impl FnOnce(&mut SceneCollector) -> R,
) -> R {
    let parent_clip_rect = current_parent_clip_rect(collector);
    let prims_before = collector.primitives.len();
    let canvas_before = collector.canvas_primitives.len();
    let (result, pushed_opacity) = if let Some(sample) = runtime.sample_or_start_with_group(
        panel_key,
        panel_rect,
        edge,
        z_base,
        parent_clip_rect,
        ghost_policy,
        group,
        policy,
    ) {
        let guard = push_popup_slide_scope(collector, sample);
        let op = guard.pushed_opacity();
        let res = emit(collector);
        guard.pop(collector);
        (res, op)
    } else {
        (emit(collector), 1.0)
    };
    runtime.capture_ghost_snapshot(
        panel_key,
        panel_rect,
        edge,
        z_base,
        parent_clip_rect,
        ghost_policy,
        &collector.primitives[prims_before..],
        &collector.canvas_primitives[canvas_before..],
        &collector.payloads,
        pushed_opacity,
        policy,
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::{CategoryMotionPolicy, PresencePhase, shadow_safe_clip_rect};

    fn make_test_prim(z: u16, opacity: f32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, opacity),
            ..Default::default()
        }
    }

    #[test]
    fn first_appearance_starts_at_t0_and_height_change_never_replays() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let key = 0x1001;
        let rect_v1 = Rect::new(100.0, 200.0, 220.0, 160.0);

        rt.begin_frame();
        let s0 = rt
            .sample_or_start(key, rect_v1, SlideEdge::FromTop, policy)
            .expect("first frame must be active");
        rt.end_frame();
        assert_eq!(s0.progress, 0.0);
        assert_eq!(s0.offset, Vec2::new(0.0, -12.0));
        assert_eq!(s0.opacity, 0.0);
        assert_eq!(
            s0.clip_rect,
            Some(shadow_safe_clip_rect(rect_v1, SlideEdge::FromTop))
        );
        assert!(rt.has_active_animations());

        let tick1 = rt.tick(0.075, policy);
        assert!(tick1.active);
        assert!(tick1.any_changed);
        assert!(!tick1.converged_this_frame);

        let rect_v2 = Rect::new(100.0, 200.0, 220.0, 80.0);
        rt.begin_frame();
        let s1 = rt
            .sample_or_start(key, rect_v2, SlideEdge::FromTop, policy)
            .expect("mid frame must remain active");
        rt.end_frame();
        assert!(s1.progress > 0.5 && s1.progress < 1.0);
        assert!(s1.offset.y > -12.0 && s1.offset.y < 0.0);
        assert_eq!(
            s1.clip_rect,
            Some(shadow_safe_clip_rect(rect_v2, SlideEdge::FromTop))
        );

        let tick2 = rt.tick(0.075, policy);
        assert!(!tick2.active);
        assert!(tick2.any_changed);
        assert!(tick2.converged_this_frame);
        assert!(!rt.has_active_animations());

        let rect_v3 = Rect::new(100.0, 200.0, 220.0, 300.0);
        rt.begin_frame();
        assert!(
            rt.sample_or_start(key, rect_v3, SlideEdge::FromTop, policy)
                .is_none()
        );
        rt.end_frame();
        assert!(!rt.has_active_animations());

        let idle = rt.tick(0.016, policy);
        assert_eq!(idle, OverlayMotionTickResult::default());
    }

    #[test]
    fn end_frame_clears_absent_keys_without_ghost_snapshot() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let rect = Rect::new(200.0, 120.0, 180.0, 140.0);
        let sub_a = 0x2001;
        let sub_b = 0x2002;

        rt.begin_frame();
        assert!(
            rt.sample_or_start(sub_a, rect, SlideEdge::FromTop, policy)
                .is_some()
        );
        rt.end_frame();
        assert_eq!(rt.tracked_panel_count(), 1);
        let _ = rt.tick(0.08, policy);

        rt.begin_frame();
        let sb = rt
            .sample_or_start(sub_b, rect, SlideEdge::FromTop, policy)
            .expect("new submenu must start at t = 0");
        rt.end_frame();
        assert_eq!(sb.progress, 0.0);
        assert_eq!(rt.tracked_panel_count(), 1);

        rt.begin_frame();
        rt.end_frame();
        assert_eq!(rt.tracked_panel_count(), 0);
        assert!(!rt.has_active_animations());

        rt.begin_frame();
        let sa_reopen = rt
            .sample_or_start(sub_a, rect, SlideEdge::FromTop, policy)
            .expect("reopened panel must start fresh");
        rt.end_frame();
        assert_eq!(sa_reopen.progress, 0.0);
    }

    #[test]
    fn closing_replays_readonly_ghost_locked_to_atomic_z_base_and_frees_on_converge() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let panel_key = 0x4001;
        let panel_rect = Rect::new(100.0, 100.0, 200.0, 160.0);
        let z_base: u16 = 4096;

        rt.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            panel_key,
            panel_rect,
            SlideEdge::FromTop,
            z_base,
            GhostPolicy::Snapshot,
            |c| {
                c.primitives.push(make_test_prim(z_base + 5, 1.0));
                c.primitives.push(make_test_prim(z_base + 200, 1.0));
                c.primitives
                    .push(make_test_prim(z_base.saturating_sub(50), 1.0));
            },
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);
        assert!(!rt.has_active_animations());
        assert_eq!(rt.ghost_z_base(panel_key), Some(z_base));

        collector.primitives.clear();
        collector.canvas_primitives.clear();
        collector.regions.clear();
        collector.backdrops.clear();

        rt.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert!(rt.is_ghost_active(panel_key));
        assert!(!rt.is_live_mounted(panel_key));
        assert!(rt.has_active_animations());
        assert!(
            collector.regions.is_empty(),
            "exit ghost must emit zero HitRegions"
        );
        assert!(
            collector.backdrops.is_empty(),
            "exit ghost must emit zero BackdropRequests"
        );
        assert_eq!(collector.primitives.len(), 3);
        for p in &collector.primitives {
            let z = p.depth_u16();
            assert!(
                z >= z_base && z <= z_base + OVERLAY_ATOMIC_Z_SPAN,
                "ghost z {z} escaped atomic envelope [{z_base}, {}]",
                z_base + OVERLAY_ATOMIC_Z_SPAN
            );
        }

        let mid = rt.tick(0.060, policy);
        assert!(mid.active);
        collector.primitives.clear();
        rt.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        let replayed_mid =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed_mid, 1);
        assert!(collector.primitives[0].opacity() > 0.0 && collector.primitives[0].opacity() < 1.0);

        let done = rt.tick(0.100, policy);
        assert!(!done.active);
        assert!(done.converged_this_frame);
        assert!(!rt.has_active_animations());
        assert_eq!(rt.active_ghost_count(), 0);
        assert_eq!(rt.tracked_panel_count(), 0);
    }

    #[test]
    fn rapid_reopen_during_exit_cancels_ghost_and_reverses_continuously() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let key = 0x5001;
        let rect = Rect::new(50.0, 60.0, 180.0, 120.0);

        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            1024,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(1024, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        rt.begin_frame();
        assert_eq!(
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            1
        );
        assert!(rt.is_ghost_active(key));
        let _ = rt.tick(0.06, policy);
        let progress_before_reopen = rt.progress_of(key).expect("exiting entry exists");
        assert!(progress_before_reopen > 0.1 && progress_before_reopen < 0.9);

        rt.begin_frame();
        let s_reopen = rt
            .sample_or_start_with_meta(
                key,
                rect,
                SlideEdge::FromTop,
                1024,
                None,
                GhostPolicy::Snapshot,
                policy,
            )
            .expect("reopen mid-exit must remain active");
        assert!((s_reopen.progress - progress_before_reopen).abs() < 1e-5);
        assert!(rt.is_live_mounted(key));
        assert!(!rt.is_ghost_active(key));
        assert_eq!(rt.phase_of(key), Some(PresencePhase::Entering));
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(rt.active_ghost_count(), 0);
    }

    #[test]
    fn shadow_safe_clip_intersects_with_parent_clip_rect() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let key = 0x6001;
        let panel_rect = Rect::new(100.0, 100.0, 200.0, 160.0);
        let parent_clip = Rect::new(120.0, 110.0, 140.0, 120.0);

        collector.push_visual_clip(
            GpuClipNode::from_aabb(parent_clip.to_min_max_array()),
            parent_clip,
        );
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key,
            panel_rect,
            SlideEdge::FromTop,
            2048,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(2048, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        collector.pop_clip();
        let _ = rt.tick(0.20, policy);

        collector.primitives.clear();
        rt.begin_frame();
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        let expected = intersect_rect(
            shadow_safe_clip_rect(panel_rect, SlideEdge::FromTop),
            parent_clip,
        )
        .expect("must intersect");
        assert_eq!(rt.last_replayed_clip(key), Some(Some(expected)));

        let disjoint_key = 0x6002;
        let far_parent = Rect::new(900.0, 900.0, 50.0, 50.0);
        collector.push_visual_clip(
            GpuClipNode::from_aabb(far_parent.to_min_max_array()),
            far_parent,
        );
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            disjoint_key,
            panel_rect,
            SlideEdge::FromTop,
            2048,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(2048, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        collector.pop_clip();
        let _ = rt.tick(0.20, policy);

        collector.primitives.clear();
        rt.begin_frame();
        let replayed_disjoint =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed_disjoint, 0);
        assert!(collector.primitives.is_empty());
    }

    #[test]
    fn orthogonal_movement_and_surface_fade_categories_and_suppression() {
        let panel_rect = Rect::new(80.0, 120.0, 200.0, 160.0);

        let fade_only = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut rt = OverlayMotionRuntime::new();
        rt.begin_frame();
        let s = rt
            .sample_or_start(0x7001, panel_rect, SlideEdge::FromTop, fade_only)
            .expect("SurfaceFade alone must keep animation active");
        assert_eq!(s.offset, Vec2::ZERO);
        assert_eq!(s.clip_rect, None);
        assert_eq!(s.opacity, 0.0);
        rt.end_frame();

        let move_only = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut rt2 = OverlayMotionRuntime::new();
        rt2.begin_frame();
        let s2 = rt2
            .sample_or_start(0x7002, panel_rect, SlideEdge::FromTop, move_only)
            .expect("Movement alone must keep animation active");
        assert_eq!(s2.opacity, 1.0);
        assert!(s2.offset.y < 0.0);
        assert!(s2.clip_rect.is_some());
        rt2.end_frame();

        let both_off = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(false, 1.0),
            );
        let mut rt3 = OverlayMotionRuntime::new();
        let mut collector = SceneCollector::new(1);
        rt3.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt3,
            &mut collector,
            both_off,
            0x7003,
            panel_rect,
            SlideEdge::FromTop,
            1024,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(1024, 1.0)),
        );
        rt3.end_frame_and_replay(&mut collector, both_off, PresenceSuppressionReason::NONE);
        assert!(!rt3.has_active_animations());
        assert_eq!(rt3.ghost_z_base(0x7003), None);

        let normal = MotionPolicy::normal();
        let mut rt4 = OverlayMotionRuntime::new();
        rt4.begin_frame_with_context(
            Some(Vec2::new(1000.0, 700.0)),
            PresenceSuppressionReason::NONE,
        );
        with_popup_slide_scope_with_z(
            &mut rt4,
            &mut collector,
            normal,
            0x7004,
            panel_rect,
            SlideEdge::FromTop,
            1024,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(1024, 1.0)),
        );
        rt4.end_frame_and_replay(&mut collector, normal, PresenceSuppressionReason::NONE);
        let _ = rt4.tick(0.20, normal);

        rt4.begin_frame_with_context(
            Some(Vec2::new(1000.0, 700.0)),
            PresenceSuppressionReason::NONE,
        );
        assert_eq!(
            rt4.end_frame_and_replay(&mut collector, normal, PresenceSuppressionReason::NONE),
            1
        );
        assert!(rt4.is_ghost_active(0x7004));

        rt4.begin_frame_with_context(
            Some(Vec2::new(1280.0, 720.0)),
            PresenceSuppressionReason::NONE,
        );
        assert_eq!(rt4.active_ghost_count(), 0);
        assert!(!rt4.has_active_animations());
    }

    #[test]
    fn placement_mapping_mirrors_top_variants_to_from_bottom() {
        assert_eq!(
            slide_edge_from_placement(Some(Placement::Top)),
            SlideEdge::FromBottom
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::TopStart)),
            SlideEdge::FromBottom
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::TopEnd)),
            SlideEdge::FromBottom
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::Bottom)),
            SlideEdge::FromTop
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::BottomStart)),
            SlideEdge::FromTop
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::BottomEnd)),
            SlideEdge::FromTop
        );
        assert_eq!(
            slide_edge_from_placement(Some(Placement::RightStart)),
            SlideEdge::FromTop
        );
        assert_eq!(slide_edge_from_placement(None), SlideEdge::FromTop);
    }

    #[test]
    fn motion_policy_snap_and_scope_preserves_settled_hit_region() {
        let mut rt = OverlayMotionRuntime::new();
        let mut collector = SceneCollector::new(1);
        let panel_rect = Rect::new(80.0, 120.0, 200.0, 160.0);

        let reduced = MotionPolicy::reduced();
        rt.begin_frame();
        with_popup_slide_scope(
            &mut rt,
            &mut collector,
            reduced,
            0x3001,
            panel_rect,
            SlideEdge::FromTop,
            |c| {
                assert!(c.transforms.is_empty());
                assert!(c.clips.is_empty());
                assert_eq!(c.active_opacity(), 1.0);
            },
        );
        rt.end_frame();
        assert!(!rt.has_active_animations());

        let policy = MotionPolicy::normal();
        rt.begin_frame();
        let _ = rt.sample_or_start(0x3002, panel_rect, SlideEdge::FromTop, policy);
        rt.end_frame();
        let _ = rt.tick(0.05, policy);

        rt.begin_frame();
        with_popup_slide_scope(
            &mut rt,
            &mut collector,
            policy,
            0x3002,
            panel_rect,
            SlideEdge::FromTop,
            |c| {
                let out = WidgetOutput {
                    hit: Some(unbound_input::HitRegion::new(
                        0x3002,
                        unbound_input::HitLayer::Flow,
                        100,
                        panel_rect,
                    )),
                    ..Default::default()
                };
                c.push(0x3002, out);
                let req = unbound_widgets::SurfaceChrome::overlay(panel_rect, 0)
                    .with_node(0x3002)
                    .resolve(
                        unbound_widgets::SurfaceContext::default().with_supports_backdrop(true),
                    )
                    .backdrop
                    .expect("valid");
                c.push_backdrop(req);
            },
        );
        rt.end_frame();

        assert_eq!(collector.regions.len(), 1);
        assert_eq!(collector.regions[0].bounds, panel_rect);
        assert_eq!(collector.backdrops.len(), 1);
        assert_eq!(collector.backdrops[0].rect.origin.y, panel_rect.origin.y);
        assert!(collector.backdrops[0].rect.height() < panel_rect.height());
        assert!(collector.backdrops[0].opacity > 0.0 && collector.backdrops[0].opacity < 1.0);
    }

    #[test]
    fn shell_placeholder_ghost_fades_out_without_capturing_raw_primitives() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);
        let key = 0x7001;
        let rect = Rect::new(40.0, 60.0, 180.0, 120.0);

        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            3072,
            GhostPolicy::ShellPlaceholder,
            |c| c.primitives.push(make_test_prim(3075, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        collector.primitives.clear();
        rt.begin_frame();
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert!(rt.is_ghost_active(key));
        assert_eq!(collector.primitives.len(), 1);
        assert_eq!(
            collector.primitives[0].local_pos,
            [rect.origin.x, rect.origin.y]
        );
        assert_eq!(collector.primitives[0].size, [rect.size.x, rect.size.y]);
        assert_eq!(collector.primitives[0].depth_u16(), 3072);

        let _ = rt.tick(0.25, policy);
        assert!(!rt.has_active_animations());
        assert_eq!(rt.active_ghost_count(), 0);
    }

    #[test]
    fn exit_ghost_preserves_and_relocates_glyph_payloads_across_frames() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let key = 0x9001;
        let rect = Rect::new(100.0, 120.0, 200.0, 140.0);

        rt.begin_frame();
        let mut col1 = SceneCollector::new(0);
        for i in 0..10u32 {
            col1.payloads.push(GpuPayload {
                p0: [i as f32, i as f32],
                p1: [i as f32 + 0.5, i as f32 + 0.5],
                ..Default::default()
            });
        }
        let expected_uv_a = GpuPayload {
            p0: [0.125, 0.25],
            p1: [0.1875, 0.3125],
            ..Default::default()
        };
        let expected_uv_b = GpuPayload {
            p0: [0.5, 0.625],
            p1: [0.5625, 0.6875],
            ..Default::default()
        };
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col1,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            400,
            GhostPolicy::Snapshot,
            |c| {
                let idx_a = c.payloads.len() as u32;
                c.payloads.push(expected_uv_a);
                let mut g_a = make_test_prim(405, 1.0);
                g_a.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::Glyph as u8);
                g_a.extra_payload_idx = idx_a;
                c.primitives.push(g_a);

                let idx_b = c.payloads.len() as u32;
                c.payloads.push(expected_uv_b);
                let mut g_b = make_test_prim(406, 1.0);
                g_b.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g_b.extra_payload_idx = idx_b;
                c.primitives.push(g_b);
            },
        );
        rt.end_frame_and_replay(&mut col1, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        rt.begin_frame();
        let mut col2 = SceneCollector::new(0);
        col2.payloads.push(GpuPayload {
            p0: [99.0, 99.0],
            p1: [100.0, 100.0],
            ..Default::default()
        });
        col2.payloads.push(GpuPayload {
            p0: [88.0, 88.0],
            p1: [89.0, 89.0],
            ..Default::default()
        });
        let replayed = rt.end_frame_and_replay(&mut col2, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert_eq!(col2.primitives.len(), 2);
        let got_a = col2.payloads[col2.primitives[0].extra_payload_idx as usize];
        let got_b = col2.payloads[col2.primitives[1].extra_payload_idx as usize];
        assert_eq!((got_a.p0, got_a.p1), (expected_uv_a.p0, expected_uv_a.p1));
        assert_eq!((got_b.p0, got_b.p1), (expected_uv_b.p0, expected_uv_b.p1));

        let _ = rt.tick(0.03, policy);
        rt.begin_frame();
        let mut col3 = SceneCollector::new(0);
        let replayed3 = rt.end_frame_and_replay(&mut col3, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed3, 1);
        assert_eq!(col3.primitives.len(), 2);
        let got_a3 = col3.payloads[col3.primitives[0].extra_payload_idx as usize];
        let got_b3 = col3.payloads[col3.primitives[1].extra_payload_idx as usize];
        assert_eq!((got_a3.p0, got_a3.p1), (expected_uv_a.p0, expected_uv_a.p1));
        assert_eq!((got_b3.p0, got_b3.p1), (expected_uv_b.p0, expected_uv_b.p1));
    }

    #[test]
    fn same_tree_sibling_and_deeper_branch_cancel_ghost_while_preserving_root() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);

        let root_key = 0xA000;
        let sub_a1 = 0xA001;
        let sub_a2 = 0xA002;
        let sub_b1 = 0xA003;

        let root_rect = Rect::new(40.0, 40.0, 180.0, 200.0);
        let sub_a1_rect = Rect::new(220.0, 40.0, 160.0, 120.0);
        let sub_a2_rect = Rect::new(380.0, 40.0, 160.0, 100.0);
        let sub_b1_rect = Rect::new(220.0, 300.0, 160.0, 120.0);

        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_a1,
            sub_a1_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_a2,
            sub_a2_rect,
            SlideEdge::FromTop,
            4224,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 2 }),
            |c| c.primitives.push(make_test_prim(4224, 1.0)),
        );
        assert_eq!(
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            0
        );
        let _ = rt.tick(0.20, policy);
        assert!(!rt.has_active_animations());

        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_b1,
            sub_b1_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 0, "sibling switch must cancel old branch ghosts");
        assert!(!rt.is_ghost_active(sub_a1));
        assert!(!rt.is_ghost_active(sub_a2));
        assert!(rt.is_live_mounted(root_key));
        assert!(rt.is_live_mounted(sub_b1));
        assert_eq!(rt.active_ghost_count(), 0);
        assert_eq!(rt.tracked_panel_count(), 2);

        let _ = rt.tick(0.20, policy);
        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        let replayed_plain_close =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(
            replayed_plain_close, 1,
            "plain submenu close without sibling must keep 120ms exit ghost"
        );
        assert!(rt.is_ghost_active(sub_b1));

        let _ = rt.tick(0.05, policy);
        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            root_key,
            root_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_group(
            &mut rt,
            &mut collector,
            policy,
            sub_a1,
            sub_a1_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        let replayed_cross_frame =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed_cross_frame, 0);
        assert!(!rt.is_ghost_active(sub_b1));
        assert_eq!(rt.active_ghost_count(), 0);
    }

    #[test]
    fn cross_group_aabb_collision_cancels_ghost_without_killing_same_tree_ancestor() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let mut collector = SceneCollector::new(1);

        let key_left = 0xB001;
        let key_far = 0xB002;
        let key_overlap = 0xB003;

        let rect_left = Rect::new(100.0, 100.0, 160.0, 120.0);
        let rect_far = Rect::new(600.0, 100.0, 160.0, 120.0);
        let rect_overlap = Rect::new(180.0, 140.0, 160.0, 120.0);

        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key_left,
            rect_left,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key_far,
            rect_far,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);

        collector.primitives.clear();
        rt.begin_frame();
        assert_eq!(
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            2
        );
        assert_eq!(rt.active_ghost_count(), 2);

        let _ = rt.tick(0.04, policy);
        collector.primitives.clear();
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut collector,
            policy,
            key_overlap,
            rect_overlap,
            SlideEdge::FromTop,
            4224,
            GhostPolicy::Snapshot,
            |c| c.primitives.push(make_test_prim(4224, 1.0)),
        );
        let replayed =
            rt.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        assert_eq!(replayed, 1);
        assert!(!rt.is_ghost_active(key_left));
        assert!(rt.is_ghost_active(key_far));

        let root_key = 0xC000;
        let child_key = 0xC001;
        let overlap_rect = Rect::new(100.0, 100.0, 200.0, 200.0);
        let mut rt2 = OverlayMotionRuntime::new();
        collector.primitives.clear();
        rt2.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt2,
            &mut collector,
            policy,
            root_key,
            overlap_rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 0 }),
            |c| c.primitives.push(make_test_prim(4096, 1.0)),
        );
        rt2.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE);
        let _ = rt2.tick(0.20, policy);

        collector.primitives.clear();
        rt2.begin_frame();
        assert_eq!(
            rt2.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            1
        );
        let _ = rt2.tick(0.03, policy);
        collector.primitives.clear();
        rt2.begin_frame();
        with_popup_slide_scope_with_group(
            &mut rt2,
            &mut collector,
            policy,
            child_key,
            overlap_rect,
            SlideEdge::FromTop,
            4160,
            GhostPolicy::Snapshot,
            Some(OverlayMotionGroup { root_key, depth: 1 }),
            |c| c.primitives.push(make_test_prim(4160, 1.0)),
        );
        assert_eq!(
            rt2.end_frame_and_replay(&mut collector, policy, PresenceSuppressionReason::NONE),
            1
        );
        assert!(rt2.is_ghost_active(root_key));
    }

    #[test]
    fn capture_ghost_snapshot_skips_unchanged_steady_frames_and_rebuilds_on_payload_change() {
        let mut rt = OverlayMotionRuntime::new();
        let policy = MotionPolicy::normal();
        let key = 0xD001;
        let rect = Rect::new(40.0, 40.0, 180.0, 120.0);
        let payload_v1 = GpuPayload {
            p0: [0.1, 0.2],
            p1: [0.3, 0.4],
            ..Default::default()
        };
        let payload_v2 = GpuPayload {
            p0: [0.5, 0.6],
            p1: [0.7, 0.8],
            ..Default::default()
        };

        let mut col1 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col1,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                c.payloads.push(GpuPayload::default());
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v1);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col1, policy, PresenceSuppressionReason::NONE);
        let _ = rt.tick(0.20, policy);
        let builds_after_enter = rt.ghost_snapshot_rebuilds();

        let mut col2 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col2,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                c.payloads.push(GpuPayload::default());
                c.payloads.push(GpuPayload::default());
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v1);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col2, policy, PresenceSuppressionReason::NONE);
        let builds_steady = rt.ghost_snapshot_rebuilds();
        assert!(builds_steady >= builds_after_enter);

        let mut col3 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col3,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                for _ in 0..5 {
                    c.payloads.push(GpuPayload::default());
                }
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v1);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col3, policy, PresenceSuppressionReason::NONE);
        assert_eq!(
            rt.ghost_snapshot_rebuilds(),
            builds_steady,
            "unchanged steady frame must skip snapshot remapping and cloning"
        );

        let mut col4 = SceneCollector::new(0);
        rt.begin_frame();
        with_popup_slide_scope_with_z(
            &mut rt,
            &mut col4,
            policy,
            key,
            rect,
            SlideEdge::FromTop,
            4096,
            GhostPolicy::Snapshot,
            |c| {
                let idx = c.payloads.len() as u32;
                c.payloads.push(payload_v2);
                let mut g = make_test_prim(4096, 1.0);
                g.prim_type_and_flags = u32::from(unbound_gpu::data::PrimType::GlyphColor as u8);
                g.extra_payload_idx = idx;
                c.primitives.push(g);
            },
        );
        rt.end_frame_and_replay(&mut col4, policy, PresenceSuppressionReason::NONE);
        assert_eq!(
            rt.ghost_snapshot_rebuilds(),
            builds_steady + 1,
            "payload value change must trigger exact snapshot rebuild"
        );

        let mut col5 = SceneCollector::new(0);
        rt.begin_frame();
        assert_eq!(
            rt.end_frame_and_replay(&mut col5, policy, PresenceSuppressionReason::NONE),
            1
        );
        let got = col5.payloads[col5.primitives[0].extra_payload_idx as usize];
        assert_eq!((got.p0, got.p1), (payload_v2.p0, payload_v2.p1));
    }

    #[test]
    fn reduced_motion_and_rapid_keyboard_switching_leave_zero_residual_ghosts() {
        let mut rt = OverlayMotionRuntime::new();
        let reduced = MotionPolicy::reduced();
        let mut collector = SceneCollector::new(1);
        let root_key = 0xE000;

        for idx in 1..=5u64 {
            collector.primitives.clear();
            rt.begin_frame();
            with_popup_slide_scope_with_group(
                &mut rt,
                &mut collector,
                reduced,
                root_key + idx,
                Rect::new(200.0, 40.0 + idx as f32 * 24.0, 160.0, 100.0),
                SlideEdge::FromTop,
                4160,
                GhostPolicy::Snapshot,
                Some(OverlayMotionGroup { root_key, depth: 1 }),
                |c| c.primitives.push(make_test_prim(4160, 1.0)),
            );
            let replayed =
                rt.end_frame_and_replay(&mut collector, reduced, PresenceSuppressionReason::NONE);
            assert_eq!(replayed, 0);
            assert_eq!(rt.active_ghost_count(), 0);
            assert!(!rt.has_active_animations());
        }
    }
}
