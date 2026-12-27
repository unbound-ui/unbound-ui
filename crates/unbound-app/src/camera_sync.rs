use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use unbound_gpu::HdrChannelMode;
use unbound_math::{Rect, Vec2};
use unbound_widgets::canvas_scene::{
    AttributeScope, AttributeScopePolicy, CanvasSceneId, CanvasSceneSpec, PresentationState,
    SceneMirrorState, SceneViewportSpec,
};
use unbound_widgets::viewport_stage::{
    ViewportBackdropEffect, ViewportFilterMode, ViewportTilingMode,
};

use crate::canvas_camera::{
    apply_ortho_view_inverse, apply_ortho_view_matrix, normalize_angle_360,
};

pub const DEFAULT_MIN_SYNC_ZOOM: f32 = 0.05;
pub const DEFAULT_MAX_SYNC_ZOOM: f32 = 64.0;
pub const DEFAULT_PRIMARY_SYNC_GROUP: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CameraSyncMode {
    Synced,
    #[default]
    Independent,
    OverviewDetail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SyncScaleSpace {
    #[default]
    NormalizedFit,
    PhysicalOneToOne,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SyncFilterMask {
    pub pan: bool,
    pub zoom: bool,
    pub rotation: bool,
    pub mirror: bool,
    pub tiling: bool,
    pub channel_mode: bool,
    pub filter: bool,
    pub pixel_grid: bool,
    pub backdrop: bool,
}

impl Default for SyncFilterMask {
    fn default() -> Self {
        Self::default_mask()
    }
}

impl SyncFilterMask {
    #[must_use]
    pub const fn default_mask() -> Self {
        Self {
            pan: true,
            zoom: true,
            rotation: true,
            mirror: true,
            tiling: true,
            channel_mode: false,
            filter: false,
            pixel_grid: false,
            backdrop: false,
        }
    }

    pub fn restore_defaults(&mut self) {
        *self = Self::default_mask();
    }

    #[must_use]
    pub const fn is_default(&self) -> bool {
        self.pan
            && self.zoom
            && self.rotation
            && self.mirror
            && self.tiling
            && !self.channel_mode
            && !self.filter
            && !self.pixel_grid
            && !self.backdrop
    }

    #[must_use]
    pub const fn all() -> Self {
        Self {
            pan: true,
            zoom: true,
            rotation: true,
            mirror: true,
            tiling: true,
            channel_mode: true,
            filter: true,
            pixel_grid: true,
            backdrop: true,
        }
    }

    #[must_use]
    pub const fn none() -> Self {
        Self {
            pan: false,
            zoom: false,
            rotation: false,
            mirror: false,
            tiling: false,
            channel_mode: false,
            filter: false,
            pixel_grid: false,
            backdrop: false,
        }
    }

    #[must_use]
    pub const fn camera_only() -> Self {
        Self {
            pan: true,
            zoom: true,
            rotation: true,
            mirror: false,
            tiling: false,
            channel_mode: false,
            filter: false,
            pixel_grid: false,
            backdrop: false,
        }
    }

    #[must_use]
    pub const fn has_camera_sync(&self) -> bool {
        self.pan || self.zoom || self.rotation
    }

    #[must_use]
    pub const fn has_presentation_sync(&self) -> bool {
        self.rotation
            || self.mirror
            || self.tiling
            || self.channel_mode
            || self.filter
            || self.pixel_grid
            || self.backdrop
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct SyncGroupConfig {
    pub scale_space: SyncScaleSpace,
    pub filter_mask: SyncFilterMask,
}

impl SyncGroupConfig {
    #[must_use]
    pub const fn new(scale_space: SyncScaleSpace, filter_mask: SyncFilterMask) -> Self {
        Self {
            scale_space,
            filter_mask,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StageCameraInput {
    ZoomBy {
        factor: f32,
    },
    ZoomAt {
        factor: f32,
        anchor_offset: Vec2,
    },
    SetZoom {
        zoom: f32,
    },
    PanBy {
        delta: Vec2,
    },
    SetRotation {
        rotation_deg: f32,
    },
    RotateBy {
        delta_deg: f32,
    },
    DragOverviewRedBox {
        red_box_delta: Vec2,
        detail_scale_factor: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PresentationSyncChange {
    SetRotationDeg(f32),
    SetMirror(SceneMirrorState),
    ToggleMirrorX,
    ToggleMirrorY,
    SetTiling(ViewportTilingMode),
    SetChannelMode(HdrChannelMode),
    SetFilter(ViewportFilterMode),
    SetPixelGrid(bool),
    SetBackdrop {
        backdrop: ViewportBackdropEffect,
        alpha_checkerboard: Option<bool>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncBroadcastOutcome {
    pub touched_panes: Vec<u64>,
    pub touched_scenes: Vec<CanvasSceneId>,
}

impl SyncBroadcastOutcome {
    fn record_pane(&mut self, pane_id: u64) {
        if !self.touched_panes.contains(&pane_id) {
            self.touched_panes.push(pane_id);
        }
    }

    fn record_scene(&mut self, scene_id: CanvasSceneId) {
        if !self.touched_scenes.contains(&scene_id) {
            self.touched_scenes.push(scene_id);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncedPaneCamera {
    pub pane_id: u64,
    pub zoom: f32,
    pub center: Vec2,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl SyncedPaneCamera {
    #[must_use]
    pub const fn new(pane_id: u64) -> Self {
        Self {
            pane_id,
            zoom: 1.0,
            center: Vec2::ZERO,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
        }
    }

    pub fn zoom_at_offset(&mut self, factor: f32, anchor_offset: Vec2) -> f32 {
        let old_zoom = clamp_sync_zoom(self.zoom);
        let safe_factor = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            1.0
        };
        let new_zoom = clamp_sync_zoom(old_zoom * safe_factor);
        let ratio = if old_zoom > 1e-6 {
            new_zoom / old_zoom
        } else {
            1.0
        };
        let safe_anchor = sanitize_vec2(anchor_offset);
        let safe_center = sanitize_vec2(self.center);
        self.zoom = new_zoom;
        self.center = safe_anchor - (safe_anchor - safe_center) * ratio;
        ratio
    }

    pub fn zoom_at(&mut self, factor: f32, pointer: Vec2, viewport_rect: Rect) -> f32 {
        self.zoom_at_offset(factor, anchor_offset_in_viewport(pointer, viewport_rect))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncedViewportState {
    pub pane_id: u64,
    pub scene_id: CanvasSceneId,
    pub sync_group: Option<u8>,
    pub camera: SyncedPaneCamera,
    pub viewport_size: [f32; 2],
    pub content_size: [f32; 2],
    pub presentation: PresentationState,
}

impl SyncedViewportState {
    #[must_use]
    pub fn new(
        pane_id: u64,
        scene_id: CanvasSceneId,
        sync_group: Option<u8>,
        viewport_size: [f32; 2],
        content_size: [f32; 2],
    ) -> Self {
        Self {
            pane_id,
            scene_id,
            sync_group,
            camera: SyncedPaneCamera::new(pane_id),
            viewport_size: sanitize_extent(viewport_size),
            content_size: sanitize_extent(content_size),
            presentation: PresentationState::default(),
        }
    }

    #[must_use]
    pub fn from_viewport_spec(
        spec: &SceneViewportSpec,
        viewport_size: [f32; 2],
        content_size: [f32; 2],
    ) -> Self {
        let pane_id = spec.pane_id.0;
        let rotation_deg = normalize_angle_360(spec.camera.rotation_deg());
        let camera = SyncedPaneCamera {
            pane_id,
            zoom: clamp_sync_zoom(spec.camera.effective_zoom()),
            center: sanitize_vec2(spec.camera.center()),
            rotation_deg,
            flip_x: spec.camera.flip_x,
            flip_y: spec.camera.flip_y,
        };
        Self {
            pane_id,
            scene_id: spec.scene_id,
            sync_group: spec.sync_group,
            camera,
            viewport_size: sanitize_extent(viewport_size),
            content_size: sanitize_extent(content_size),
            presentation: spec.presentation_state(),
        }
    }

    #[inline]
    #[must_use]
    pub fn fit_scale(&self) -> f32 {
        compute_contain_fit_scale(self.viewport_size, self.content_size)
    }

    #[inline]
    #[must_use]
    pub fn fitted_content_size(&self) -> [f32; 2] {
        let content = sanitize_extent(self.content_size);
        let fit = self.fit_scale();
        [content[0] * fit, content[1] * fit]
    }

    #[inline]
    #[must_use]
    pub fn physical_pixel_scale(&self) -> f32 {
        (self.fit_scale() * clamp_sync_zoom(self.camera.zoom)).max(1e-6)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MultiSyncGroupRouter {
    pub default_scale_space: SyncScaleSpace,
    pub default_filter_mask: SyncFilterMask,
    pub group_configs: BTreeMap<u8, SyncGroupConfig>,
}

impl MultiSyncGroupRouter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn with_scale_space(mut self, scale_space: SyncScaleSpace) -> Self {
        self.default_scale_space = scale_space;
        self
    }

    #[must_use]
    pub const fn with_filter_mask(mut self, filter_mask: SyncFilterMask) -> Self {
        self.default_filter_mask = filter_mask;
        self
    }

    pub fn set_group_config(&mut self, group_id: u8, config: SyncGroupConfig) {
        self.group_configs.insert(group_id, config);
    }

    pub fn clear_group_config(&mut self, group_id: u8) -> Option<SyncGroupConfig> {
        self.group_configs.remove(&group_id)
    }

    #[must_use]
    pub fn config_for_group(&self, group_id: u8) -> SyncGroupConfig {
        self.group_configs
            .get(&group_id)
            .copied()
            .unwrap_or(SyncGroupConfig {
                scale_space: self.default_scale_space,
                filter_mask: self.default_filter_mask,
            })
    }

    pub fn restore_default_filter_mask(&mut self) {
        self.default_filter_mask.restore_defaults();
    }

    pub fn toggle_primary_group(sync_group: &mut Option<u8>) -> Option<u8> {
        *sync_group = if sync_group.is_some() {
            None
        } else {
            Some(DEFAULT_PRIMARY_SYNC_GROUP)
        };
        *sync_group
    }

    pub fn assign_group(sync_group: &mut Option<u8>, group_id: Option<u8>) {
        *sync_group = group_id;
    }

    #[must_use]
    pub fn group_member_ids(&self, group_id: u8, viewports: &[SyncedViewportState]) -> Vec<u64> {
        viewports
            .iter()
            .filter(|vp| vp.sync_group == Some(group_id))
            .map(|vp| vp.pane_id)
            .collect()
    }

    #[must_use]
    pub fn resolve_targets(
        &self,
        source_pane_id: u64,
        alt_held: bool,
        viewports: &[SyncedViewportState],
    ) -> Vec<u64> {
        let Some(src) = viewports.iter().find(|vp| vp.pane_id == source_pane_id) else {
            return Vec::new();
        };
        if alt_held {
            return vec![source_pane_id];
        }
        let Some(group_id) = src.sync_group else {
            return vec![source_pane_id];
        };
        viewports
            .iter()
            .filter(|vp| vp.sync_group == Some(group_id))
            .map(|vp| vp.pane_id)
            .collect()
    }

    pub fn apply_camera_input(
        &self,
        source_pane_id: u64,
        input: StageCameraInput,
        alt_held: bool,
        viewports: &mut [SyncedViewportState],
    ) -> Vec<u64> {
        let Some(src_idx) = viewports.iter().position(|vp| vp.pane_id == source_pane_id) else {
            return Vec::new();
        };
        let src_before = viewports[src_idx];
        let old_zoom = clamp_sync_zoom(src_before.camera.zoom);
        let old_fit = src_before.fit_scale();
        let old_fitted_span = src_before.fitted_content_size();

        let (src_new_zoom, pan_delta, zoom_anchor, new_rotation) = match input {
            StageCameraInput::ZoomBy { factor } => {
                let f = sanitize_positive_factor(factor);
                (clamp_sync_zoom(old_zoom * f), Vec2::ZERO, None, None)
            }
            StageCameraInput::ZoomAt {
                factor,
                anchor_offset,
            } => {
                let f = sanitize_positive_factor(factor);
                (
                    clamp_sync_zoom(old_zoom * f),
                    Vec2::ZERO,
                    Some(sanitize_vec2(anchor_offset)),
                    None,
                )
            }
            StageCameraInput::SetZoom { zoom } => (clamp_sync_zoom(zoom), Vec2::ZERO, None, None),
            StageCameraInput::PanBy { delta } => (old_zoom, sanitize_vec2(delta), None, None),
            StageCameraInput::SetRotation { rotation_deg } => (
                old_zoom,
                Vec2::ZERO,
                None,
                Some(normalize_angle_360(rotation_deg)),
            ),
            StageCameraInput::RotateBy { delta_deg } => {
                let d = if delta_deg.is_finite() {
                    delta_deg
                } else {
                    0.0
                };
                (
                    old_zoom,
                    Vec2::ZERO,
                    None,
                    Some(normalize_angle_360(src_before.camera.rotation_deg + d)),
                )
            }
            StageCameraInput::DragOverviewRedBox { .. } => return Vec::new(),
        };

        let zoom_ratio = if old_zoom > 1e-6 {
            src_new_zoom / old_zoom
        } else {
            1.0
        };
        let src_new_pixel_scale = (old_fit * src_new_zoom).max(1e-6);

        let group_cfg = src_before
            .sync_group
            .filter(|_| !alt_held)
            .map(|gid| (gid, self.config_for_group(gid)));

        let mut touched = Vec::new();
        for vp in viewports.iter_mut() {
            let is_source = vp.pane_id == source_pane_id;
            let cfg = if is_source {
                None
            } else {
                match group_cfg {
                    Some((gid, cfg)) if vp.sync_group == Some(gid) => Some(cfg),
                    _ => continue,
                }
            };

            match input {
                StageCameraInput::SetRotation { .. } | StageCameraInput::RotateBy { .. } => {
                    if let Some(cfg) = cfg
                        && !cfg.filter_mask.rotation
                    {
                        continue;
                    }
                    if let Some(rot) = new_rotation {
                        vp.camera.rotation_deg = rot;
                        vp.presentation.rotation_deg = rot;
                        touched.push(vp.pane_id);
                    }
                }
                StageCameraInput::PanBy { .. } => {
                    if let Some(cfg) = cfg
                        && !cfg.filter_mask.pan
                    {
                        continue;
                    }
                    let mapped_delta = if is_source {
                        pan_delta
                    } else if let Some(cfg) = cfg {
                        map_pan_delta(
                            pan_delta,
                            cfg.scale_space,
                            &src_before,
                            old_zoom,
                            old_fitted_span,
                            vp,
                            clamp_sync_zoom(vp.camera.zoom),
                        )
                    } else {
                        pan_delta
                    };
                    vp.camera.center = sanitize_vec2(vp.camera.center) + mapped_delta;
                    touched.push(vp.pane_id);
                }
                StageCameraInput::ZoomBy { .. } | StageCameraInput::SetZoom { .. } => {
                    if let Some(cfg) = cfg
                        && !cfg.filter_mask.zoom
                    {
                        continue;
                    }
                    let target_zoom = if is_source {
                        src_new_zoom
                    } else if let Some(cfg) = cfg {
                        compute_peer_target_zoom(
                            input,
                            cfg.scale_space,
                            clamp_sync_zoom(vp.camera.zoom),
                            src_new_zoom,
                            zoom_ratio,
                            src_new_pixel_scale,
                            vp.fit_scale(),
                        )
                    } else {
                        src_new_zoom
                    };
                    vp.camera.zoom = target_zoom;
                    touched.push(vp.pane_id);
                }
                StageCameraInput::ZoomAt { .. } => {
                    if let Some(cfg) = cfg
                        && !cfg.filter_mask.zoom
                    {
                        continue;
                    }
                    let prev_zoom = clamp_sync_zoom(vp.camera.zoom);
                    let target_zoom = if is_source {
                        src_new_zoom
                    } else if let Some(cfg) = cfg {
                        compute_peer_target_zoom(
                            input,
                            cfg.scale_space,
                            prev_zoom,
                            src_new_zoom,
                            zoom_ratio,
                            src_new_pixel_scale,
                            vp.fit_scale(),
                        )
                    } else {
                        src_new_zoom
                    };
                    let allow_pan = cfg.is_none_or(|c| c.filter_mask.pan);
                    if allow_pan && let Some(src_anchor) = zoom_anchor {
                        let mapped_anchor = if is_source {
                            src_anchor
                        } else if let Some(cfg) = cfg {
                            map_anchor_offset(
                                src_anchor,
                                cfg.scale_space,
                                &src_before,
                                old_fitted_span,
                                vp,
                            )
                        } else {
                            src_anchor
                        };
                        let pane_ratio = if prev_zoom > 1e-6 {
                            target_zoom / prev_zoom
                        } else {
                            1.0
                        };
                        let safe_center = sanitize_vec2(vp.camera.center);
                        vp.camera.center =
                            mapped_anchor - (mapped_anchor - safe_center) * pane_ratio;
                    }
                    vp.camera.zoom = target_zoom;
                    touched.push(vp.pane_id);
                }
                StageCameraInput::DragOverviewRedBox { .. } => {}
            }
        }
        touched
    }

    pub fn snap_group_to_source(
        &self,
        source_pane_id: u64,
        viewports: &mut [SyncedViewportState],
        scenes: &mut [CanvasSceneSpec],
        scope_policy: &AttributeScopePolicy,
    ) -> SyncBroadcastOutcome {
        let mut outcome = SyncBroadcastOutcome::default();
        let Some(src) = viewports
            .iter()
            .copied()
            .find(|vp| vp.pane_id == source_pane_id)
        else {
            return outcome;
        };
        let Some(group_id) = src.sync_group else {
            return outcome;
        };
        let cfg = self.config_for_group(group_id);
        let src_zoom = clamp_sync_zoom(src.camera.zoom);
        let src_pixel_scale = src.physical_pixel_scale();
        let src_fitted_span = src.fitted_content_size();
        let src_effective = resolve_viewport_effective_presentation(&src, scenes, scope_policy);

        for vp in viewports.iter_mut() {
            if vp.pane_id == source_pane_id || vp.sync_group != Some(group_id) {
                continue;
            }
            let mut pane_changed = false;
            if cfg.filter_mask.rotation {
                let rot = normalize_angle_360(src_effective.rotation_deg);
                vp.camera.rotation_deg = rot;
                vp.presentation.rotation_deg = rot;
                if scope_policy.rotation == AttributeScope::Scene
                    && let Some(scene) = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id)
                {
                    scene.scene_rotation_deg = rot;
                    outcome.record_scene(vp.scene_id);
                }
                pane_changed = true;
            }
            if cfg.filter_mask.mirror {
                vp.camera.flip_x = src_effective.mirror.flip_x;
                vp.camera.flip_y = src_effective.mirror.flip_y;
                vp.presentation.mirror = src_effective.mirror;
                if scope_policy.mirror == AttributeScope::Scene
                    && let Some(scene) = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id)
                {
                    scene.scene_mirror = src_effective.mirror;
                    outcome.record_scene(vp.scene_id);
                }
                pane_changed = true;
            }
            if cfg.filter_mask.zoom {
                vp.camera.zoom = match cfg.scale_space {
                    SyncScaleSpace::NormalizedFit => src_zoom,
                    SyncScaleSpace::PhysicalOneToOne => {
                        clamp_sync_zoom(src_pixel_scale / vp.fit_scale())
                    }
                };
                pane_changed = true;
            }
            if cfg.filter_mask.pan {
                vp.camera.center = map_center_snapshot(
                    sanitize_vec2(src.camera.center),
                    cfg.scale_space,
                    &src,
                    src_zoom,
                    src_fitted_span,
                    vp,
                    clamp_sync_zoom(vp.camera.zoom),
                );
                pane_changed = true;
            }
            if cfg.filter_mask.tiling {
                vp.presentation.tiling = src_effective.tiling;
                if scope_policy.tiling == AttributeScope::Scene
                    && let Some(scene) = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id)
                {
                    scene.scene_effect.tiling = src_effective.tiling;
                    outcome.record_scene(vp.scene_id);
                }
                pane_changed = true;
            }
            if cfg.filter_mask.channel_mode {
                vp.presentation.channel_mode = src_effective.channel_mode;
                if scope_policy.channel_mode == AttributeScope::Scene
                    && let Some(scene) = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id)
                {
                    scene.scene_effect.channel_mode = src_effective.channel_mode;
                    outcome.record_scene(vp.scene_id);
                }
                pane_changed = true;
            }
            if cfg.filter_mask.filter {
                vp.presentation.filter = src_effective.filter;
                if scope_policy.filter == AttributeScope::Scene
                    && let Some(scene) = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id)
                {
                    scene.scene_effect.filter = src_effective.filter;
                    outcome.record_scene(vp.scene_id);
                }
                pane_changed = true;
            }
            if cfg.filter_mask.pixel_grid {
                vp.presentation.pixel_grid_enabled = src_effective.pixel_grid_enabled;
                if scope_policy.pixel_grid == AttributeScope::Scene
                    && let Some(scene) = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id)
                {
                    scene.scene_effect.pixel_grid_enabled = src_effective.pixel_grid_enabled;
                    outcome.record_scene(vp.scene_id);
                }
                pane_changed = true;
            }
            if cfg.filter_mask.backdrop {
                vp.presentation.backdrop = src_effective.backdrop;
                vp.presentation.alpha_checkerboard = src_effective.alpha_checkerboard;
                if scope_policy.backdrop == AttributeScope::Scene
                    && let Some(scene) = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id)
                {
                    scene.scene_effect.backdrop = src_effective.backdrop;
                    scene.scene_effect.alpha_checkerboard = src_effective.alpha_checkerboard;
                    outcome.record_scene(vp.scene_id);
                }
                pane_changed = true;
            }
            if pane_changed {
                outcome.record_pane(vp.pane_id);
            }
        }
        outcome
    }

    pub fn apply_presentation_change(
        &self,
        source_pane_id: u64,
        change: PresentationSyncChange,
        alt_held: bool,
        viewports: &mut [SyncedViewportState],
        scenes: &mut [CanvasSceneSpec],
        scope_policy: &AttributeScopePolicy,
    ) -> SyncBroadcastOutcome {
        let mut outcome = SyncBroadcastOutcome::default();
        let Some(src) = viewports
            .iter()
            .copied()
            .find(|vp| vp.pane_id == source_pane_id)
        else {
            return outcome;
        };
        let src_effective = resolve_viewport_effective_presentation(&src, scenes, scope_policy);
        let resolved_change = match change {
            PresentationSyncChange::ToggleMirrorX => {
                let mut next = src_effective.mirror;
                next.toggle_x();
                PresentationSyncChange::SetMirror(next)
            }
            PresentationSyncChange::ToggleMirrorY => {
                let mut next = src_effective.mirror;
                next.toggle_y();
                PresentationSyncChange::SetMirror(next)
            }
            other => other,
        };

        let broadcast_group = src.sync_group.filter(|gid| {
            !alt_held
                && mask_allows_change(&self.config_for_group(*gid).filter_mask, resolved_change)
        });

        for vp in viewports.iter_mut() {
            let is_source = vp.pane_id == source_pane_id;
            let in_broadcast = broadcast_group.is_some_and(|gid| vp.sync_group == Some(gid));
            if !is_source && !in_broadcast {
                continue;
            }
            let scene_mut = scenes.iter_mut().find(|s| s.scene_id == vp.scene_id);
            let scene_touched =
                apply_single_presentation_change(vp, scene_mut, scope_policy, resolved_change);
            outcome.record_pane(vp.pane_id);
            if scene_touched {
                outcome.record_scene(vp.scene_id);
            }
        }
        outcome
    }
}

fn sanitize_vec2(v: Vec2) -> Vec2 {
    Vec2::new(
        if v.x.is_finite() { v.x } else { 0.0 },
        if v.y.is_finite() { v.y } else { 0.0 },
    )
}

fn sanitize_extent(extent: [f32; 2]) -> [f32; 2] {
    [
        if extent[0].is_finite() {
            extent[0].max(1.0)
        } else {
            1.0
        },
        if extent[1].is_finite() {
            extent[1].max(1.0)
        } else {
            1.0
        },
    ]
}

fn sanitize_positive_factor(factor: f32) -> f32 {
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        1.0
    }
}

fn compute_contain_fit_scale(viewport_size: [f32; 2], content_size: [f32; 2]) -> f32 {
    let vp = sanitize_extent(viewport_size);
    let content = sanitize_extent(content_size);
    (vp[0] / content[0]).min(vp[1] / content[1]).max(1e-6)
}

fn compute_peer_target_zoom(
    input: StageCameraInput,
    scale_space: SyncScaleSpace,
    peer_prev_zoom: f32,
    src_new_zoom: f32,
    zoom_ratio: f32,
    src_new_pixel_scale: f32,
    peer_fit_scale: f32,
) -> f32 {
    match input {
        StageCameraInput::SetZoom { .. } => match scale_space {
            SyncScaleSpace::NormalizedFit => src_new_zoom,
            SyncScaleSpace::PhysicalOneToOne => {
                clamp_sync_zoom(src_new_pixel_scale / peer_fit_scale.max(1e-6))
            }
        },
        StageCameraInput::ZoomBy { .. } | StageCameraInput::ZoomAt { .. } => {
            clamp_sync_zoom(peer_prev_zoom * zoom_ratio)
        }
        StageCameraInput::PanBy { .. }
        | StageCameraInput::SetRotation { .. }
        | StageCameraInput::RotateBy { .. }
        | StageCameraInput::DragOverviewRedBox { .. } => peer_prev_zoom,
    }
}

fn map_pan_delta(
    src_delta: Vec2,
    scale_space: SyncScaleSpace,
    src: &SyncedViewportState,
    src_zoom: f32,
    src_fitted_span: [f32; 2],
    dst: &SyncedViewportState,
    dst_zoom: f32,
) -> Vec2 {
    match scale_space {
        SyncScaleSpace::PhysicalOneToOne => src_delta,
        SyncScaleSpace::NormalizedFit => {
            let dst_fitted_span = dst.fitted_content_size();
            if (src_fitted_span[0] - dst_fitted_span[0]).abs() < 1e-6
                && (src_fitted_span[1] - dst_fitted_span[1]).abs() < 1e-6
                && (src_zoom - dst_zoom).abs() < 1e-6
                && (src.camera.rotation_deg - dst.camera.rotation_deg).abs() < 1e-6
                && src.camera.flip_x == dst.camera.flip_x
                && src.camera.flip_y == dst.camera.flip_y
            {
                return src_delta;
            }
            let local_src = apply_ortho_view_inverse(
                src_delta,
                src.camera.rotation_deg,
                src.camera.flip_x,
                src.camera.flip_y,
            );
            let denom_x = (src_fitted_span[0] * src_zoom).max(1e-6);
            let denom_y = (src_fitted_span[1] * src_zoom).max(1e-6);
            let local_dst = Vec2::new(
                local_src.x / denom_x * (dst_fitted_span[0] * dst_zoom),
                local_src.y / denom_y * (dst_fitted_span[1] * dst_zoom),
            );
            apply_ortho_view_matrix(
                local_dst,
                dst.camera.rotation_deg,
                dst.camera.flip_x,
                dst.camera.flip_y,
            )
        }
    }
}

fn map_anchor_offset(
    src_anchor: Vec2,
    scale_space: SyncScaleSpace,
    src: &SyncedViewportState,
    src_fitted_span: [f32; 2],
    dst: &SyncedViewportState,
) -> Vec2 {
    match scale_space {
        SyncScaleSpace::PhysicalOneToOne => src_anchor,
        SyncScaleSpace::NormalizedFit => {
            let dst_fitted_span = dst.fitted_content_size();
            if (src_fitted_span[0] - dst_fitted_span[0]).abs() < 1e-6
                && (src_fitted_span[1] - dst_fitted_span[1]).abs() < 1e-6
                && (src.camera.rotation_deg - dst.camera.rotation_deg).abs() < 1e-6
                && src.camera.flip_x == dst.camera.flip_x
                && src.camera.flip_y == dst.camera.flip_y
            {
                return src_anchor;
            }
            let local_src = apply_ortho_view_inverse(
                src_anchor,
                src.camera.rotation_deg,
                src.camera.flip_x,
                src.camera.flip_y,
            );
            let local_dst = Vec2::new(
                local_src.x / src_fitted_span[0].max(1e-6) * dst_fitted_span[0],
                local_src.y / src_fitted_span[1].max(1e-6) * dst_fitted_span[1],
            );
            apply_ortho_view_matrix(
                local_dst,
                dst.camera.rotation_deg,
                dst.camera.flip_x,
                dst.camera.flip_y,
            )
        }
    }
}

fn map_center_snapshot(
    src_center: Vec2,
    scale_space: SyncScaleSpace,
    src: &SyncedViewportState,
    src_zoom: f32,
    src_fitted_span: [f32; 2],
    dst: &SyncedViewportState,
    dst_zoom: f32,
) -> Vec2 {
    map_pan_delta(
        src_center,
        scale_space,
        src,
        src_zoom,
        src_fitted_span,
        dst,
        dst_zoom,
    )
}

fn resolve_viewport_effective_presentation(
    vp: &SyncedViewportState,
    scenes: &[CanvasSceneSpec],
    scope_policy: &AttributeScopePolicy,
) -> PresentationState {
    let scene_state = scenes
        .iter()
        .find(|s| s.scene_id == vp.scene_id)
        .map(CanvasSceneSpec::presentation_state)
        .unwrap_or(vp.presentation);
    let resolved = unbound_widgets::canvas_scene::resolve_effective_presentation(
        scope_policy,
        &scene_state,
        &vp.presentation,
    );
    PresentationState {
        tiling: resolved.tiling,
        mirror: resolved.mirror,
        rotation_deg: resolved.rotation_deg,
        channel_mode: resolved.channel_mode,
        filter: resolved.filter,
        pixel_grid_enabled: resolved.pixel_grid_enabled,
        backdrop: resolved.backdrop,
        alpha_checkerboard: resolved.alpha_checkerboard,
    }
}

const fn mask_allows_change(mask: &SyncFilterMask, change: PresentationSyncChange) -> bool {
    match change {
        PresentationSyncChange::SetRotationDeg(_) => mask.rotation,
        PresentationSyncChange::SetMirror(_)
        | PresentationSyncChange::ToggleMirrorX
        | PresentationSyncChange::ToggleMirrorY => mask.mirror,
        PresentationSyncChange::SetTiling(_) => mask.tiling,
        PresentationSyncChange::SetChannelMode(_) => mask.channel_mode,
        PresentationSyncChange::SetFilter(_) => mask.filter,
        PresentationSyncChange::SetPixelGrid(_) => mask.pixel_grid,
        PresentationSyncChange::SetBackdrop { .. } => mask.backdrop,
    }
}

fn apply_single_presentation_change(
    vp: &mut SyncedViewportState,
    scene: Option<&mut CanvasSceneSpec>,
    scope_policy: &AttributeScopePolicy,
    change: PresentationSyncChange,
) -> bool {
    match change {
        PresentationSyncChange::SetRotationDeg(deg) => {
            let rot = normalize_angle_360(deg);
            vp.camera.rotation_deg = rot;
            vp.presentation.rotation_deg = rot;
            if scope_policy.rotation == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_rotation_deg = rot;
                return true;
            }
            false
        }
        PresentationSyncChange::SetMirror(mirror) => {
            vp.camera.flip_x = mirror.flip_x;
            vp.camera.flip_y = mirror.flip_y;
            vp.presentation.mirror = mirror;
            if scope_policy.mirror == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_mirror = mirror;
                return true;
            }
            false
        }
        PresentationSyncChange::ToggleMirrorX => {
            vp.presentation.mirror.toggle_x();
            vp.camera.flip_x = vp.presentation.mirror.flip_x;
            if scope_policy.mirror == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_mirror = vp.presentation.mirror;
                return true;
            }
            false
        }
        PresentationSyncChange::ToggleMirrorY => {
            vp.presentation.mirror.toggle_y();
            vp.camera.flip_y = vp.presentation.mirror.flip_y;
            if scope_policy.mirror == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_mirror = vp.presentation.mirror;
                return true;
            }
            false
        }
        PresentationSyncChange::SetTiling(tiling) => {
            vp.presentation.tiling = tiling;
            if scope_policy.tiling == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_effect.tiling = tiling;
                return true;
            }
            false
        }
        PresentationSyncChange::SetChannelMode(channel_mode) => {
            vp.presentation.channel_mode = channel_mode;
            if scope_policy.channel_mode == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_effect.channel_mode = channel_mode;
                return true;
            }
            false
        }
        PresentationSyncChange::SetFilter(filter) => {
            vp.presentation.filter = filter;
            if scope_policy.filter == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_effect.filter = filter;
                return true;
            }
            false
        }
        PresentationSyncChange::SetPixelGrid(enabled) => {
            vp.presentation.pixel_grid_enabled = enabled;
            if scope_policy.pixel_grid == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_effect.pixel_grid_enabled = enabled;
                return true;
            }
            false
        }
        PresentationSyncChange::SetBackdrop {
            backdrop,
            alpha_checkerboard,
        } => {
            vp.presentation.backdrop = backdrop;
            if let Some(alpha) = alpha_checkerboard {
                vp.presentation.alpha_checkerboard = alpha;
            }
            if scope_policy.backdrop == AttributeScope::Scene
                && let Some(scene) = scene
            {
                scene.scene_effect.backdrop = backdrop;
                if let Some(alpha) = alpha_checkerboard {
                    scene.scene_effect.alpha_checkerboard = alpha;
                }
                return true;
            }
            false
        }
    }
}

#[inline]
#[must_use]
pub fn anchor_offset_in_viewport(pointer: Vec2, viewport_rect: Rect) -> Vec2 {
    let center = viewport_rect.center();
    let offset = pointer - center;
    if offset.x.is_finite() && offset.y.is_finite() {
        offset
    } else {
        Vec2::ZERO
    }
}

#[inline]
#[must_use]
pub fn clamp_sync_zoom(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        return 1.0;
    }
    zoom.clamp(DEFAULT_MIN_SYNC_ZOOM, DEFAULT_MAX_SYNC_ZOOM)
}

#[must_use]
pub fn is_reserved_global_alt_shortcut(alt_held: bool, key: char) -> bool {
    if !alt_held {
        return false;
    }
    matches!(key.to_ascii_lowercase(), 'i' | 'n' | '0')
}

#[must_use]
pub const fn resolve_wheel_target(
    hovered_pane_id: Option<u64>,
    focused_pane_id: Option<u64>,
) -> Option<u64> {
    if hovered_pane_id.is_some() {
        hovered_pane_id
    } else {
        focused_pane_id
    }
}

#[must_use]
pub fn resolve_keyboard_targets(
    group: &CameraSyncGroup,
    focused_pane_id: Option<u64>,
    all_pane_ids: &[u64],
    alt_held: bool,
) -> Vec<u64> {
    let Some(focus) = focused_pane_id else {
        return Vec::new();
    };
    if group.mode == CameraSyncMode::Synced && !alt_held {
        all_pane_ids
            .iter()
            .copied()
            .filter(|id| group.overview_pane_id != Some(*id))
            .collect()
    } else {
        vec![focus]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CameraSyncGroup {
    pub mode: CameraSyncMode,
    pub scale_space: SyncScaleSpace,
    pub overview_pane_id: Option<u64>,
    pub detail_pane_id: Option<u64>,
}

impl CameraSyncGroup {
    #[must_use]
    pub const fn new(mode: CameraSyncMode) -> Self {
        Self {
            mode,
            scale_space: SyncScaleSpace::NormalizedFit,
            overview_pane_id: None,
            detail_pane_id: None,
        }
    }

    pub fn set_overview_detail(&mut self, overview_pane_id: u64, detail_pane_id: u64) {
        self.mode = CameraSyncMode::OverviewDetail;
        self.overview_pane_id = Some(overview_pane_id);
        self.detail_pane_id = Some(detail_pane_id);
    }

    pub fn set_mode(
        &mut self,
        mode: CameraSyncMode,
        focused_pane_id: Option<u64>,
        panes: &mut [SyncedPaneCamera],
    ) {
        self.mode = mode;
        if mode != CameraSyncMode::OverviewDetail {
            self.overview_pane_id = None;
            self.detail_pane_id = None;
        }
        if mode == CameraSyncMode::Synced {
            self.snap_to_focus(focused_pane_id, panes);
        }
    }

    pub fn snap_to_focus(&self, focused_pane_id: Option<u64>, panes: &mut [SyncedPaneCamera]) {
        let Some(focus_id) = focused_pane_id else {
            return;
        };
        let Some(src) = panes.iter().copied().find(|p| p.pane_id == focus_id) else {
            return;
        };
        let target_zoom = clamp_sync_zoom(src.zoom);
        let target_center = src.center;
        let target_rotation = normalize_angle_360(src.rotation_deg);
        for pane in panes.iter_mut() {
            if pane.pane_id == focus_id || self.overview_pane_id == Some(pane.pane_id) {
                continue;
            }
            pane.zoom = target_zoom;
            pane.center = target_center;
            pane.rotation_deg = target_rotation;
        }
    }

    pub fn zoom_at(
        &self,
        source_pane_id: u64,
        factor: f32,
        pointer: Vec2,
        viewport_rect: Rect,
        alt_held: bool,
        panes: &mut [SyncedPaneCamera],
    ) -> Vec<u64> {
        let anchor_offset = anchor_offset_in_viewport(pointer, viewport_rect);
        self.apply_input(
            source_pane_id,
            StageCameraInput::ZoomAt {
                factor,
                anchor_offset,
            },
            alt_held,
            panes,
        )
    }

    pub fn apply_input(
        &self,
        source_pane_id: u64,
        input: StageCameraInput,
        alt_held: bool,
        panes: &mut [SyncedPaneCamera],
    ) -> Vec<u64> {
        if let StageCameraInput::DragOverviewRedBox {
            red_box_delta,
            detail_scale_factor,
        } = input
        {
            if self.mode != CameraSyncMode::OverviewDetail {
                return Vec::new();
            }
            let Some(detail_id) = self.detail_pane_id else {
                return Vec::new();
            };
            let Some(detail) = panes.iter_mut().find(|p| p.pane_id == detail_id) else {
                return Vec::new();
            };
            let factor = if detail_scale_factor.is_finite() && detail_scale_factor.abs() > 1e-4 {
                detail_scale_factor
            } else {
                1.0
            };
            let delta = Vec2::new(-red_box_delta.x * factor, -red_box_delta.y * factor);
            detail.center += delta;
            return vec![detail_id];
        }

        if self.mode == CameraSyncMode::OverviewDetail
            && self.overview_pane_id == Some(source_pane_id)
        {
            return Vec::new();
        }

        let Some(src_idx) = panes.iter().position(|p| p.pane_id == source_pane_id) else {
            return Vec::new();
        };
        let old_zoom = clamp_sync_zoom(panes[src_idx].zoom);
        let (new_zoom, pan_delta, zoom_anchor, new_rotation) = match input {
            StageCameraInput::ZoomBy { factor } => {
                let f = sanitize_positive_factor(factor);
                (clamp_sync_zoom(old_zoom * f), Vec2::ZERO, None, None)
            }
            StageCameraInput::ZoomAt {
                factor,
                anchor_offset,
            } => {
                let f = sanitize_positive_factor(factor);
                (
                    clamp_sync_zoom(old_zoom * f),
                    Vec2::ZERO,
                    Some(sanitize_vec2(anchor_offset)),
                    None,
                )
            }
            StageCameraInput::SetZoom { zoom } => (clamp_sync_zoom(zoom), Vec2::ZERO, None, None),
            StageCameraInput::PanBy { delta } => (old_zoom, sanitize_vec2(delta), None, None),
            StageCameraInput::SetRotation { rotation_deg } => (
                old_zoom,
                Vec2::ZERO,
                None,
                Some(normalize_angle_360(rotation_deg)),
            ),
            StageCameraInput::RotateBy { delta_deg } => {
                let d = if delta_deg.is_finite() {
                    delta_deg
                } else {
                    0.0
                };
                (
                    old_zoom,
                    Vec2::ZERO,
                    None,
                    Some(normalize_angle_360(panes[src_idx].rotation_deg + d)),
                )
            }
            StageCameraInput::DragOverviewRedBox { .. } => unreachable!(),
        };
        let zoom_ratio = if old_zoom > 1e-6 {
            new_zoom / old_zoom
        } else {
            1.0
        };

        let broadcast = self.mode == CameraSyncMode::Synced && !alt_held;
        let mut touched = Vec::new();
        for pane in panes.iter_mut() {
            let is_source = pane.pane_id == source_pane_id;
            if !is_source && (!broadcast || self.overview_pane_id == Some(pane.pane_id)) {
                continue;
            }
            if let Some(rot) = new_rotation {
                pane.rotation_deg = rot;
                touched.push(pane.pane_id);
                continue;
            }
            let prev_pane_zoom = clamp_sync_zoom(pane.zoom);
            let target_zoom = match input {
                StageCameraInput::SetZoom { .. } => new_zoom,
                StageCameraInput::ZoomBy { .. } | StageCameraInput::ZoomAt { .. } => {
                    match self.scale_space {
                        SyncScaleSpace::NormalizedFit => {
                            clamp_sync_zoom(prev_pane_zoom * zoom_ratio)
                        }
                        SyncScaleSpace::PhysicalOneToOne => {
                            if is_source {
                                new_zoom
                            } else {
                                clamp_sync_zoom(prev_pane_zoom * zoom_ratio)
                            }
                        }
                    }
                }
                StageCameraInput::PanBy { .. } => prev_pane_zoom,
                StageCameraInput::SetRotation { .. }
                | StageCameraInput::RotateBy { .. }
                | StageCameraInput::DragOverviewRedBox { .. } => unreachable!(),
            };
            if let Some(anchor) = zoom_anchor {
                let pane_ratio = if prev_pane_zoom > 1e-6 {
                    target_zoom / prev_pane_zoom
                } else {
                    1.0
                };
                let safe_center = sanitize_vec2(pane.center);
                pane.center = anchor - (anchor - safe_center) * pane_ratio;
            } else {
                pane.center += pan_delta;
            }
            pane.zoom = target_zoom;
            touched.push(pane.pane_id);
        }
        touched
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrthoDualSourceProjection {
    pub uv_rect: Rect,
    pub center_uv: Vec2,
    pub rotation_rad: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub effective_zoom: f32,
    pub recommended_object_fit: unbound_widgets::ObjectFit,
    pub transparent_border_uv: bool,
    pub content_rect_in_viewport: Rect,
}

impl OrthoDualSourceProjection {
    #[must_use]
    pub fn has_oob_margin(&self) -> bool {
        const EPS: f32 = 1e-4;
        self.uv_rect.origin.x < -EPS
            || self.uv_rect.origin.y < -EPS
            || self.uv_rect.max().x > 1.0 + EPS
            || self.uv_rect.max().y > 1.0 + EPS
    }

    #[must_use]
    pub fn apply_to_external_texture(
        &self,
        mut desc: crate::ExternalTextureDesc,
    ) -> crate::ExternalTextureDesc {
        desc.fit = self.recommended_object_fit;
        desc.sample_uv = Some(self.uv_rect);
        desc.transparent_border_uv = self.transparent_border_uv;
        desc.rotation = self.rotation_rad;
        desc.flip_x = self.flip_x;
        desc.flip_y = self.flip_y;
        desc
    }
}

#[must_use]
pub fn compute_ortho_dual_source_uv(
    zoom: f32,
    center: Vec2,
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
    viewport_size: [f32; 2],
    image_size: [f32; 2],
) -> OrthoDualSourceProjection {
    let effective_zoom = clamp_sync_zoom(zoom);
    let rot_deg = if rotation_deg.is_finite() {
        rotation_deg
    } else {
        0.0
    };
    let vw = viewport_size[0].max(1.0);
    let vh = viewport_size[1].max(1.0);
    let iw = image_size[0].max(1.0);
    let ih = image_size[1].max(1.0);

    let fit_scale = (vw / iw).min(vh / ih).max(1e-6);
    let pixel_scale = (fit_scale * effective_zoom).max(1e-6);

    let safe_center = sanitize_vec2(center);
    let local_shift = apply_ortho_view_inverse(safe_center, rot_deg, flip_x, flip_y);
    let center_uv = Vec2::new(
        0.5 - local_shift.x / (iw * pixel_scale),
        0.5 - local_shift.y / (ih * pixel_scale),
    );

    let uv_w = vw / (iw * pixel_scale);
    let uv_h = vh / (ih * pixel_scale);
    let uv_rect = Rect::new(
        center_uv.x - uv_w * 0.5,
        center_uv.y - uv_h * 0.5,
        uv_w,
        uv_h,
    );
    const EPS: f32 = 1e-4;
    let transparent_border_uv = uv_rect.origin.x < -EPS
        || uv_rect.origin.y < -EPS
        || uv_rect.max().x > 1.0 + EPS
        || uv_rect.max().y > 1.0 + EPS;
    let content_w = iw * pixel_scale;
    let content_h = ih * pixel_scale;
    let content_rect_in_viewport = Rect::new(
        vw * 0.5 + safe_center.x - content_w * 0.5,
        vh * 0.5 + safe_center.y - content_h * 0.5,
        content_w,
        content_h,
    );

    OrthoDualSourceProjection {
        uv_rect,
        center_uv,
        rotation_rad: rot_deg.to_radians(),
        flip_x,
        flip_y,
        effective_zoom,
        recommended_object_fit: unbound_widgets::ObjectFit::Fill,
        transparent_border_uv,
        content_rect_in_viewport,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_widgets::canvas_scene::{CanvasSourceId, resolve_effective_presentation};
    use unbound_widgets::viewport_stage::StagePaneId;

    fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

    #[test]
    fn sync_group_snap_to_focus_and_alt_break_lock() {
        let mut panes = vec![
            SyncedPaneCamera {
                pane_id: 1,
                zoom: 3.0,
                center: Vec2::new(12.0, -8.0),
                ..SyncedPaneCamera::new(1)
            },
            SyncedPaneCamera::new(2),
        ];
        let mut group = CameraSyncGroup::new(CameraSyncMode::Independent);
        group.set_mode(CameraSyncMode::Synced, Some(1), &mut panes);
        assert!((panes[1].zoom - 3.0).abs() < 1e-5);
        assert_eq!(panes[1].center, Vec2::new(12.0, -8.0));

        let touched = group.apply_input(
            1,
            StageCameraInput::ZoomBy { factor: 2.0 },
            true,
            &mut panes,
        );
        assert_eq!(touched, vec![1]);
        assert!((panes[0].zoom - 6.0).abs() < 1e-5);
        assert!((panes[1].zoom - 3.0).abs() < 1e-5);

        let touched_all = group.apply_input(
            1,
            StageCameraInput::PanBy {
                delta: Vec2::new(4.0, 5.0),
            },
            false,
            &mut panes,
        );
        assert_eq!(touched_all, vec![1, 2]);
        assert_eq!(panes[0].center, Vec2::new(16.0, -3.0));
        assert_eq!(panes[1].center, Vec2::new(16.0, -3.0));
    }

    #[test]
    fn reserved_alt_shortcuts_are_never_hijacked() {
        assert!(is_reserved_global_alt_shortcut(true, 'i'));
        assert!(is_reserved_global_alt_shortcut(true, 'N'));
        assert!(is_reserved_global_alt_shortcut(true, '0'));
        assert!(!is_reserved_global_alt_shortcut(true, 'z'));
        assert!(!is_reserved_global_alt_shortcut(false, 'i'));
    }

    #[test]
    fn overview_detail_locks_overview_and_reverse_pans_detail() {
        let mut panes = vec![SyncedPaneCamera::new(10), SyncedPaneCamera::new(20)];
        let mut group = CameraSyncGroup::default();
        group.set_overview_detail(10, 20);

        let ignored = group.apply_input(
            10,
            StageCameraInput::ZoomBy { factor: 2.0 },
            false,
            &mut panes,
        );
        assert!(ignored.is_empty());
        assert!((panes[0].zoom - 1.0).abs() < 1e-5);

        let moved = group.apply_input(
            10,
            StageCameraInput::DragOverviewRedBox {
                red_box_delta: Vec2::new(10.0, -6.0),
                detail_scale_factor: 2.0,
            },
            false,
            &mut panes,
        );
        assert_eq!(moved, vec![20]);
        assert_eq!(panes[1].center, Vec2::new(-20.0, 12.0));
    }

    #[test]
    fn ortho_dual_source_uv_supports_zoom_below_one_and_rotation() {
        let proj = compute_ortho_dual_source_uv(
            0.5,
            Vec2::ZERO,
            0.0,
            false,
            false,
            [800.0, 800.0],
            [800.0, 800.0],
        );
        assert!((proj.uv_rect.size.x - 2.0).abs() < 1e-4);
        assert!((proj.uv_rect.size.y - 2.0).abs() < 1e-4);
        assert!((proj.uv_rect.origin.x - (-0.5)).abs() < 1e-4);
        assert!((proj.uv_rect.origin.y - (-0.5)).abs() < 1e-4);

        let rot_proj = compute_ortho_dual_source_uv(
            2.0,
            Vec2::new(160.0, 0.0),
            90.0,
            false,
            false,
            [800.0, 800.0],
            [800.0, 800.0],
        );
        assert!((rot_proj.center_uv.x - 0.5).abs() < 1e-4);
        assert!((rot_proj.center_uv.y - 0.6).abs() < 1e-4);
        assert_eq!(
            proj.recommended_object_fit,
            unbound_widgets::ObjectFit::Fill
        );
        assert!(proj.transparent_border_uv);
        assert!(proj.has_oob_margin());
        assert!((proj.content_rect_in_viewport.size.x - 400.0).abs() < 1e-3);
        assert!((proj.content_rect_in_viewport.origin.x - 200.0).abs() < 1e-3);
    }

    #[test]
    fn anchor_zoom_pins_texel_under_pointer_across_rotations_and_flips() {
        let viewport = Rect::new(100.0, 50.0, 800.0, 600.0);
        let image_size = [1600.0, 900.0];
        let pointer = Vec2::new(660.0, 210.0);

        let sample_uv_at_pointer = |cam: &SyncedPaneCamera| -> Vec2 {
            let proj = compute_ortho_dual_source_uv(
                cam.zoom,
                cam.center,
                cam.rotation_deg,
                cam.flip_x,
                cam.flip_y,
                [viewport.size.x, viewport.size.y],
                image_size,
            );
            let local = pointer - viewport.center();
            let fit = (viewport.size.x / image_size[0])
                .min(viewport.size.y / image_size[1])
                .max(1e-6);
            let inv = apply_ortho_view_inverse(local, cam.rotation_deg, cam.flip_x, cam.flip_y);
            let scale = fit * proj.effective_zoom;
            Vec2::new(
                proj.center_uv.x + inv.x / (image_size[0] * scale),
                proj.center_uv.y + inv.y / (image_size[1] * scale),
            )
        };

        for &(rot, fx, fy) in &[
            (0.0, false, false),
            (90.0, false, false),
            (180.0, true, false),
            (270.0, true, true),
            (37.5, false, true),
        ] {
            let mut cam = SyncedPaneCamera {
                pane_id: 1,
                zoom: 1.5,
                center: Vec2::new(24.0, -18.0),
                rotation_deg: rot,
                flip_x: fx,
                flip_y: fy,
            };
            let before = sample_uv_at_pointer(&cam);
            cam.zoom_at(2.25, pointer, viewport);
            let after_in = sample_uv_at_pointer(&cam);
            assert!(
                (before.x - after_in.x).abs() < 1e-4 && (before.y - after_in.y).abs() < 1e-4,
                "zoom in shifted texel at rot={rot} fx={fx} fy={fy}: before={before:?} after={after_in:?}"
            );
            cam.zoom_at(0.3, pointer, viewport);
            let after_out = sample_uv_at_pointer(&cam);
            assert!(
                (before.x - after_out.x).abs() < 1e-4 && (before.y - after_out.y).abs() < 1e-4,
                "zoom out shifted texel at rot={rot} fx={fx} fy={fy}: before={before:?} after={after_out:?}"
            );
        }
    }

    #[test]
    fn n_pane_sync_group_broadcasts_anchor_zoom_to_all_nine_panes() {
        let mut panes: Vec<SyncedPaneCamera> = (1..=9).map(SyncedPaneCamera::new).collect();
        let group = CameraSyncGroup::new(CameraSyncMode::Synced);
        let viewport = Rect::new(0.0, 0.0, 400.0, 400.0);
        let pointer = Vec2::new(300.0, 150.0);

        let touched = group.zoom_at(5, 2.0, pointer, viewport, false, &mut panes);
        assert_eq!(touched.len(), 9);
        for pane in &panes {
            assert!((pane.zoom - 2.0).abs() < 1e-5);
            assert!((pane.center.x - (-100.0)).abs() < 1e-4);
            assert!((pane.center.y - 50.0).abs() < 1e-4);
        }
    }

    #[test]
    fn sync_filter_mask_defaults_restore_and_serde() {
        assert_serde::<SyncFilterMask>();
        assert_serde::<SyncGroupConfig>();
        assert_serde::<MultiSyncGroupRouter>();

        let mut mask = SyncFilterMask::default();
        assert!(mask.is_default());
        assert!(mask.pan);
        assert!(mask.zoom);
        assert!(mask.rotation);
        assert!(mask.mirror);
        assert!(mask.tiling);
        assert!(!mask.channel_mode);
        assert!(!mask.filter);
        assert!(!mask.pixel_grid);
        assert!(!mask.backdrop);
        assert!(mask.has_camera_sync());
        assert!(mask.has_presentation_sync());

        mask.pan = false;
        mask.channel_mode = true;
        mask.backdrop = true;
        assert!(!mask.is_default());

        let json = serde_json::to_string(&mask).expect("serialize SyncFilterMask");
        let parsed: SyncFilterMask =
            serde_json::from_str(&json).expect("deserialize SyncFilterMask");
        assert_eq!(parsed, mask);

        mask.restore_defaults();
        assert!(mask.is_default());
        assert_eq!(mask, SyncFilterMask::default_mask());
        assert!(!SyncFilterMask::none().has_camera_sync());
        assert!(!SyncFilterMask::none().has_presentation_sync());
        assert!(SyncFilterMask::camera_only().has_camera_sync());
        assert!(SyncFilterMask::all().backdrop);
    }

    #[test]
    fn multi_sync_group_router_eight_viewports_independent_groups_and_alt_override() {
        let mut viewports = vec![
            SyncedViewportState::new(
                1,
                CanvasSceneId(101),
                Some(1),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(
                2,
                CanvasSceneId(102),
                Some(1),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(
                3,
                CanvasSceneId(103),
                Some(1),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(
                4,
                CanvasSceneId(104),
                Some(2),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(
                5,
                CanvasSceneId(105),
                Some(2),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(
                6,
                CanvasSceneId(106),
                Some(2),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(
                7,
                CanvasSceneId(107),
                Some(3),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(
                8,
                CanvasSceneId(108),
                None,
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
        ];
        viewports[1].camera.rotation_deg = 45.0;

        let router = MultiSyncGroupRouter::new();
        assert_eq!(router.group_member_ids(1, &viewports), vec![1, 2, 3]);
        assert_eq!(router.group_member_ids(2, &viewports), vec![4, 5, 6]);
        assert_eq!(router.resolve_targets(8, false, &viewports), vec![8]);
        assert_eq!(router.resolve_targets(1, true, &viewports), vec![1]);

        let touched_g1 = router.apply_camera_input(
            1,
            StageCameraInput::ZoomBy { factor: 2.0 },
            false,
            &mut viewports,
        );
        assert_eq!(touched_g1, vec![1, 2, 3]);
        for vp in &viewports[0..3] {
            assert!((vp.camera.zoom - 2.0).abs() < 1e-5);
        }
        for vp in &viewports[3..8] {
            assert!((vp.camera.zoom - 1.0).abs() < 1e-5);
        }

        let touched_rot = router.apply_camera_input(
            1,
            StageCameraInput::SetRotation {
                rotation_deg: 135.0,
            },
            false,
            &mut viewports,
        );
        assert_eq!(touched_rot, vec![1, 2, 3]);
        for vp in &viewports[0..3] {
            assert!((vp.camera.rotation_deg - 135.0).abs() < 1e-4);
            assert!((vp.presentation.rotation_deg - 135.0).abs() < 1e-4);
        }
        assert!((viewports[3].camera.rotation_deg - 0.0).abs() < 1e-4);

        let touched_g2 = router.apply_camera_input(
            5,
            StageCameraInput::PanBy {
                delta: Vec2::new(30.0, -15.0),
            },
            false,
            &mut viewports,
        );
        assert_eq!(touched_g2, vec![4, 5, 6]);
        for vp in &viewports[3..6] {
            assert_eq!(vp.camera.center, Vec2::new(30.0, -15.0));
        }
        assert_eq!(viewports[0].camera.center, Vec2::ZERO);
        assert_eq!(viewports[6].camera.center, Vec2::ZERO);
        assert_eq!(viewports[7].camera.center, Vec2::ZERO);

        let touched_alt = router.apply_camera_input(
            4,
            StageCameraInput::PanBy {
                delta: Vec2::new(10.0, 10.0),
            },
            true,
            &mut viewports,
        );
        assert_eq!(touched_alt, vec![4]);
        assert_eq!(viewports[3].camera.center, Vec2::new(40.0, -5.0));
        assert_eq!(viewports[4].camera.center, Vec2::new(30.0, -15.0));

        let touched_unlinked = router.apply_camera_input(
            8,
            StageCameraInput::ZoomBy { factor: 3.0 },
            false,
            &mut viewports,
        );
        assert_eq!(touched_unlinked, vec![8]);
        assert!((viewports[7].camera.zoom - 3.0).abs() < 1e-5);
        assert!((viewports[6].camera.zoom - 1.0).abs() < 1e-5);

        assert_eq!(
            MultiSyncGroupRouter::toggle_primary_group(&mut viewports[7].sync_group),
            Some(DEFAULT_PRIMARY_SYNC_GROUP)
        );
        assert_eq!(
            MultiSyncGroupRouter::toggle_primary_group(&mut viewports[7].sync_group),
            None
        );
    }

    #[test]
    fn cross_scene_tiling_and_mirror_sync_broadcasts_across_different_scenes() {
        let mut scenes = vec![
            CanvasSceneSpec::single(CanvasSceneId(10), CanvasSourceId(100)),
            CanvasSceneSpec::single(CanvasSceneId(20), CanvasSourceId(200)),
            CanvasSceneSpec::single(CanvasSceneId(30), CanvasSourceId(300)),
            CanvasSceneSpec::single(CanvasSceneId(40), CanvasSourceId(400)),
        ];
        let mut viewports = vec![
            SyncedViewportState::from_viewport_spec(
                &SceneViewportSpec::new(StagePaneId(1), CanvasSceneId(10)).with_sync_group(Some(1)),
                [800.0, 600.0],
                [2048.0, 2048.0],
            ),
            SyncedViewportState::from_viewport_spec(
                &SceneViewportSpec::new(StagePaneId(2), CanvasSceneId(20)).with_sync_group(Some(1)),
                [600.0, 600.0],
                [1024.0, 1024.0],
            ),
            SyncedViewportState::from_viewport_spec(
                &SceneViewportSpec::new(StagePaneId(3), CanvasSceneId(30)).with_sync_group(Some(2)),
                [800.0, 600.0],
                [2048.0, 2048.0],
            ),
            SyncedViewportState::from_viewport_spec(
                &SceneViewportSpec::new(StagePaneId(4), CanvasSceneId(40)).with_sync_group(None),
                [800.0, 600.0],
                [2048.0, 2048.0],
            ),
        ];

        let policy = AttributeScopePolicy::default();
        let mut router = MultiSyncGroupRouter::new();

        let tiling_outcome = router.apply_presentation_change(
            1,
            PresentationSyncChange::SetTiling(ViewportTilingMode::Both),
            false,
            &mut viewports,
            &mut scenes,
            &policy,
        );
        assert_eq!(tiling_outcome.touched_panes, vec![1, 2]);
        assert_eq!(
            tiling_outcome.touched_scenes,
            vec![CanvasSceneId(10), CanvasSceneId(20)]
        );
        assert_eq!(scenes[0].scene_effect.tiling, ViewportTilingMode::Both);
        assert_eq!(scenes[1].scene_effect.tiling, ViewportTilingMode::Both);
        assert_eq!(scenes[2].scene_effect.tiling, ViewportTilingMode::Off);
        assert_eq!(scenes[3].scene_effect.tiling, ViewportTilingMode::Off);

        let mirror_outcome = router.apply_presentation_change(
            1,
            PresentationSyncChange::ToggleMirrorX,
            false,
            &mut viewports,
            &mut scenes,
            &policy,
        );
        assert_eq!(mirror_outcome.touched_panes, vec![1, 2]);
        assert_eq!(
            mirror_outcome.touched_scenes,
            vec![CanvasSceneId(10), CanvasSceneId(20)]
        );
        assert!(scenes[0].scene_mirror.flip_x);
        assert!(scenes[1].scene_mirror.flip_x);
        assert!(viewports[0].camera.flip_x);
        assert!(viewports[1].camera.flip_x);
        assert!(!scenes[2].scene_mirror.flip_x);
        assert!(!scenes[3].scene_mirror.flip_x);

        let channel_blocked = router.apply_presentation_change(
            1,
            PresentationSyncChange::SetChannelMode(HdrChannelMode::Alpha),
            false,
            &mut viewports,
            &mut scenes,
            &policy,
        );
        assert_eq!(channel_blocked.touched_panes, vec![1]);
        assert!(channel_blocked.touched_scenes.is_empty());
        assert_eq!(
            viewports[0].presentation.channel_mode,
            HdrChannelMode::Alpha
        );
        assert_eq!(viewports[1].presentation.channel_mode, HdrChannelMode::Rgba);

        router.set_group_config(
            1,
            SyncGroupConfig::new(
                SyncScaleSpace::NormalizedFit,
                SyncFilterMask {
                    channel_mode: true,
                    filter: true,
                    ..SyncFilterMask::default()
                },
            ),
        );
        let channel_synced = router.apply_presentation_change(
            1,
            PresentationSyncChange::SetChannelMode(HdrChannelMode::Red),
            false,
            &mut viewports,
            &mut scenes,
            &policy,
        );
        assert_eq!(channel_synced.touched_panes, vec![1, 2]);
        assert!(channel_synced.touched_scenes.is_empty());
        let eff_vp2 = resolve_effective_presentation(
            &policy,
            &scenes[1].presentation_state(),
            &viewports[1].presentation,
        );
        assert_eq!(eff_vp2.channel_mode, HdrChannelMode::Red);
        assert_eq!(eff_vp2.tiling, ViewportTilingMode::Both);
        assert!(eff_vp2.mirror.flip_x);
    }

    #[test]
    fn heterogeneous_resolution_and_viewport_size_normalized_fit_vs_physical_one_to_one() {
        let vp_uv = |vp: &SyncedViewportState| -> Vec2 {
            compute_ortho_dual_source_uv(
                vp.camera.zoom,
                vp.camera.center,
                vp.camera.rotation_deg,
                vp.camera.flip_x,
                vp.camera.flip_y,
                vp.viewport_size,
                vp.content_size,
            )
            .center_uv
        };

        let mut norm_vps = vec![
            SyncedViewportState::new(
                1,
                CanvasSceneId(1),
                Some(1),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(2, CanvasSceneId(2), Some(1), [400.0, 300.0], [400.0, 300.0]),
        ];
        let norm_router =
            MultiSyncGroupRouter::new().with_scale_space(SyncScaleSpace::NormalizedFit);

        norm_router.apply_camera_input(
            1,
            StageCameraInput::SetRotation { rotation_deg: 90.0 },
            false,
            &mut norm_vps,
        );
        norm_router.apply_camera_input(
            1,
            StageCameraInput::ZoomAt {
                factor: 2.0,
                anchor_offset: Vec2::new(120.0, -60.0),
            },
            false,
            &mut norm_vps,
        );
        norm_router.apply_camera_input(
            1,
            StageCameraInput::PanBy {
                delta: Vec2::new(80.0, 40.0),
            },
            false,
            &mut norm_vps,
        );

        assert!((norm_vps[0].camera.zoom - 2.0).abs() < 1e-5);
        assert!((norm_vps[1].camera.zoom - 2.0).abs() < 1e-5);
        let uv1 = vp_uv(&norm_vps[0]);
        let uv2 = vp_uv(&norm_vps[1]);
        assert!(
            (uv1.x - uv2.x).abs() < 1e-4 && (uv1.y - uv2.y).abs() < 1e-4,
            "NormalizedFit UV mismatch: uv1={uv1:?} uv2={uv2:?}"
        );

        let mut phys_vps = vec![
            SyncedViewportState::new(
                1,
                CanvasSceneId(1),
                Some(1),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(2, CanvasSceneId(2), Some(1), [400.0, 300.0], [400.0, 300.0]),
        ];
        let phys_router =
            MultiSyncGroupRouter::new().with_scale_space(SyncScaleSpace::PhysicalOneToOne);

        phys_router.apply_camera_input(
            1,
            StageCameraInput::SetZoom { zoom: 2.0 },
            false,
            &mut phys_vps,
        );
        assert!((phys_vps[0].physical_pixel_scale() - 1.0).abs() < 1e-5);
        assert!((phys_vps[1].physical_pixel_scale() - 1.0).abs() < 1e-5);
        assert!((phys_vps[0].camera.zoom - 2.0).abs() < 1e-5);
        assert!((phys_vps[1].camera.zoom - 1.0).abs() < 1e-5);

        phys_router.apply_camera_input(
            1,
            StageCameraInput::PanBy {
                delta: Vec2::new(40.0, -25.0),
            },
            false,
            &mut phys_vps,
        );
        assert_eq!(phys_vps[0].camera.center, Vec2::new(40.0, -25.0));
        assert_eq!(phys_vps[1].camera.center, Vec2::new(40.0, -25.0));
    }

    #[test]
    fn sync_filter_mask_blocks_disabled_camera_dimensions_and_snap_syncs_enabled_fields() {
        let mut scenes = vec![
            CanvasSceneSpec::single(CanvasSceneId(1), CanvasSourceId(1)),
            CanvasSceneSpec::single(CanvasSceneId(2), CanvasSourceId(2)),
        ];
        scenes[0].scene_effect.tiling = ViewportTilingMode::Horizontal;
        scenes[0].scene_mirror = SceneMirrorState::new(false, true);

        let mut viewports = vec![
            SyncedViewportState::new(
                1,
                CanvasSceneId(1),
                Some(1),
                [800.0, 600.0],
                [1600.0, 1200.0],
            ),
            SyncedViewportState::new(2, CanvasSceneId(2), Some(1), [400.0, 300.0], [800.0, 600.0]),
        ];
        viewports[0].camera.zoom = 2.5;
        viewports[0].camera.center = Vec2::new(60.0, -30.0);
        viewports[0].camera.rotation_deg = 45.0;
        viewports[0].presentation.rotation_deg = 45.0;

        let router = MultiSyncGroupRouter::new().with_filter_mask(SyncFilterMask {
            pan: false,
            zoom: true,
            rotation: false,
            mirror: true,
            tiling: true,
            channel_mode: false,
            filter: false,
            pixel_grid: false,
            backdrop: false,
        });

        let pan_touched = router.apply_camera_input(
            1,
            StageCameraInput::PanBy {
                delta: Vec2::new(20.0, 10.0),
            },
            false,
            &mut viewports,
        );
        assert_eq!(pan_touched, vec![1]);
        assert_eq!(viewports[1].camera.center, Vec2::ZERO);

        let rot_touched = router.apply_camera_input(
            1,
            StageCameraInput::SetRotation { rotation_deg: 90.0 },
            false,
            &mut viewports,
        );
        assert_eq!(rot_touched, vec![1]);
        assert!((viewports[1].camera.rotation_deg - 0.0).abs() < 1e-5);

        let zoom_at_touched = router.apply_camera_input(
            1,
            StageCameraInput::ZoomAt {
                factor: 2.0,
                anchor_offset: Vec2::new(100.0, 50.0),
            },
            false,
            &mut viewports,
        );
        assert_eq!(zoom_at_touched, vec![1, 2]);
        assert!((viewports[1].camera.zoom - 2.0).abs() < 1e-5);
        assert_eq!(viewports[1].camera.center, Vec2::ZERO);

        let snap_outcome = router.snap_group_to_source(
            1,
            &mut viewports,
            &mut scenes,
            &AttributeScopePolicy::default(),
        );
        assert_eq!(snap_outcome.touched_panes, vec![2]);
        assert_eq!(snap_outcome.touched_scenes, vec![CanvasSceneId(2)]);
        assert!((viewports[1].camera.zoom - viewports[0].camera.zoom).abs() < 1e-5);
        assert_eq!(viewports[1].camera.center, Vec2::ZERO);
        assert!((viewports[1].camera.rotation_deg - 0.0).abs() < 1e-5);
        assert_eq!(
            scenes[1].scene_effect.tiling,
            ViewportTilingMode::Horizontal
        );
        assert_eq!(scenes[1].scene_mirror, SceneMirrorState::new(false, true));
    }
}
