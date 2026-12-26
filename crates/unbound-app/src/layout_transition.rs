use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_anim::{
    LayoutItemSnapshot, LayoutItemTransform, LayoutTransitionAxis, LayoutTransitionKind,
    LayoutTransitionOptions, LayoutTransitionState, LayoutTransitionStepResult, MotionPolicy,
    PopupSlideSample,
};
use unbound_gpu::CLIP_NONE;
use unbound_gpu::GpuTransform;
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_widgets::layout_transition::{
    LayoutTransitionSuppressionGate, ReorderSuppressionSignal, SuppressionEvalInput,
    WidgetLayoutTransitionSnapshot,
};
use unbound_widgets::{SceneCollector, WidgetOutput};

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ListLayout {
    Vertical { gap: f32 },
    Horizontal { gap: f32 },
    Flow { row_gap: f32, column_gap: f32 },
}

impl Default for ListLayout {
    fn default() -> Self {
        Self::Vertical { gap: 0.0 }
    }
}

impl ListLayout {
    #[must_use]
    pub const fn vertical(gap: f32) -> Self {
        Self::Vertical { gap }
    }

    #[must_use]
    pub const fn horizontal(gap: f32) -> Self {
        Self::Horizontal { gap }
    }

    #[must_use]
    pub const fn flow(gap: f32) -> Self {
        Self::Flow {
            row_gap: gap,
            column_gap: gap,
        }
    }

    #[must_use]
    pub const fn flow_xy(row_gap: f32, column_gap: f32) -> Self {
        Self::Flow {
            row_gap,
            column_gap,
        }
    }

    #[must_use]
    pub fn apply_to_desc(self, mut desc: RawNodeDesc) -> RawNodeDesc {
        match self {
            Self::Vertical { gap } => {
                desc = desc.column().gap(gap);
            }
            Self::Horizontal { gap } => {
                desc = desc.row().gap(gap);
            }
            Self::Flow {
                row_gap,
                column_gap,
            } => {
                desc = desc.row().flags(NodeFlags::WRAP);
                desc.gap_row = row_gap;
                desc.gap_column = column_gap;
            }
        }
        desc
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListConfig {
    pub layout: ListLayout,
    pub container_desc: Option<RawNodeDesc>,
    pub item_desc: Option<RawNodeDesc>,
}

impl ListConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn vertical(gap: f32) -> Self {
        Self {
            layout: ListLayout::vertical(gap),
            container_desc: None,
            item_desc: None,
        }
    }

    #[must_use]
    pub fn horizontal(gap: f32) -> Self {
        Self {
            layout: ListLayout::horizontal(gap),
            container_desc: None,
            item_desc: None,
        }
    }

    #[must_use]
    pub fn flow(gap: f32) -> Self {
        Self {
            layout: ListLayout::flow(gap),
            container_desc: None,
            item_desc: None,
        }
    }

    #[must_use]
    pub fn flow_xy(row_gap: f32, column_gap: f32) -> Self {
        Self {
            layout: ListLayout::flow_xy(row_gap, column_gap),
            container_desc: None,
            item_desc: None,
        }
    }

    #[must_use]
    pub fn with_container_desc(mut self, desc: RawNodeDesc) -> Self {
        self.container_desc = Some(desc);
        self
    }

    #[must_use]
    pub fn with_item_desc(mut self, desc: RawNodeDesc) -> Self {
        self.item_desc = Some(desc);
        self
    }

    #[must_use]
    pub(crate) fn resolve_container_desc(&self) -> RawNodeDesc {
        if let Some(desc) = self.container_desc {
            return self.layout.apply_to_desc(desc);
        }
        let mut base = match self.layout {
            ListLayout::Vertical { .. } | ListLayout::Flow { .. } => {
                RawNodeDesc::container().width(Dim::percent(100.0))
            }
            ListLayout::Horizontal { .. } => RawNodeDesc::container(),
        };
        base.flex_shrink = 0.0;
        self.layout.apply_to_desc(base)
    }

    #[must_use]
    pub(crate) fn resolve_item_desc(&self) -> RawNodeDesc {
        if let Some(desc) = self.item_desc {
            return desc;
        }
        let mut base = match self.layout {
            ListLayout::Vertical { .. } => {
                RawNodeDesc::container().column().width(Dim::percent(100.0))
            }
            ListLayout::Horizontal { .. } | ListLayout::Flow { .. } => RawNodeDesc::container(),
        };
        base.flex_shrink = 0.0;
        base
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutTransitionConfig {
    pub dataset_epoch: u64,
    pub suppressed: bool,
    pub options: LayoutTransitionOptions,
    pub viewport_local_rect: Option<Rect>,
    pub scroll_offset_override: Option<Vec2>,
}

impl Default for LayoutTransitionConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutTransitionConfig {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            dataset_epoch: 0,
            suppressed: false,
            options: LayoutTransitionOptions {
                axis: LayoutTransitionAxis::Vertical,
                max_animated_items: unbound_anim::MAX_ANIMATED_ITEMS,
                stagger_step_secs: 0.0,
                max_stagger_secs: 0.0,
                offscreen_slide_dp: unbound_anim::OFFSCREEN_SLIDE_DISTANCE_DP,
                enable_enter: true,
                enable_exit: true,
                enable_size_interpolation: false,
            },
            viewport_local_rect: None,
            scroll_offset_override: None,
        }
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

    #[must_use]
    pub const fn with_parent_transition_active(mut self, active: bool) -> Self {
        if active {
            self.suppressed = true;
        }
        self
    }

    #[must_use]
    pub const fn with_axis(mut self, axis: LayoutTransitionAxis) -> Self {
        self.options.axis = axis;
        self
    }

    #[must_use]
    pub const fn with_max_animated_items(mut self, max_animated_items: usize) -> Self {
        self.options.max_animated_items = max_animated_items;
        self
    }

    #[must_use]
    pub const fn with_stagger(mut self, step_secs: f32, max_secs: f32) -> Self {
        self.options.stagger_step_secs = step_secs;
        self.options.max_stagger_secs = max_secs;
        self
    }

    #[must_use]
    pub const fn with_enter_exit(mut self, enable_enter: bool, enable_exit: bool) -> Self {
        self.options.enable_enter = enable_enter;
        self.options.enable_exit = enable_exit;
        self
    }

    #[must_use]
    pub const fn with_size_interpolation(mut self, enabled: bool) -> Self {
        self.options.enable_size_interpolation = enabled;
        self
    }

    #[must_use]
    pub const fn with_offscreen_slide_dp(mut self, dp: f32) -> Self {
        self.options.offscreen_slide_dp = dp;
        self
    }

    #[must_use]
    pub const fn with_viewport_local_rect(mut self, rect: Rect) -> Self {
        self.viewport_local_rect = Some(rect);
        self
    }

    #[must_use]
    pub const fn with_scroll_offset(mut self, offset: Vec2) -> Self {
        self.scroll_offset_override = Some(offset);
        self
    }
}

#[derive(Copy, Clone, Debug)]
pub struct OverlayFlipWave {
    pub overlay_key: u64,
    pub prims_start: usize,
    pub prims_end: usize,
    pub overlay_bounds: Rect,
    pub slide_sample: Option<PopupSlideSample>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct OverlayFlipOptions {
    pub dataset_epoch: u64,
    pub suppressed: bool,
    pub clip_rect: Option<Rect>,
}

impl OverlayFlipOptions {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            dataset_epoch: 0,
            suppressed: false,
            clip_rect: None,
        }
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

    #[must_use]
    pub const fn with_clip_rect(mut self, clip_rect: Rect) -> Self {
        self.clip_rect = Some(clip_rect);
        self
    }
}

#[derive(Clone, Debug, Default)]
struct GhostPrimitiveSnapshot {
    primitives: Vec<GpuPrimitiveInstance>,
    canvas_primitives: Vec<GpuPrimitiveInstance>,
    captured_scope_origin: Vec2,
    captured_world_rect: Rect,
}

#[derive(Clone, Debug, Default)]
struct ScopeRuntimeState {
    state: LayoutTransitionState,
    gate: LayoutTransitionSuppressionGate,
    capture_ghosts_this_frame: bool,
    ghosts: FxHashMap<u64, GhostPrimitiveSnapshot>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LayoutTransitionRuntime {
    scopes: FxHashMap<u64, ScopeRuntimeState>,
    seen_scopes_scratch: FxHashSet<u64>,
    widget_capture_scratch: Vec<GpuPrimitiveInstance>,
    overlay_waves: FxHashMap<u64, Vec<OverlayFlipWave>>,
}

fn alloc_screen_space_transform(transforms: &mut Vec<GpuTransform>, affine: Affine2) -> u32 {
    if transforms.is_empty() {
        transforms.push(GpuTransform::IDENTITY);
    }
    let idx = u32::try_from(transforms.len()).unwrap_or(unbound_gpu::data::TRANSFORM_INDEX_MASK);
    transforms.push(GpuTransform::from_affine(affine));
    idx
}

fn compute_overlay_ancestor_delta(collector: &SceneCollector, overlay_bounds: Rect) -> Vec2 {
    if collector.active_transform_index() != 0 {
        let affine = collector.active_transform();
        let origin_box = Rect::new(overlay_bounds.origin.x, overlay_bounds.origin.y, 0.0, 0.0);
        let projected = affine.transform_rect_bounds(&origin_box).origin;
        Vec2::new(
            projected.x - overlay_bounds.origin.x,
            projected.y - overlay_bounds.origin.y,
        )
    } else {
        Vec2::ZERO
    }
}

fn prim_in_rect(p: &GpuPrimitiveInstance, r: Rect) -> bool {
    let cx = (p.chunk_id[0] as f32) * 4096.0 + p.local_pos[0] + p.size[0] * 0.5;
    let cy = (p.chunk_id[1] as f32) * 4096.0 + p.local_pos[1] + p.size[1] * 0.5;
    cx >= r.origin.x - 0.5
        && cx <= r.max().x + 0.5
        && cy >= r.origin.y - 0.5
        && cy <= r.max().y + 0.5
}

impl LayoutTransitionRuntime {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub(crate) fn has_active_animations(&self) -> bool {
        self.scopes.values().any(|s| s.state.is_animating())
    }

    #[must_use]
    pub(crate) fn active_item_count(&self, scope_key: u64) -> usize {
        self.scopes
            .get(&scope_key)
            .map_or(0, |s| s.state.active_item_count())
    }

    #[must_use]
    pub(crate) fn active_ghost_count(&self, scope_key: u64) -> usize {
        self.scopes
            .get(&scope_key)
            .map_or(0, |s| s.state.exiting_item_count())
    }

    #[must_use]
    pub(crate) fn should_capture_ghosts(&self, scope_key: u64) -> bool {
        self.scopes
            .get(&scope_key)
            .is_some_and(|s| s.capture_ghosts_this_frame)
    }

    #[must_use]
    pub(crate) fn item_transform(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<LayoutItemTransform> {
        self.scopes
            .get(&scope_key)
            .and_then(|s| s.state.item_transform(item_key))
    }

    #[must_use]
    pub(crate) fn item_transition_kind(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<LayoutTransitionKind> {
        self.scopes
            .get(&scope_key)
            .and_then(|s| s.state.item_transition_kind(item_key))
    }

    pub(crate) fn clear_scope(&mut self, scope_key: u64) {
        self.scopes.remove(&scope_key);
        self.seen_scopes_scratch.remove(&scope_key);
    }

    pub(crate) fn step(
        &mut self,
        dt_secs: f32,
        policy: MotionPolicy,
    ) -> LayoutTransitionStepResult {
        let mut any_active = false;
        let mut any_converged = false;
        let mut any_changed = false;

        for scope in self.scopes.values_mut() {
            let exiting_before = scope.state.exiting_item_count();
            let res = scope.state.step(dt_secs, policy);
            any_active |= res.active;
            any_converged |= res.converged_this_frame;
            any_changed |= res.any_changed;
            if exiting_before > 0 && scope.state.exiting_item_count() < exiting_before {
                scope.ghosts.retain(|&k, _| {
                    scope.state.contains_baseline_key(k) || scope.state.is_exiting_key(k)
                });
            }
        }

        LayoutTransitionStepResult {
            active: any_active,
            converged_this_frame: !any_active && any_converged,
            any_changed,
        }
    }

    pub(crate) fn begin_reconcile_frame(&mut self) {
        self.seen_scopes_scratch.clear();
        self.overlay_waves.clear();
    }

    #[must_use]
    pub(crate) fn inspect_widget_overlay(
        output: &WidgetOutput,
        overlay_key: u64,
    ) -> Option<(Rect, Option<PopupSlideSample>)> {
        if overlay_key == 0 {
            return None;
        }
        output
            .overlays
            .iter()
            .find(|ov| ov.key == overlay_key)
            .map(|ov| (ov.bounds, ov.slide_sample))
    }

    pub(crate) fn record_overlay_wave(&mut self, wave: OverlayFlipWave) {
        if wave.overlay_key == 0 || wave.prims_start >= wave.prims_end {
            return;
        }
        self.overlay_waves
            .entry(wave.overlay_key)
            .or_default()
            .push(wave);
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn reconcile_scope(
        &mut self,
        scope_key: u64,
        config: LayoutTransitionConfig,
        scope_world_rect: Rect,
        window_viewport_size: Vec2,
        outer_viewport_size: Option<Vec2>,
        main_axis_auto: bool,
        scroll_offset: Vec2,
        scroll_ratio: Option<f64>,
        suppression: ReorderSuppressionSignal,
        items: &[LayoutItemSnapshot],
        policy: MotionPolicy,
    ) {
        self.seen_scopes_scratch.insert(scope_key);
        let scope = self.scopes.entry(scope_key).or_default();

        let decision = scope.gate.evaluate(SuppressionEvalInput {
            axis: config.options.axis,
            dataset_epoch: config.dataset_epoch,
            explicit_suppressed: config.suppressed,
            reorder: suppression,
            window_viewport_size: Some(window_viewport_size),
            outer_viewport_size,
            scope_size: scope_world_rect.size,
            main_axis_auto,
            scroll_offset,
            scroll_ratio,
            policy,
        });

        scope.capture_ghosts_this_frame = config.options.enable_exit
            && !decision.policy_disabled
            && !decision.suppressed_non_mount;

        if decision.should_snap {
            scope.state.snap_baseline(items);
            if !config.options.enable_exit || decision.policy_disabled {
                scope.ghosts.clear();
            } else {
                let live_keys: FxHashSet<u64> = items.iter().map(|i| i.key).collect();
                scope.ghosts.retain(|k, _| live_keys.contains(k));
            }
        } else {
            scope.state.reconcile(items, config.options, policy);
            if !config.options.enable_exit {
                scope.ghosts.clear();
            } else {
                let mut keep_keys: FxHashSet<u64> = items.iter().map(|i| i.key).collect();
                for exiting in scope.state.exiting_items() {
                    keep_keys.insert(exiting.key);
                }
                scope.ghosts.retain(|k, _| keep_keys.contains(k));
            }
        }
    }

    pub(crate) fn reconcile_widget_snapshot(
        &mut self,
        scope_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        window_viewport_size: Vec2,
        policy: MotionPolicy,
    ) {
        let config = LayoutTransitionConfig::new()
            .with_axis(snapshot.axis)
            .with_scroll_offset(snapshot.scroll_offset);
        self.reconcile_scope(
            scope_key,
            config,
            snapshot.viewport_rect,
            window_viewport_size,
            None,
            true,
            snapshot.scroll_offset,
            None,
            snapshot.suppression,
            &snapshot.items,
            policy,
        );
    }

    pub(crate) fn reconcile_overlay_widget_snapshot(
        &mut self,
        scope_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        options: OverlayFlipOptions,
        window_viewport_size: Vec2,
        policy: MotionPolicy,
    ) {
        let config = LayoutTransitionConfig::new()
            .with_axis(snapshot.axis)
            .with_dataset_epoch(options.dataset_epoch)
            .with_suppressed(options.suppressed)
            .with_scroll_offset(snapshot.scroll_offset);
        self.reconcile_scope(
            scope_key,
            config,
            snapshot.viewport_rect,
            window_viewport_size,
            None,
            true,
            snapshot.scroll_offset,
            None,
            snapshot.suppression,
            &snapshot.items,
            policy,
        );
    }

    pub(crate) fn end_reconcile_frame(&mut self) {
        let seen = &self.seen_scopes_scratch;
        self.scopes.retain(|k, _| seen.contains(k));
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn capture_item_snapshot(
        &mut self,
        scope_key: u64,
        item_key: u64,
        scope_origin: Vec2,
        item_world_rect: Rect,
        primitives: &[GpuPrimitiveInstance],
        canvas_primitives: &[GpuPrimitiveInstance],
        pushed_opacity: f32,
    ) {
        let Some(scope) = self.scopes.get_mut(&scope_key) else {
            return;
        };
        if !scope.capture_ghosts_this_frame {
            return;
        }
        let restore_opacity = pushed_opacity.is_finite()
            && pushed_opacity > 0.01
            && (pushed_opacity - 1.0).abs() > 1e-4;
        let normalize_into = |slice: &[GpuPrimitiveInstance],
                              out: &mut Vec<GpuPrimitiveInstance>| {
            out.clear();
            out.reserve(slice.len());
            for &raw in slice {
                let mut p = raw;
                p.transform_idx = 0;
                p.clip_idx = CLIP_NONE;
                if restore_opacity {
                    let base_op = (p.opacity() / pushed_opacity).clamp(0.0, 1.0);
                    p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), base_op);
                }
                out.push(p);
            }
        };

        let entry = scope.ghosts.entry(item_key).or_default();
        normalize_into(primitives, &mut entry.primitives);
        normalize_into(canvas_primitives, &mut entry.canvas_primitives);
        entry.captured_scope_origin = scope_origin;
        entry.captured_world_rect = item_world_rect;
    }

    pub(crate) fn apply_recorded_overlay_flip(
        &mut self,
        scope_key: u64,
        overlay_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        options: OverlayFlipOptions,
        collector: &mut SceneCollector,
    ) {
        let Some(waves) = self.overlay_waves.remove(&overlay_key) else {
            return;
        };
        self.apply_overlay_snapshot_transforms_and_ghosts(
            scope_key,
            overlay_key,
            snapshot,
            options,
            &waves,
            collector,
        );
    }

    pub(crate) fn apply_overlay_snapshot_transforms_and_ghosts(
        &mut self,
        scope_key: u64,
        overlay_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        options: OverlayFlipOptions,
        waves: &[OverlayFlipWave],
        collector: &mut SceneCollector,
    ) {
        if waves.is_empty() || overlay_key == 0 {
            return;
        }
        let capture_ghosts = self.should_capture_ghosts(scope_key);
        let has_active = self.active_item_count(scope_key) > 0;
        let has_ghosts = self.active_ghost_count(scope_key) > 0;
        if !capture_ghosts && !has_active && !has_ghosts {
            return;
        }
        let Some(overlay_z) = collector.allocated_overlay_z(overlay_key) else {
            return;
        };
        let z_band = unbound_abi::LayerTier::classify(overlay_z);
        let slice_max = overlay_z
            .saturating_add(z_band.stride().saturating_sub(1))
            .min(z_band.max());

        let scope_origin = snapshot.viewport_rect.origin - snapshot.scroll_offset;
        let item_base_rect = |local: Rect| {
            Rect::new(
                scope_origin.x + local.origin.x,
                scope_origin.y + local.origin.y,
                local.size.x,
                local.size.y,
            )
        };

        let active_opacity = collector.active_opacity();
        let primary_ancestor_delta =
            compute_overlay_ancestor_delta(collector, waves[0].overlay_bounds);
        let primary_slide_sample = waves.iter().find_map(|w| w.slide_sample);
        let primary_slide_offset = primary_slide_sample.map_or(Vec2::ZERO, |s| s.offset);
        let primary_visual_delta = primary_ancestor_delta + primary_slide_offset;
        let primary_visual_opacity = primary_slide_sample.map_or(active_opacity, |s| {
            (active_opacity * s.opacity).clamp(0.0, 1.0)
        });

        let base_clip_rect = options.clip_rect.unwrap_or(snapshot.viewport_rect);
        let moving_clip_rect = base_clip_rect.translate(primary_visual_delta);
        let effective_clip_rect = match primary_slide_sample.and_then(|s| s.clip_rect) {
            Some(slide_clip) => {
                moving_clip_rect.intersect(&slide_clip.translate(primary_ancestor_delta))
            }
            None => moving_clip_rect,
        };
        let overlay_clip_idx = (!effective_clip_rect.is_empty()).then(|| {
            let idx = u32::try_from(collector.clips.len()).unwrap_or(CLIP_NONE - 1);
            collector.clips.push(GpuClipNode::from_aabb(
                effective_clip_rect.to_min_max_array(),
            ));
            idx
        });

        if capture_ghosts {
            for item in &snapshot.items {
                if !item.visible {
                    continue;
                }
                let base_r = item_base_rect(item.rect);
                if base_r.is_empty() {
                    continue;
                }
                self.widget_capture_scratch.clear();
                for wave in waves {
                    let w_start = wave.prims_start.min(collector.primitives.len());
                    let w_end = wave.prims_end.min(collector.primitives.len());
                    if w_start >= w_end {
                        continue;
                    }
                    let w_ancestor_delta =
                        compute_overlay_ancestor_delta(collector, wave.overlay_bounds);
                    let w_slide_offset = wave.slide_sample.map_or(Vec2::ZERO, |s| s.offset);
                    let w_visual_delta = w_ancestor_delta + w_slide_offset;
                    let w_visual_opacity = wave.slide_sample.map_or(active_opacity, |s| {
                        (active_opacity * s.opacity).clamp(0.0, 1.0)
                    });
                    let visual_r = base_r.translate(w_visual_delta);

                    for &raw in &collector.primitives[w_start..w_end] {
                        let z = raw.depth_u16();
                        if raw.transform_idx == 0
                            && z >= overlay_z
                            && z <= slice_max
                            && prim_in_rect(&raw, visual_r)
                        {
                            let mut p = raw;
                            p.local_pos[0] -= w_visual_delta.x;
                            p.local_pos[1] -= w_visual_delta.y;
                            p.transform_idx = 0;
                            p.clip_idx = CLIP_NONE;
                            if w_visual_opacity <= 0.01 {
                                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 1.0);
                            } else if (w_visual_opacity - 1.0).abs() > 1e-4 {
                                let base_op = (p.opacity() / w_visual_opacity).clamp(0.0, 1.0);
                                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, base_op);
                            }
                            self.widget_capture_scratch.push(p);
                        }
                    }
                }
                if !self.widget_capture_scratch.is_empty() {
                    let captured = core::mem::take(&mut self.widget_capture_scratch);
                    self.capture_item_snapshot(
                        scope_key,
                        item.key,
                        scope_origin,
                        base_r,
                        &captured,
                        &[],
                        1.0,
                    );
                    self.widget_capture_scratch = captured;
                }
            }
        }

        if has_active {
            for item in &snapshot.items {
                let Some(tr) = self.item_transform(scope_key, item.key) else {
                    continue;
                };
                if tr.is_identity() {
                    continue;
                }
                let base_r = item_base_rect(item.rect);
                if base_r.is_empty() {
                    continue;
                }
                let apply_opacity = (tr.opacity - 1.0).abs() > 1e-4;
                let mut shared_primary_tx_idx: Option<u32> = None;

                for wave in waves {
                    let w_start = wave.prims_start.min(collector.primitives.len());
                    let w_end = wave.prims_end.min(collector.primitives.len());
                    if w_start >= w_end {
                        continue;
                    }
                    let w_ancestor_delta =
                        compute_overlay_ancestor_delta(collector, wave.overlay_bounds);
                    let w_slide_offset = wave.slide_sample.map_or(Vec2::ZERO, |s| s.offset);
                    let w_visual_delta = w_ancestor_delta + w_slide_offset;
                    let visual_r = base_r.translate(w_visual_delta);

                    let mut wave_tx_idx: Option<u32> = None;
                    for p in &mut collector.primitives[w_start..w_end] {
                        let z = p.depth_u16();
                        if p.transform_idx == 0
                            && z >= overlay_z
                            && z <= slice_max
                            && prim_in_rect(p, visual_r)
                        {
                            if !tr.is_spatial_identity() {
                                let tx_idx = if let Some(idx) = wave_tx_idx {
                                    idx
                                } else if (w_visual_delta - primary_visual_delta).length_squared()
                                    <= 1e-6
                                {
                                    let idx = *shared_primary_tx_idx.get_or_insert_with(|| {
                                        let affine = tr.to_affine_around_rect(visual_r);
                                        alloc_screen_space_transform(
                                            &mut collector.transforms,
                                            affine,
                                        )
                                    });
                                    wave_tx_idx = Some(idx);
                                    idx
                                } else {
                                    let affine = tr.to_affine_around_rect(visual_r);
                                    let idx = alloc_screen_space_transform(
                                        &mut collector.transforms,
                                        affine,
                                    );
                                    wave_tx_idx = Some(idx);
                                    idx
                                };
                                p.transform_idx = tx_idx;
                            }
                            if p.clip_idx == CLIP_NONE {
                                if let Some(cidx) = overlay_clip_idx {
                                    p.clip_idx = cidx;
                                }
                            }
                            if apply_opacity {
                                let new_op = (p.opacity() * tr.opacity).clamp(0.0, 1.0);
                                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, new_op);
                            }
                        }
                    }
                }
            }
        }

        if has_ghosts {
            if let Some(ghost_clip_idx) = overlay_clip_idx {
                self.emit_overlay_exiting_ghosts(
                    scope_key,
                    scope_origin,
                    primary_visual_delta,
                    primary_visual_opacity,
                    ghost_clip_idx,
                    collector,
                );
            }
        }
    }

    fn emit_overlay_exiting_ghosts(
        &self,
        scope_key: u64,
        current_scope_origin: Vec2,
        visual_delta: Vec2,
        visual_opacity: f32,
        ghost_clip_idx: u32,
        collector: &mut SceneCollector,
    ) {
        let Some(scope) = self.scopes.get(&scope_key) else {
            return;
        };
        if scope.state.exiting_item_count() == 0 {
            return;
        }
        for exiting in scope.state.exiting_items() {
            let Some(ghost) = scope.ghosts.get(&exiting.key) else {
                continue;
            };
            if ghost.primitives.is_empty() {
                continue;
            }
            let delta_scope = current_scope_origin - ghost.captured_scope_origin;
            let local_affine = exiting
                .transform
                .to_affine_around_rect(ghost.captured_world_rect);
            let base_composed = if delta_scope.length_squared() > 1e-6 {
                Affine2::translation(delta_scope).then(&local_affine)
            } else {
                local_affine
            };
            let screen_affine = if visual_delta.length_squared() > 1e-6 {
                Affine2::translation(visual_delta).then(&base_composed)
            } else {
                base_composed
            };
            let ghost_tx_idx =
                alloc_screen_space_transform(&mut collector.transforms, screen_affine);
            let ghost_opacity = (exiting.transform.opacity * visual_opacity).clamp(0.0, 1.0);

            for &raw in &ghost.primitives {
                let mut p = raw;
                p.transform_idx = ghost_tx_idx;
                p.clip_idx = ghost_clip_idx;
                let op = (p.opacity() * ghost_opacity).clamp(0.0, 1.0);
                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), op);
                collector.primitives.push(p);
            }
        }
    }

    pub(crate) fn apply_widget_snapshot_transforms_and_ghosts(
        &mut self,
        scope_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        prims_start: usize,
        base_tx_idx: u32,
        collector: &mut SceneCollector,
    ) {
        let capture_ghosts = self.should_capture_ghosts(scope_key);
        let has_active = self.active_item_count(scope_key) > 0;
        let has_ghosts = self.active_ghost_count(scope_key) > 0;
        if !capture_ghosts && !has_active && !has_ghosts {
            return;
        }

        let scope_origin = snapshot.viewport_rect.origin - snapshot.scroll_offset;
        let item_screen_rect = |local: Rect| {
            Rect::new(
                scope_origin.x + local.origin.x,
                scope_origin.y + local.origin.y,
                local.size.x,
                local.size.y,
            )
        };

        if capture_ghosts && prims_start < collector.primitives.len() {
            for item in &snapshot.items {
                if !item.visible {
                    continue;
                }
                let screen_r = item_screen_rect(item.rect);
                if screen_r.is_empty() {
                    continue;
                }
                self.widget_capture_scratch.clear();
                for &p in &collector.primitives[prims_start..] {
                    if p.transform_idx == base_tx_idx && prim_in_rect(&p, screen_r) {
                        self.widget_capture_scratch.push(p);
                    }
                }
                if !self.widget_capture_scratch.is_empty() {
                    let captured = core::mem::take(&mut self.widget_capture_scratch);
                    self.capture_item_snapshot(
                        scope_key,
                        item.key,
                        scope_origin,
                        screen_r,
                        &captured,
                        &[],
                        1.0,
                    );
                    self.widget_capture_scratch = captured;
                }
            }
        }

        if has_active && prims_start < collector.primitives.len() {
            for item in &snapshot.items {
                let Some(tr) = self.item_transform(scope_key, item.key) else {
                    continue;
                };
                if tr.is_identity() {
                    continue;
                }
                let screen_r = item_screen_rect(item.rect);
                if screen_r.is_empty() {
                    continue;
                }
                let tx_idx = if !tr.is_spatial_identity() {
                    let affine = tr.to_affine_around_rect(screen_r);
                    let idx = collector.push_transform(GpuTransform::from_affine(affine));
                    collector.pop_transform();
                    Some(idx)
                } else {
                    None
                };
                let apply_opacity = (tr.opacity - 1.0).abs() > 1e-4;
                for p in &mut collector.primitives[prims_start..] {
                    if p.transform_idx == base_tx_idx && prim_in_rect(p, screen_r) {
                        if let Some(idx) = tx_idx {
                            p.transform_idx = idx;
                        }
                        if apply_opacity {
                            let new_op = (p.opacity() * tr.opacity).clamp(0.0, 1.0);
                            p.z_and_opacity =
                                GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), new_op);
                        }
                    }
                }
            }
        }

        if has_ghosts {
            self.emit_exiting_ghosts(scope_key, scope_origin, collector);
        }
    }

    pub(crate) fn emit_exiting_ghosts(
        &self,
        scope_key: u64,
        current_scope_origin: Vec2,
        collector: &mut SceneCollector,
    ) {
        let Some(scope) = self.scopes.get(&scope_key) else {
            return;
        };
        if scope.state.exiting_item_count() == 0 {
            return;
        }
        for exiting in scope.state.exiting_items() {
            let Some(ghost) = scope.ghosts.get(&exiting.key) else {
                continue;
            };
            if ghost.primitives.is_empty() && ghost.canvas_primitives.is_empty() {
                continue;
            }
            let delta_scope = current_scope_origin - ghost.captured_scope_origin;
            let local_affine = exiting
                .transform
                .to_affine_around_rect(ghost.captured_world_rect);
            let composed = if delta_scope.length_squared() > 1e-6 {
                Affine2::translation(delta_scope).then(&local_affine)
            } else {
                local_affine
            };
            collector.push_transform(GpuTransform::from_affine(composed));
            collector.push_opacity(exiting.transform.opacity);
            if !ghost.primitives.is_empty() {
                let out = WidgetOutput {
                    primitives: ghost.primitives.clone(),
                    ..Default::default()
                };
                collector.push(0, out);
            }
            if !ghost.canvas_primitives.is_empty() {
                let out = WidgetOutput {
                    primitives: ghost.canvas_primitives.clone(),
                    pass_layer: unbound_gpu::data::PassLayer::Canvas,
                    ..Default::default()
                };
                collector.push(0, out);
            }
            collector.pop_opacity();
            collector.pop_transform();
        }
    }
}
