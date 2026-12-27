use serde::{Deserialize, Serialize};
use unbound_gpu::HdrChannelMode;
use unbound_math::{Rect, Vec2};

use crate::viewport_2d::{CanvasCamera2D, normalize_angle_360};
use crate::viewport_stage::{
    InteractionPolicy, MAX_STAGE_PANES, SplitNode, StageLayout, StagePaneId, StagePreset,
    ViewportBackdropEffect, ViewportEffect, ViewportFilterMode, ViewportTilingMode,
};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CanvasSourceId(pub u64);

impl CanvasSourceId {
    #[inline]
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CanvasSceneId(pub u64);

impl CanvasSceneId {
    #[inline]
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LayerAlignment {
    #[default]
    FitToBase,
    PixelOneToOneCenter,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SceneMirrorState {
    pub flip_x: bool,
    pub flip_y: bool,
}

impl SceneMirrorState {
    #[inline]
    #[must_use]
    pub const fn new(flip_x: bool, flip_y: bool) -> Self {
        Self { flip_x, flip_y }
    }

    #[inline]
    #[must_use]
    pub const fn is_mirrored(self) -> bool {
        self.flip_x || self.flip_y
    }

    pub fn toggle_x(&mut self) {
        self.flip_x = !self.flip_x;
    }

    pub fn toggle_y(&mut self) {
        self.flip_y = !self.flip_y;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneLayer {
    pub source_id: CanvasSourceId,
    pub visible: bool,
    pub opacity: f32,
    pub alignment: LayerAlignment,
    pub offset: Vec2,
    pub scale: f32,
    pub rotation_deg: f32,
}

impl SceneLayer {
    #[must_use]
    pub const fn new(source_id: CanvasSourceId) -> Self {
        Self {
            source_id,
            visible: true,
            opacity: 1.0,
            alignment: LayerAlignment::FitToBase,
            offset: Vec2::ZERO,
            scale: 1.0,
            rotation_deg: 0.0,
        }
    }

    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    #[must_use]
    pub const fn with_alignment(mut self, alignment: LayerAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    #[must_use]
    pub fn with_offset(mut self, offset: Vec2) -> Self {
        self.offset = Vec2::new(
            if offset.x.is_finite() { offset.x } else { 0.0 },
            if offset.y.is_finite() { offset.y } else { 0.0 },
        );
        self
    }

    #[must_use]
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self
    }

    #[must_use]
    pub fn with_rotation_deg(mut self, rotation_deg: f32) -> Self {
        self.rotation_deg = normalize_angle_360(rotation_deg);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasSceneSpec {
    pub scene_id: CanvasSceneId,
    pub layers: Vec<SceneLayer>,
    pub scene_effect: ViewportEffect,
    pub scene_mirror: SceneMirrorState,
    pub scene_rotation_deg: f32,
}

impl CanvasSceneSpec {
    #[must_use]
    pub fn single(scene_id: CanvasSceneId, source_id: CanvasSourceId) -> Self {
        Self {
            scene_id,
            layers: vec![SceneLayer::new(source_id)],
            scene_effect: ViewportEffect::default(),
            scene_mirror: SceneMirrorState::default(),
            scene_rotation_deg: 0.0,
        }
    }

    #[must_use]
    pub fn multi_layer(scene_id: CanvasSceneId, layers: Vec<SceneLayer>) -> Self {
        Self {
            scene_id,
            layers,
            scene_effect: ViewportEffect::default(),
            scene_mirror: SceneMirrorState::default(),
            scene_rotation_deg: 0.0,
        }
    }

    pub fn push_layer(&mut self, layer: SceneLayer) {
        self.layers.push(layer);
    }

    pub fn remove_layer(&mut self, index: usize) -> Option<SceneLayer> {
        if index < self.layers.len() {
            Some(self.layers.remove(index))
        } else {
            None
        }
    }

    #[inline]
    #[must_use]
    pub fn is_multi_layer(&self) -> bool {
        self.layers.len() > 1
    }

    pub fn visible_layers(&self) -> impl Iterator<Item = &SceneLayer> {
        self.layers.iter().filter(|layer| layer.visible && layer.opacity > 0.0)
    }

    #[must_use]
    pub fn presentation_state(&self) -> PresentationState {
        PresentationState::from_effect_and_transform(
            self.scene_effect,
            self.scene_mirror,
            self.scene_rotation_deg,
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CanvasViewportSpec {
    pub pane_id: StagePaneId,
    pub scene_id: CanvasSceneId,
    pub camera: CanvasCamera2D,
    pub sync_group: Option<u8>,
    pub viewport_effect: ViewportEffect,
    pub viewport_mirror: SceneMirrorState,
    pub viewport_rotation_deg: f32,
    pub interaction: InteractionPolicy,
}

pub type SceneViewportSpec = CanvasViewportSpec;

impl CanvasViewportSpec {
    #[must_use]
    pub fn new(pane_id: StagePaneId, scene_id: CanvasSceneId) -> Self {
        Self {
            pane_id,
            scene_id,
            camera: CanvasCamera2D::default(),
            sync_group: None,
            viewport_effect: ViewportEffect::default(),
            viewport_mirror: SceneMirrorState::default(),
            viewport_rotation_deg: 0.0,
            interaction: InteractionPolicy::ReadOnlyInspect,
        }
    }

    #[must_use]
    pub const fn with_sync_group(mut self, sync_group: Option<u8>) -> Self {
        self.sync_group = sync_group;
        self
    }

    #[must_use]
    pub const fn with_camera(mut self, camera: CanvasCamera2D) -> Self {
        self.camera = camera;
        self
    }

    #[must_use]
    pub const fn with_interaction(mut self, interaction: InteractionPolicy) -> Self {
        self.interaction = interaction;
        self.camera.interaction = interaction;
        self
    }

    #[must_use]
    pub fn presentation_state(&self) -> PresentationState {
        PresentationState::from_effect_and_transform(
            self.viewport_effect,
            self.viewport_mirror,
            self.viewport_rotation_deg,
        )
    }

    #[must_use]
    pub fn resolve_presentation(
        &self,
        scene: &CanvasSceneSpec,
        policy: &AttributeScopePolicy,
    ) -> EffectivePresentation {
        resolve_effective_presentation(policy, &scene.presentation_state(), &self.presentation_state())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AttributeScope {
    Scene,
    Viewport,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AttributeScopePolicy {
    pub tiling: AttributeScope,
    pub mirror: AttributeScope,
    pub rotation: AttributeScope,
    pub channel_mode: AttributeScope,
    pub filter: AttributeScope,
    pub pixel_grid: AttributeScope,
    pub backdrop: AttributeScope,
}

impl Default for AttributeScopePolicy {
    fn default() -> Self {
        Self::default_policy()
    }
}

impl AttributeScopePolicy {
    #[must_use]
    pub const fn default_policy() -> Self {
        Self {
            tiling: AttributeScope::Scene,
            mirror: AttributeScope::Scene,
            rotation: AttributeScope::Viewport,
            channel_mode: AttributeScope::Viewport,
            filter: AttributeScope::Viewport,
            pixel_grid: AttributeScope::Viewport,
            backdrop: AttributeScope::Viewport,
        }
    }

    pub fn restore_defaults(&mut self) {
        *self = Self::default_policy();
    }

    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self.tiling, AttributeScope::Scene)
            && matches!(self.mirror, AttributeScope::Scene)
            && matches!(self.rotation, AttributeScope::Viewport)
            && matches!(self.channel_mode, AttributeScope::Viewport)
            && matches!(self.filter, AttributeScope::Viewport)
            && matches!(self.pixel_grid, AttributeScope::Viewport)
            && matches!(self.backdrop, AttributeScope::Viewport)
    }

    #[must_use]
    pub const fn all_scene() -> Self {
        Self {
            tiling: AttributeScope::Scene,
            mirror: AttributeScope::Scene,
            rotation: AttributeScope::Scene,
            channel_mode: AttributeScope::Scene,
            filter: AttributeScope::Scene,
            pixel_grid: AttributeScope::Scene,
            backdrop: AttributeScope::Scene,
        }
    }

    #[must_use]
    pub const fn all_viewport() -> Self {
        Self {
            tiling: AttributeScope::Viewport,
            mirror: AttributeScope::Viewport,
            rotation: AttributeScope::Viewport,
            channel_mode: AttributeScope::Viewport,
            filter: AttributeScope::Viewport,
            pixel_grid: AttributeScope::Viewport,
            backdrop: AttributeScope::Viewport,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PresentationState {
    pub tiling: ViewportTilingMode,
    pub mirror: SceneMirrorState,
    pub rotation_deg: f32,
    pub channel_mode: HdrChannelMode,
    pub filter: ViewportFilterMode,
    pub pixel_grid_enabled: bool,
    pub backdrop: ViewportBackdropEffect,
    pub alpha_checkerboard: bool,
}

impl Default for PresentationState {
    fn default() -> Self {
        Self::from_effect_and_transform(ViewportEffect::default(), SceneMirrorState::default(), 0.0)
    }
}

impl PresentationState {
    #[must_use]
    pub fn from_effect_and_transform(
        effect: ViewportEffect,
        mirror: SceneMirrorState,
        rotation_deg: f32,
    ) -> Self {
        Self {
            tiling: effect.tiling,
            mirror,
            rotation_deg: normalize_angle_360(rotation_deg),
            channel_mode: effect.channel_mode,
            filter: effect.filter,
            pixel_grid_enabled: effect.pixel_grid_enabled,
            backdrop: effect.backdrop,
            alpha_checkerboard: effect.alpha_checkerboard,
        }
    }

    #[must_use]
    pub const fn to_viewport_effect(&self) -> ViewportEffect {
        ViewportEffect {
            backdrop: self.backdrop,
            tiling: self.tiling,
            filter: self.filter,
            channel_mode: self.channel_mode,
            pixel_grid_enabled: self.pixel_grid_enabled,
            alpha_checkerboard: self.alpha_checkerboard,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct EffectivePresentation {
    pub tiling: ViewportTilingMode,
    pub mirror: SceneMirrorState,
    pub rotation_deg: f32,
    pub channel_mode: HdrChannelMode,
    pub filter: ViewportFilterMode,
    pub pixel_grid_enabled: bool,
    pub backdrop: ViewportBackdropEffect,
    pub alpha_checkerboard: bool,
}

impl EffectivePresentation {
    #[must_use]
    pub const fn to_viewport_effect(&self) -> ViewportEffect {
        ViewportEffect {
            backdrop: self.backdrop,
            tiling: self.tiling,
            filter: self.filter,
            channel_mode: self.channel_mode,
            pixel_grid_enabled: self.pixel_grid_enabled,
            alpha_checkerboard: self.alpha_checkerboard,
        }
    }
}

#[must_use]
pub fn resolve_effective_presentation(
    policy: &AttributeScopePolicy,
    scene_state: &PresentationState,
    viewport_state: &PresentationState,
) -> EffectivePresentation {
    let tiling = match policy.tiling {
        AttributeScope::Scene => scene_state.tiling,
        AttributeScope::Viewport => viewport_state.tiling,
    };
    let mirror = match policy.mirror {
        AttributeScope::Scene => scene_state.mirror,
        AttributeScope::Viewport => viewport_state.mirror,
    };
    let rotation_deg = match policy.rotation {
        AttributeScope::Scene => normalize_angle_360(scene_state.rotation_deg),
        AttributeScope::Viewport => normalize_angle_360(viewport_state.rotation_deg),
    };
    let channel_mode = match policy.channel_mode {
        AttributeScope::Scene => scene_state.channel_mode,
        AttributeScope::Viewport => viewport_state.channel_mode,
    };
    let filter = match policy.filter {
        AttributeScope::Scene => scene_state.filter,
        AttributeScope::Viewport => viewport_state.filter,
    };
    let pixel_grid_enabled = match policy.pixel_grid {
        AttributeScope::Scene => scene_state.pixel_grid_enabled,
        AttributeScope::Viewport => viewport_state.pixel_grid_enabled,
    };
    let backdrop = match policy.backdrop {
        AttributeScope::Scene => scene_state.backdrop,
        AttributeScope::Viewport => viewport_state.backdrop,
    };
    let alpha_checkerboard = match policy.backdrop {
        AttributeScope::Scene => scene_state.alpha_checkerboard,
        AttributeScope::Viewport => viewport_state.alpha_checkerboard,
    };

    EffectivePresentation {
        tiling,
        mirror,
        rotation_deg,
        channel_mode,
        filter,
        pixel_grid_enabled,
        backdrop,
        alpha_checkerboard,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StageLayoutPreset {
    pub name: String,
    pub preset: StagePreset,
    pub root: Option<SplitNode>,
    pub min_pane_size: Vec2,
    pub scope_policy: AttributeScopePolicy,
}

impl StageLayoutPreset {
    #[must_use]
    pub fn from_layout(
        name: impl Into<String>,
        layout: &StageLayout,
        scope_policy: AttributeScopePolicy,
    ) -> Self {
        Self {
            name: name.into(),
            preset: layout.preset,
            root: layout.root.clone(),
            min_pane_size: layout.min_pane_size,
            scope_policy,
        }
    }

    #[must_use]
    pub fn to_stage_layout(&self) -> StageLayout {
        StageLayout {
            preset: self.preset,
            root: self.root.clone(),
            min_pane_size: self.min_pane_size,
            max_panes: MAX_STAGE_PANES,
            weights_dirty: false,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LodTier {
    #[default]
    Full,
    Half,
    Quarter,
    Thumbnail,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewportLodBudgetHint {
    pub pane_id: StagePaneId,
    pub scene_id: CanvasSceneId,
    pub visible_world_rect: [f32; 4],
    pub effective_zoom: f32,
    pub mip_level: u8,
    pub lod_tier: LodTier,
    pub priority_score: f32,
    pub release_external_handles_immediately: bool,
}

impl ViewportLodBudgetHint {
    #[inline]
    #[must_use]
    pub const fn visible_world_rect_as_rect(&self) -> Rect {
        Rect::new(
            self.visible_world_rect[0],
            self.visible_world_rect[1],
            self.visible_world_rect[2],
            self.visible_world_rect[3],
        )
    }
}

#[must_use]
pub fn compute_viewport_lod_budget_hint(
    pane_id: StagePaneId,
    scene_id: CanvasSceneId,
    camera: &CanvasCamera2D,
    viewport_rect: Rect,
    content_world_bounds: Rect,
    is_focused: bool,
) -> ViewportLodBudgetHint {
    let vp_world = camera.viewport_world_bounds(viewport_rect);
    let min_x = vp_world.origin.x.max(content_world_bounds.origin.x);
    let min_y = vp_world.origin.y.max(content_world_bounds.origin.y);
    let max_x = (vp_world.origin.x + vp_world.size.x)
        .min(content_world_bounds.origin.x + content_world_bounds.size.x);
    let max_y = (vp_world.origin.y + vp_world.size.y)
        .min(content_world_bounds.origin.y + content_world_bounds.size.y);
    let vis_w = (max_x - min_x).max(0.0);
    let vis_h = (max_y - min_y).max(0.0);
    let visible_world_rect = if vis_w > 0.0 && vis_h > 0.0 {
        [min_x, min_y, vis_w, vis_h]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    };

    let effective_zoom = (camera.effective_zoom() * camera.effective_dpi_scale()).max(1e-4);
    let mip_level = if effective_zoom >= 0.75 {
        0
    } else {
        ((-effective_zoom.log2()).floor().clamp(1.0, 8.0)) as u8
    };
    let lod_tier = if effective_zoom >= 0.75 {
        LodTier::Full
    } else if effective_zoom >= 0.375 {
        LodTier::Half
    } else if effective_zoom >= 0.1875 {
        LodTier::Quarter
    } else {
        LodTier::Thumbnail
    };

    let content_area = (content_world_bounds.size.x * content_world_bounds.size.y).max(1.0);
    let visible_ratio = ((vis_w * vis_h) / content_area).clamp(0.0, 1.0);
    let focus_weight = if is_focused { 2.0 } else { 1.0 };
    let priority_score = visible_ratio * effective_zoom.min(4.0) * focus_weight;

    ViewportLodBudgetHint {
        pane_id,
        scene_id,
        visible_world_rect,
        effective_zoom,
        mip_level,
        lod_tier,
        priority_score,
        release_external_handles_immediately: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::MotionPolicy;

    fn assert_serde<T: serde::Serialize + serde::de::DeserializeOwned>() {}

    #[test]
    fn serializable_contracts_implement_serde() {
        assert_serde::<CanvasSourceId>();
        assert_serde::<CanvasSceneId>();
        assert_serde::<LayerAlignment>();
        assert_serde::<SceneMirrorState>();
        assert_serde::<SceneLayer>();
        assert_serde::<AttributeScope>();
        assert_serde::<AttributeScopePolicy>();
        assert_serde::<StageLayoutPreset>();
        assert_serde::<LodTier>();
        assert_serde::<ViewportLodBudgetHint>();
    }

    #[test]
    fn attribute_scope_policy_defaults_and_restore() {
        let mut policy = AttributeScopePolicy::default();
        assert!(policy.is_default());
        assert_eq!(policy.tiling, AttributeScope::Scene);
        assert_eq!(policy.mirror, AttributeScope::Scene);
        assert_eq!(policy.rotation, AttributeScope::Viewport);
        assert_eq!(policy.channel_mode, AttributeScope::Viewport);
        assert_eq!(policy.filter, AttributeScope::Viewport);
        assert_eq!(policy.pixel_grid, AttributeScope::Viewport);
        assert_eq!(policy.backdrop, AttributeScope::Viewport);

        policy.tiling = AttributeScope::Viewport;
        policy.rotation = AttributeScope::Scene;
        policy.channel_mode = AttributeScope::Scene;
        assert!(!policy.is_default());

        policy.restore_defaults();
        assert!(policy.is_default());
        assert_eq!(policy, AttributeScopePolicy::default_policy());
    }

    #[test]
    fn resolve_effective_presentation_respects_per_attribute_scope() {
        let scene_state = PresentationState {
            tiling: ViewportTilingMode::Both,
            mirror: SceneMirrorState::new(true, false),
            rotation_deg: 90.0,
            channel_mode: HdrChannelMode::Red,
            filter: ViewportFilterMode::Nearest,
            pixel_grid_enabled: false,
            backdrop: ViewportBackdropEffect {
                blur_enabled: true,
                blur_radius: 16.0,
                darken_alpha: 0.4,
            },
            alpha_checkerboard: true,
        };
        let viewport_state = PresentationState {
            tiling: ViewportTilingMode::Off,
            mirror: SceneMirrorState::new(false, true),
            rotation_deg: 270.0,
            channel_mode: HdrChannelMode::Alpha,
            filter: ViewportFilterMode::Bilinear,
            pixel_grid_enabled: true,
            backdrop: ViewportBackdropEffect {
                blur_enabled: false,
                blur_radius: 0.0,
                darken_alpha: 0.1,
            },
            alpha_checkerboard: false,
        };

        let default_policy = AttributeScopePolicy::default();
        let resolved =
            resolve_effective_presentation(&default_policy, &scene_state, &viewport_state);
        assert_eq!(resolved.tiling, ViewportTilingMode::Both);
        assert_eq!(resolved.mirror, SceneMirrorState::new(true, false));
        assert_eq!(resolved.rotation_deg, 270.0);
        assert_eq!(resolved.channel_mode, HdrChannelMode::Alpha);
        assert_eq!(resolved.filter, ViewportFilterMode::Bilinear);
        assert!(resolved.pixel_grid_enabled);
        assert_eq!(resolved.backdrop, viewport_state.backdrop);
        assert!(!resolved.alpha_checkerboard);

        let all_scene = resolve_effective_presentation(
            &AttributeScopePolicy::all_scene(),
            &scene_state,
            &viewport_state,
        );
        assert_eq!(all_scene.rotation_deg, 90.0);
        assert_eq!(all_scene.channel_mode, HdrChannelMode::Red);
        assert_eq!(all_scene.filter, ViewportFilterMode::Nearest);
        assert!(!all_scene.pixel_grid_enabled);
        assert!(all_scene.alpha_checkerboard);

        let all_viewport = resolve_effective_presentation(
            &AttributeScopePolicy::all_viewport(),
            &scene_state,
            &viewport_state,
        );
        assert_eq!(all_viewport.tiling, ViewportTilingMode::Off);
        assert_eq!(all_viewport.mirror, SceneMirrorState::new(false, true));
    }

    #[test]
    fn multi_viewport_shared_scene_vs_independent_scenes() {
        let mut shared_scene = CanvasSceneSpec::single(CanvasSceneId(10), CanvasSourceId(100));
        shared_scene.scene_effect.tiling = ViewportTilingMode::Horizontal;
        shared_scene.scene_mirror = SceneMirrorState::new(true, false);

        let mut other_scene = CanvasSceneSpec::single(CanvasSceneId(20), CanvasSourceId(200));
        other_scene.scene_effect.tiling = ViewportTilingMode::Off;

        let mut vp_overview = CanvasViewportSpec::new(StagePaneId(1), CanvasSceneId(10))
            .with_sync_group(Some(1))
            .with_camera(CanvasCamera2D::from_viewport_center(Vec2::ZERO, 0.5));
        vp_overview.viewport_effect.channel_mode = HdrChannelMode::Rgba;

        let mut vp_detail = CanvasViewportSpec::new(StagePaneId(2), CanvasSceneId(10))
            .with_sync_group(Some(1))
            .with_camera(CanvasCamera2D::from_viewport_center(Vec2::new(64.0, 32.0), 4.0));
        vp_detail.viewport_effect.channel_mode = HdrChannelMode::Luma;

        let vp_other = CanvasViewportSpec::new(StagePaneId(3), CanvasSceneId(20))
            .with_sync_group(Some(2));

        let policy = AttributeScopePolicy::default();
        let eff_overview = vp_overview.resolve_presentation(&shared_scene, &policy);
        let eff_detail = vp_detail.resolve_presentation(&shared_scene, &policy);
        let eff_other = vp_other.resolve_presentation(&other_scene, &policy);

        assert_eq!(eff_overview.tiling, ViewportTilingMode::Horizontal);
        assert_eq!(eff_detail.tiling, ViewportTilingMode::Horizontal);
        assert_eq!(eff_overview.mirror, eff_detail.mirror);
        assert_eq!(eff_overview.channel_mode, HdrChannelMode::Rgba);
        assert_eq!(eff_detail.channel_mode, HdrChannelMode::Luma);
        assert_eq!(eff_other.tiling, ViewportTilingMode::Off);
        assert_eq!(vp_overview.sync_group, Some(1));
        assert_eq!(vp_other.sync_group, Some(2));
    }

    #[test]
    fn scene_layer_stack_supports_single_and_n_layers_with_transforms() {
        let mut scene = CanvasSceneSpec::single(CanvasSceneId(1), CanvasSourceId(1));
        assert!(!scene.is_multi_layer());
        assert_eq!(scene.layers.len(), 1);
        assert_eq!(scene.layers[0].alignment, LayerAlignment::FitToBase);

        scene.push_layer(
            SceneLayer::new(CanvasSourceId(2))
                .with_alignment(LayerAlignment::PixelOneToOneCenter)
                .with_offset(Vec2::new(12.0, -8.0))
                .with_scale(1.5)
                .with_rotation_deg(375.0)
                .with_opacity(0.6),
        );
        scene.push_layer(SceneLayer::new(CanvasSourceId(3)).with_visible(false));
        scene.push_layer(SceneLayer::new(CanvasSourceId(4)));

        assert!(scene.is_multi_layer());
        assert_eq!(scene.layers.len(), 4);
        assert_eq!(scene.visible_layers().count(), 3);
        assert!((scene.layers[1].rotation_deg - 15.0).abs() < 1e-4);
        assert_eq!(scene.layers[1].offset, Vec2::new(12.0, -8.0));
        assert_eq!(scene.layers[1].scale, 1.5);

        let removed = scene.remove_layer(2);
        assert!(removed.is_some());
        assert_eq!(scene.layers.len(), 3);
    }

    #[test]
    fn stage_layout_preset_roundtrips_layout_and_scope_policy() {
        let layout = StageLayout::from_preset(
            StagePreset::SideBySide,
            &[StagePaneId(1), StagePaneId(2)],
        );
        let policy = AttributeScopePolicy {
            filter: AttributeScope::Scene,
            ..AttributeScopePolicy::default()
        };

        let preset = StageLayoutPreset::from_layout("SideBySide Compare", &layout, policy);
        let restored = preset.to_stage_layout();
        assert_eq!(restored.preset, StagePreset::SideBySide);
        assert_eq!(restored.root, layout.root);
        assert_eq!(restored.min_pane_size, layout.min_pane_size);
        assert_eq!(preset.scope_policy.filter, AttributeScope::Scene);
    }

    #[test]
    fn lod_budget_hint_tracks_zoom_mip_and_immediate_handle_release() {
        let vp_rect = Rect::new(0.0, 0.0, 400.0, 300.0);
        let content_bounds = Rect::new(-500.0, -500.0, 1000.0, 1000.0);

        let cam_full = CanvasCamera2D::from_viewport_center(Vec2::ZERO, 2.0);
        let hint_full = compute_viewport_lod_budget_hint(
            StagePaneId(1),
            CanvasSceneId(1),
            &cam_full,
            vp_rect,
            content_bounds,
            true,
        );
        assert_eq!(hint_full.lod_tier, LodTier::Full);
        assert_eq!(hint_full.mip_level, 0);
        assert!(hint_full.release_external_handles_immediately);
        assert!(hint_full.visible_world_rect[2] > 0.0);

        let cam_thumb = CanvasCamera2D::from_viewport_center(Vec2::ZERO, 0.1);
        let hint_thumb = compute_viewport_lod_budget_hint(
            StagePaneId(2),
            CanvasSceneId(1),
            &cam_thumb,
            vp_rect,
            content_bounds,
            false,
        );
        assert_eq!(hint_thumb.lod_tier, LodTier::Thumbnail);
        assert!(hint_thumb.mip_level >= 3);
        assert!(hint_full.priority_score > 0.0);
    }

    #[test]
    fn unified_canvas_camera_supports_interaction_policy_and_ortho_roundtrip() {
        let vp = Rect::new(20.0, 30.0, 800.0, 600.0);
        let mut cam = CanvasCamera2D::from_viewport_center(Vec2::new(120.0, -45.0), 1.5)
            .with_rotation_deg(30.0)
            .with_flip(true, false)
            .with_interaction(InteractionPolicy::EditableBoard);

        assert!(!cam.left_drag_pans(false));
        assert!(cam.left_drag_pans(true));
        assert!(cam.allows_element_transform());
        assert!(!cam.pan_from_left_drag(Vec2::new(40.0, 20.0), false));

        let center_before = cam.center();
        assert!(cam.pan_from_left_drag(Vec2::new(40.0, 20.0), true));
        assert_ne!(cam.center(), center_before);

        let anchor = Vec2::new(350.0, 240.0);
        let world_before = cam.screen_to_world_point_in_rect(anchor, vp);
        cam.zoom_at_rect_anchor(anchor, vp, 3.0, 0.0, MotionPolicy::reduced());
        let screen_after = cam.world_point_to_screen_in_rect(world_before, vp);
        assert!((screen_after.x - anchor.x).abs() < 1e-2);
        assert!((screen_after.y - anchor.y).abs() < 1e-2);
    }
}
