mod assets;
mod focus;
mod form;
pub mod key_scope;
mod motion;
mod overlay;
mod scroll;
mod tooltip;
mod widgets;

use crate::AnimationDemandTracker;
use crate::AppContext;
use crate::AppEventSender;
use crate::BlurPrimitiveTarget;
use crate::ErasedUiWidget;
use crate::TitleBarBinding;
use crate::VirtualViewportConfig;
use crate::apply_global_font_scale_to_widget;
use crate::apply_settings_trailing_slot_width;
use crate::assets::AssetHub;
use crate::assets::ExternalTextureHandle;
use crate::assets::TextureBlurRequest;
use crate::canvas_camera::CanvasCamera2D;
use crate::combine_widget_zoom;
use crate::compute_alert_measure_fingerprint;
use crate::compute_text_measure_fingerprint;
use crate::compute_title_bar_safe_insets;
use crate::compute_zoom_measure_fingerprint;
use crate::dialogs;
use crate::form::FormBindingStore;
use crate::i18n::I18nBundle;
use crate::i18n::LayoutDirection;
use crate::i18n::Locale;
use crate::key_scope::KeyScope;
use crate::layout_pending;
use crate::layout_transition::LayoutTransitionConfig;
use crate::layout_transition::OverlayFlipOptions;
use crate::memo::ViewMemoCache;
use crate::overlay_manager::OverlayManager;
use crate::presence::TransitionScopeContext;
use crate::push_resolved_widget_output;
use crate::resizable_popup::PopupResizeSession;
use crate::scheduler::TimerQueue;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::text_copy_fallback;
use crate::video::{VideoSurfaceDesc, VideoSurfaceHandle};
use crate::window_content_overlay::WindowContentOverlayState;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use unbound_a11y::SemanticIntent;
use unbound_a11y::SemanticRegion;
use unbound_abi::Dim;
use unbound_abi::Edges;
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_gpu::atlas::AtlasUpload;
use unbound_gpu::data::BlendMode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::PrimFlags;
use unbound_gpu::data::PrimType;
use unbound_gpu::data::SubElement;
use unbound_input::CursorKind;
use unbound_input::FocusManager;
use unbound_input::PointerTargetContext;
use unbound_input::{FocusScope, ScopeId};
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_text::TextStyle;
use unbound_theme::ThemeKind;
use unbound_widgets::CanvasTileDraw;
use unbound_widgets::ControlState;
use unbound_widgets::Draw2dCommand;
use unbound_widgets::SceneCollector;
use unbound_widgets::WidgetOutput;
use unbound_widgets::alert::AlertDesc;
use unbound_widgets::badge::BadgeDesc;
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::checkbox::CheckboxDesc;
use unbound_widgets::divider::DividerDesc;
use unbound_widgets::progress::ProgressDesc;
use unbound_widgets::progress::ProgressState;
use unbound_widgets::slider::SliderDesc;
use unbound_widgets::switch::SwitchDesc;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::GlobalDragState;
use unbound_world::NodeDebugMeta;
use unbound_world::NodeId;
use unbound_world::UiWorld;

#[derive(Copy, Clone, Debug)]
pub struct ViewContext {
    pub viewport: Vec2,
    pub theme: ThemeKind,
    pub motion_policy: unbound_anim::MotionPolicy,
    pub loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy,
    pub theme_transition: unbound_theme::ThemeTransitionConfig,
    pub theme_transition_remaining_secs: f32,
    pub hovered: Option<u64>,
    pub hovered_ancestors: [u64; 8],
    pub hovered_ancestors_len: u8,
    pub pressed: Option<u64>,
    pub pressed_ancestors: [u64; 8],
    pub pressed_ancestors_len: u8,
    pub focused: Option<u64>,
    pub focus_visible: bool,
    pub force: bool,
    pub window_maximized: bool,
    pub window_focused: bool,
    pub window_always_on_top: bool,
    pub window_fullscreen: bool,
    pub backdrop_active: bool,
    pub active_title_bar_height: f32,
    pub active_caption_buttons_width: f32,
    pub locale: Locale,
    pub direction: LayoutDirection,
    pub date_time_format_fingerprint: u64,
    pub os_scale: f32,
    pub elapsed_secs: f64,
    pub ui_scale: f32,
    pub effective_scale: f32,
    pub scale_osd_remaining: f32,
    pub font_scale: f32,
    pub shimmer_phase: f32,
    pub spinner_phase: f32,
    pub active_drag_kind: ActiveDragKind,
    pub drag_generation: u64,
    pub has_resolved_theme: bool,
    pub floating_metrics: unbound_theme::FloatingMetrics,
    pub floating_surface: unbound_theme::ResolvedFloatingSurface,
    pub tab_active_style: unbound_theme::TabActiveStyle,
    pub canvas_toolbar_style: unbound_widgets::StylePatch,
}

impl ViewContext {
    #[must_use]
    pub fn font_scale(&self) -> f32 {
        if self.font_scale.is_finite() {
            self.font_scale.clamp(0.75, 2.0)
        } else {
            1.0
        }
    }

    #[must_use]
    pub fn effective_widget_zoom(&self, local_zoom: f32) -> f32 {
        combine_widget_zoom(local_zoom, self.font_scale())
    }

    #[must_use]
    pub const fn is_always_on_top(&self) -> bool {
        self.window_always_on_top
    }

    #[must_use]
    pub const fn title_bar_height(&self) -> f32 {
        self.active_title_bar_height
    }

    #[must_use]
    pub const fn caption_buttons_width(&self) -> f32 {
        self.active_caption_buttons_width
    }

    #[must_use]
    pub fn title_bar_safe_insets(&self) -> Edges {
        compute_title_bar_safe_insets(
            self.active_title_bar_height,
            self.active_caption_buttons_width,
            self.direction,
        )
    }

    #[must_use]
    pub fn hovered_ancestors(&self) -> &[u64] {
        let len = usize::from(self.hovered_ancestors_len).min(self.hovered_ancestors.len());
        &self.hovered_ancestors[..len]
    }

    #[must_use]
    pub fn is_hovered(&self, key: u64) -> bool {
        self.hovered == Some(key) || self.hovered_ancestors().contains(&key)
    }

    #[must_use]
    pub fn pressed_ancestors(&self) -> &[u64] {
        let len = usize::from(self.pressed_ancestors_len).min(self.pressed_ancestors.len());
        &self.pressed_ancestors[..len]
    }

    #[must_use]
    pub fn is_pressed(&self, key: u64) -> bool {
        self.pressed == Some(key) || self.pressed_ancestors().contains(&key)
    }

    #[must_use]
    pub fn control_state(&self, key: u64, disabled: bool, selected: bool) -> ControlState {
        let phase = if disabled {
            unbound_widgets::PointerPhase::Idle
        } else if self.pressed == Some(key) {
            unbound_widgets::PointerPhase::Pressed
        } else if self.is_hovered(key) {
            unbound_widgets::PointerPhase::Hovered
        } else {
            unbound_widgets::PointerPhase::Idle
        };
        let focused = self.focused == Some(key);
        ControlState {
            phase,
            focused,
            focus_visible: focused && self.focus_visible,
            disabled,
            selected,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TreeViewRowSnapshot {
    pub(crate) row: unbound_world::TreeRow,
    pub(crate) item: usize,
    pub(crate) y_offset: f32,
    pub(crate) selected: bool,
    pub(crate) context_target: bool,
    pub(crate) icon: unbound_widgets::TreeRowIcon,
    pub(crate) label: Option<String>,
    pub(crate) divider_before: bool,
    pub(crate) options: unbound_widgets::TreeRowOptions,
    pub(crate) clip_content_y_range: Option<(f32, f32)>,
}

#[derive(Clone, Debug)]
pub struct TreeViewCollapsingRowSnapshot {
    pub(crate) row: unbound_world::TreeRow,
    pub(crate) y_offset: f32,
    pub(crate) clip_content_y_range: (f32, f32),
    pub(crate) icon: unbound_widgets::TreeRowIcon,
    pub(crate) label: Option<String>,
    pub(crate) options: unbound_widgets::TreeRowOptions,
}

#[derive(Clone, Copy, Debug)]
pub struct TreeViewSkeletonRowSnapshot {
    pub(crate) parent_id: u64,
    pub(crate) index: usize,
    pub(crate) depth: u16,
    pub(crate) y_offset: f32,
    pub(crate) width_ratio: f32,
    pub(crate) opacity: f32,
    pub(crate) skeleton_state: unbound_widgets::SkeletonState,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TreeViewScrollSync {
    pub(crate) last_wheel_x: f32,
    pub(crate) last_wheel_y: f32,
    pub(crate) truncated_row_labels: FxHashSet<u64>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DagTableScrollSync {
    pub(crate) last_wheel_y: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompareSecondarySource {
    ExternalTexture(ExternalTextureHandle),
    VideoSurface(VideoSurfaceHandle),
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CompareDiffBinding {
    pub secondary: CompareSecondarySource,
    pub params: unbound_gpu::CompareDiffParams,
}

impl CompareDiffBinding {
    #[must_use]
    pub const fn new(
        secondary: CompareSecondarySource,
        params: unbound_gpu::CompareDiffParams,
    ) -> Self {
        Self { secondary, params }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExternalTextureDesc {
    pub handle: ExternalTextureHandle,
    pub size: Vec2,
    pub fit: unbound_widgets::ObjectFit,
    pub sample_uv: Option<Rect>,
    pub transparent_border_uv: bool,
    pub crop_rect: Option<Rect>,
    pub rotation: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub radius: [f32; 4],
    pub border_width: f32,
    pub border_color: unbound_theme::Token,
    pub tint: unbound_theme::Token,
    pub z: u16,
    pub channel_mask: unbound_gpu::ImageChannelMask,
    pub enable_alpha: bool,
    pub interactive: bool,
    pub filter: unbound_gpu::ExternalTextureFilter,
    pub address_mode: unbound_gpu::TextureAddressMode,
    pub tiling_mode: unbound_widgets::TilingMode,
    pub tiling_viewport: Option<Rect>,
    pub tile_rect: Option<Rect>,
    pub opacity: f32,
    pub blur: unbound_gpu::TextureBlurParams,
    pub hdr_inspector: Option<unbound_gpu::HdrInspectorParams>,
    pub compare_diff: Option<CompareDiffBinding>,
    pub no_aa: bool,
}

impl ExternalTextureDesc {
    #[must_use]
    pub const fn new(
        handle: ExternalTextureHandle,
        size: Vec2,
        fit: unbound_widgets::ObjectFit,
    ) -> Self {
        Self {
            handle,
            size,
            fit,
            sample_uv: None,
            transparent_border_uv: false,
            crop_rect: None,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            radius: [4.0; 4],
            border_width: 0.0,
            border_color: unbound_theme::Token::NONE,
            tint: unbound_theme::Token::NONE,
            z: 690,
            channel_mask: unbound_gpu::ImageChannelMask::Rgba,
            enable_alpha: true,
            interactive: false,
            filter: unbound_gpu::ExternalTextureFilter::Linear,
            address_mode: unbound_gpu::TextureAddressMode::ClampToEdge,
            tiling_mode: unbound_widgets::TilingMode::None,
            tiling_viewport: None,
            tile_rect: None,
            opacity: 1.0,
            blur: unbound_gpu::TextureBlurParams::NONE,
            hdr_inspector: None,
            compare_diff: None,
            no_aa: false,
        }
    }

    #[must_use]
    pub const fn sharp(
        handle: ExternalTextureHandle,
        size: Vec2,
        fit: unbound_widgets::ObjectFit,
    ) -> Self {
        Self::new(handle, size, fit).with_radius(0.0)
    }

    #[must_use]
    pub const fn with_sample_uv(mut self, uv: Rect) -> Self {
        self.sample_uv = Some(uv);
        self
    }

    #[must_use]
    pub const fn with_transparent_border_uv(mut self, enabled: bool) -> Self {
        self.transparent_border_uv = enabled;
        self
    }

    #[must_use]
    pub const fn with_crop_rect(mut self, crop: Rect) -> Self {
        self.crop_rect = Some(crop);
        self
    }

    #[must_use]
    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = if radians.is_finite() { radians } else { 0.0 };
        self
    }

    #[must_use]
    pub const fn with_flip_x(mut self, flip: bool) -> Self {
        self.flip_x = flip;
        self
    }

    #[must_use]
    pub const fn with_flip_y(mut self, flip: bool) -> Self {
        self.flip_y = flip;
        self
    }

    #[must_use]
    pub const fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = [radius; 4];
        self
    }

    #[must_use]
    pub const fn with_radii(mut self, radii: [f32; 4]) -> Self {
        self.radius = radii;
        self
    }

    #[must_use]
    pub const fn with_border(mut self, width: f32, color: unbound_theme::Token) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    #[must_use]
    pub const fn with_tint(mut self, tint: unbound_theme::Token) -> Self {
        self.tint = tint;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_channel_mask(mut self, mask: unbound_gpu::ImageChannelMask) -> Self {
        self.channel_mask = mask;
        self
    }

    #[must_use]
    pub const fn channel_mask(self, mask: unbound_gpu::ImageChannelMask) -> Self {
        self.with_channel_mask(mask)
    }

    #[must_use]
    pub const fn with_enable_alpha(mut self, enable: bool) -> Self {
        self.enable_alpha = enable;
        self
    }

    #[must_use]
    pub const fn enable_alpha(self, enable: bool) -> Self {
        self.with_enable_alpha(enable)
    }

    #[must_use]
    pub const fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    #[must_use]
    pub const fn with_sharp_corners(self) -> Self {
        self.with_radius(0.0)
    }

    #[must_use]
    pub const fn with_filter(mut self, filter: unbound_gpu::ExternalTextureFilter) -> Self {
        self.filter = filter;
        self
    }

    #[must_use]
    pub const fn with_address_mode(mut self, mode: unbound_gpu::TextureAddressMode) -> Self {
        self.address_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_tiling_mode(mut self, mode: unbound_widgets::TilingMode) -> Self {
        self.tiling_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_tiling_viewport(mut self, viewport: Rect) -> Self {
        self.tiling_viewport = Some(viewport);
        self
    }

    #[must_use]
    pub const fn with_tile_rect(mut self, tile_rect: Rect) -> Self {
        self.tile_rect = Some(tile_rect);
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
    pub fn opacity(self, opacity: f32) -> Self {
        self.with_opacity(opacity)
    }

    #[must_use]
    pub const fn with_blur(mut self, blur: unbound_gpu::TextureBlurParams) -> Self {
        self.blur = blur;
        self
    }

    #[must_use]
    pub const fn with_hdr_inspector(mut self, params: unbound_gpu::HdrInspectorParams) -> Self {
        self.hdr_inspector = Some(params);
        self
    }

    #[must_use]
    pub const fn hdr_inspector(mut self, params: Option<unbound_gpu::HdrInspectorParams>) -> Self {
        self.hdr_inspector = params;
        self
    }

    #[must_use]
    pub const fn with_no_aa(mut self, no_aa: bool) -> Self {
        self.no_aa = no_aa;
        self
    }

    #[must_use]
    pub const fn with_compare_diff(
        mut self,
        secondary: CompareSecondarySource,
        params: unbound_gpu::CompareDiffParams,
    ) -> Self {
        self.compare_diff = Some(CompareDiffBinding { secondary, params });
        self
    }

    #[must_use]
    pub const fn compare_diff(mut self, binding: Option<CompareDiffBinding>) -> Self {
        self.compare_diff = binding;
        self
    }

    #[must_use]
    pub const fn with_blur_radius(mut self, radius: f32) -> Self {
        self.blur.radius = radius;
        self
    }

    #[must_use]
    pub const fn with_blur_darken(mut self, alpha: f32, color: [u8; 4]) -> Self {
        self.blur.darken_alpha = alpha;
        self.blur.darken_color = color;
        self
    }
}

pub(crate) fn resolve_tiling_viewport(
    world: &UiWorld,
    node: NodeId,
    draw_rect: Rect,
    tiling_viewport: Option<Rect>,
) -> Rect {
    let Some(local_vp) = tiling_viewport else {
        return draw_rect;
    };
    let container_origin = world
        .get(node)
        .and_then(|data| {
            if data.parent == node {
                None
            } else {
                world
                    .get(data.parent)
                    .map(|parent| parent.world_rect.origin)
            }
        })
        .unwrap_or(Vec2::ZERO);
    local_vp.translate(container_origin)
}

pub(crate) fn record_texture_blur_request(
    requests: &mut Vec<TextureBlurRequest>,
    source_slot: u32,
    width: u32,
    height: u32,
    source_generation: u64,
    params: unbound_gpu::TextureBlurParams,
) {
    record_texture_region_blur_request(
        requests,
        source_slot,
        unbound_gpu::TextureBlurSourceKey::FULL_UV_RECT,
        (width, height),
        None,
        source_generation,
        params,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) struct ImageBlurEmissionPlan {
    pub(crate) has_resolved_image: bool,
    pub(crate) darken_bounds: Rect,
    pub(crate) pre_resolved_slot: Option<u32>,
    pub(crate) pending_key: Option<unbound_gpu::TextureBlurSourceKey>,
    pub(crate) full_uv: ([f32; 2], [f32; 2]),
}

#[inline(never)]
pub(crate) fn prepare_image_blur_emission(
    desc: &unbound_widgets::ImageDesc,
    asset_hub: &AssetHub,
    texture_blurs: &mut Vec<TextureBlurRequest>,
) -> ImageBlurEmissionPlan {
    let resolved_image = if !desc.blur.is_passthrough() || desc.blur.has_darken() {
        match desc.source {
            unbound_widgets::ImageSource::AtlasLayer {
                layer,
                natural_size,
            } => Some(unbound_widgets::ResolvedImage {
                layer,
                uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                size: natural_size,
                rotate_ccw90: desc.pre_rotated_cw90,
            }),
            unbound_widgets::ImageSource::Asset(id) => {
                unbound_widgets::ImageAssetResolver::resolve(asset_hub, id)
            }
        }
    } else {
        None
    };

    let mut plan = ImageBlurEmissionPlan {
        has_resolved_image: resolved_image.is_some(),
        darken_bounds: desc.rect,
        pre_resolved_slot: None,
        pending_key: None,
        full_uv: ([0.0, 0.0], [1.0, 1.0]),
    };

    if let Some(image) = resolved_image {
        let rotate_ccw90 = image.rotate_ccw90 || desc.pre_rotated_cw90;
        let fit = unbound_widgets::fit_image(desc.rect, image.size, desc.fit);
        plan.darken_bounds = fit.rect;
        if !desc.blur.is_passthrough() {
            let source_uv_rect = [
                image.uv.origin.x,
                image.uv.origin.y,
                image.uv.size.x,
                image.uv.size.y,
            ];
            let blur_key = unbound_gpu::TextureBlurSourceKey::sub_rect_with_radius(
                image.layer,
                source_uv_rect,
                desc.blur.radius,
            );
            let (stored_w, stored_h) = if rotate_ccw90 {
                (
                    image.size.y.round().max(1.0) as u32,
                    image.size.x.round().max(1.0) as u32,
                )
            } else {
                (
                    image.size.x.round().max(1.0) as u32,
                    image.size.y.round().max(1.0) as u32,
                )
            };
            let generation = asset_hub.source_slot_generation(image.layer);
            let logical_size = (!blur_key.is_full()).then_some((stored_w, stored_h));
            record_texture_region_blur_request(
                texture_blurs,
                image.layer,
                source_uv_rect,
                (stored_w, stored_h),
                logical_size,
                generation,
                desc.blur,
            );
            let sample = desc
                .sample_uv
                .map_or(fit.uv, unbound_widgets::image::clamp_unit_uv);
            let mapped_sample = if rotate_ccw90 {
                Rect::new(
                    1.0 - sample.max().y,
                    sample.origin.x,
                    sample.height(),
                    sample.width(),
                )
            } else {
                sample
            };
            let (uv_flip_u, uv_flip_v) = if rotate_ccw90 {
                (desc.flip_y, desc.flip_x)
            } else {
                (desc.flip_x, desc.flip_y)
            };
            let (u0, u1) = if uv_flip_u {
                (mapped_sample.max().x, mapped_sample.origin.x)
            } else {
                (mapped_sample.origin.x, mapped_sample.max().x)
            };
            let (v0, v1) = if uv_flip_v {
                (mapped_sample.max().y, mapped_sample.origin.y)
            } else {
                (mapped_sample.origin.y, mapped_sample.max().y)
            };
            plan.full_uv = ([u0, v0], [u1, v1]);
            if let Some(blurred_slot) = asset_hub.blurred_texture_slot_for_key(blur_key) {
                plan.pre_resolved_slot = Some(blurred_slot);
            } else {
                plan.pending_key = Some(blur_key);
            }
        }
    }

    plan
}

pub(crate) struct ImageEmitCtx<'a, 't> {
    pub(crate) collector: &'a mut SceneCollector,
    pub(crate) asset_hub: &'a AssetHub,
    pub(crate) icon_atlas: &'a mut unbound_icons::IconAtlas,
    pub(crate) text_ctx: &'a mut unbound_widgets::TextCtx<'t>,
    pub(crate) icon_motions: &'a mut crate::icon_motion::IconMotionController,
    pub(crate) motion_policy: unbound_anim::MotionPolicy,
    pub(crate) texture_blurs: &'a mut Vec<TextureBlurRequest>,
    pub(crate) blur_targets: &'a mut Vec<BlurPrimitiveTarget>,
    pub(crate) raster_scale: f32,
    pub(crate) high_contrast: bool,
}

#[inline(never)]
pub(crate) fn emit_non_tiled_image_widget(
    ctx: &mut ImageEmitCtx<'_, '_>,
    key: u64,
    desc: &unbound_widgets::ImageDesc,
    state: unbound_widgets::ControlState,
) {
    let blur_plan = prepare_image_blur_emission(desc, ctx.asset_hub, ctx.texture_blurs);
    let has_rotation = desc.rotation.abs() > f32::EPSILON && desc.rotation.is_finite();
    if has_rotation {
        let affine =
            unbound_math::Affine2::around(desc.rect.center(), Vec2::ONE, desc.rotation, Vec2::ZERO);
        ctx.collector
            .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
    }
    let mut out = unbound_widgets::emit_image_with_assets(key, desc, state, ctx.asset_hub);
    apply_image_blur_to_output(&mut out, desc, &blur_plan);
    let prim_start = ctx.collector.primitives.len();
    push_resolved_widget_output(
        ctx.collector,
        key,
        out,
        ctx.icon_atlas,
        ctx.text_ctx,
        ctx.icon_motions,
        ctx.motion_policy,
        ctx.raster_scale,
        ctx.high_contrast,
    );
    if let Some(blur_key) = blur_plan.pending_key {
        for idx in prim_start..ctx.collector.primitives.len() {
            if ctx.collector.primitives[idx].prim_type() == PrimType::Image {
                ctx.blur_targets
                    .push((idx, blur_key, Some(blur_plan.full_uv)));
            }
        }
    }
    if has_rotation {
        ctx.collector.pop_transform();
    }
}

#[inline(never)]
pub(crate) fn apply_image_blur_to_output(
    out: &mut unbound_widgets::WidgetOutput,
    desc: &unbound_widgets::ImageDesc,
    blur_plan: &ImageBlurEmissionPlan,
) {
    if let Some(blurred_slot) = blur_plan.pre_resolved_slot {
        let (p0, p1) = blur_plan.full_uv;
        for primitive in &mut out.primitives {
            if primitive.prim_type() == PrimType::Image {
                primitive.border_token_or_tex = blurred_slot;
                if let Some(payload) = out.payloads.get_mut(primitive.extra_payload_idx as usize) {
                    payload.p0 = p0;
                    payload.p1 = p1;
                }
            }
        }
    }
    if blur_plan.has_resolved_image {
        let img_alpha = if desc.opacity.is_finite() {
            desc.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if let Some(darken) = make_blur_darken_primitive(
            blur_plan.darken_bounds,
            desc.radius,
            desc.blur,
            desc.z.saturating_add(1),
            img_alpha,
        ) {
            out.primitives.push(darken);
        }
    }
}

pub(crate) fn record_texture_region_blur_request(
    requests: &mut Vec<TextureBlurRequest>,
    source_slot: u32,
    source_uv_rect: [f32; 4],
    size: (u32, u32),
    logical_size: Option<(u32, u32)>,
    source_generation: u64,
    params: unbound_gpu::TextureBlurParams,
) {
    let (width, height) = size;
    let norm = params.normalized();
    if norm.is_passthrough() || width == 0 || height == 0 {
        return;
    }
    let key = unbound_gpu::TextureBlurSourceKey::sub_rect_with_radius(
        source_slot,
        source_uv_rect,
        norm.radius,
    );
    if let Some(existing) = requests.iter_mut().find(|r| r.source_key() == key) {
        existing.width = width;
        existing.height = height;
        existing.logical_size = logical_size;
        existing.source_generation = existing.source_generation.max(source_generation);
        existing.params = norm;
    } else {
        requests.push(TextureBlurRequest {
            source_slot,
            source_uv_rect: key.uv_rect(),
            width,
            height,
            logical_size,
            source_generation,
            params: norm,
        });
    }
}

pub(crate) fn process_texture_blurs(
    renderer: &mut unbound_gpu::Renderer,
    blur_tracker: &mut unbound_gpu::TextureBlurSlotTracker,
    asset_hub: &mut AssetHub,
    requests: &[TextureBlurRequest],
) -> bool {
    let mut slot_changed = false;
    for req in requests {
        if req.params.is_passthrough() {
            continue;
        }
        let key = req.source_key();
        let current_gen = asset_hub
            .source_slot_generation(req.source_slot)
            .max(req.source_generation);
        match blur_tracker.evaluate_region(key, req.width, req.height, current_gen, req.params) {
            unbound_gpu::TextureBlurSyncDecision::Passthrough { .. } => {}
            unbound_gpu::TextureBlurSyncDecision::Cached { output_slot } => {
                blur_tracker.touch_region(key);
                if asset_hub.blurred_texture_slot_for_key(key) != Some(output_slot) {
                    if let Some(evicted) =
                        asset_hub.commit_blurred_texture_slot_for_key(key, Some(output_slot))
                        && evicted != output_slot
                    {
                        let _ = renderer.destroy_external_texture(evicted);
                    }
                    slot_changed = true;
                }
            }
            unbound_gpu::TextureBlurSyncDecision::ReuseAndBlur { output_slot, .. } => {
                match renderer.blur_external_texture_region_zero_copy(
                    req.source_slot,
                    req.source_uv_rect,
                    req.logical_size,
                    Some(output_slot),
                    req.params,
                ) {
                    Ok(actual_slot) => {
                        if actual_slot != output_slot {
                            let _ = renderer.destroy_external_texture(output_slot);
                            slot_changed = true;
                        }
                        let evicted = blur_tracker.commit_region(
                            key,
                            actual_slot,
                            req.width,
                            req.height,
                            current_gen,
                            req.params,
                        );
                        for (evicted_key, evicted_slot) in evicted {
                            let _ =
                                asset_hub.commit_blurred_texture_slot_for_key(evicted_key, None);
                            if evicted_slot != actual_slot {
                                let _ = renderer.destroy_external_texture(evicted_slot);
                            }
                        }
                        if asset_hub.blurred_texture_slot_for_key(key) != Some(actual_slot) {
                            if let Some(evicted_slot) = asset_hub
                                .commit_blurred_texture_slot_for_key(key, Some(actual_slot))
                                && evicted_slot != actual_slot
                            {
                                let _ = renderer.destroy_external_texture(evicted_slot);
                            }
                            slot_changed = true;
                        }
                    }
                    Err(error) => {
                        eprintln!(
                            "[unbound-app] Could not refresh zero-copy blur for slot {}: {error:?}",
                            req.source_slot
                        );
                    }
                }
            }
            unbound_gpu::TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot, ..
            } => {
                if let Some(stale) = stale_output_slot {
                    let _ = renderer.destroy_external_texture(stale);
                }
                match renderer.blur_external_texture_region_zero_copy(
                    req.source_slot,
                    req.source_uv_rect,
                    req.logical_size,
                    None,
                    req.params,
                ) {
                    Ok(new_slot) => {
                        let evicted = blur_tracker.commit_region(
                            key,
                            new_slot,
                            req.width,
                            req.height,
                            current_gen,
                            req.params,
                        );
                        for (evicted_key, evicted_slot) in evicted {
                            let _ =
                                asset_hub.commit_blurred_texture_slot_for_key(evicted_key, None);
                            if evicted_slot != new_slot {
                                let _ = renderer.destroy_external_texture(evicted_slot);
                            }
                        }
                        if let Some(evicted_slot) =
                            asset_hub.commit_blurred_texture_slot_for_key(key, Some(new_slot))
                            && evicted_slot != new_slot
                        {
                            let _ = renderer.destroy_external_texture(evicted_slot);
                        }
                        slot_changed = true;
                    }
                    Err(error) => {
                        eprintln!(
                            "[unbound-app] Could not allocate zero-copy blur for slot {}: {error:?}",
                            req.source_slot
                        );
                    }
                }
            }
        }
    }
    slot_changed
}

pub(crate) fn make_blur_darken_primitive(
    rect: Rect,
    radii: [f32; 4],
    blur: unbound_gpu::TextureBlurParams,
    z: u16,
    opacity: f32,
) -> Option<GpuPrimitiveInstance> {
    if !blur.has_darken() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let mut overlay = unbound_widgets::primitive::instance(
        rect,
        radii,
        unbound_theme::Token::NONE,
        unbound_theme::Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    overlay.fill_token_or_uv = blur.effective_darken_rgba_u32();
    overlay.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits(),
    );
    let clamped_opacity = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    overlay.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
    Some(overlay)
}

pub(crate) fn raw_transform_to_affine(m: [f32; 6]) -> Option<unbound_math::Affine2> {
    if !m.iter().all(|v| v.is_finite()) {
        return None;
    }
    let affine = unbound_math::Affine2 {
        m00: m[0],
        m10: m[1],
        m01: m[2],
        m11: m[3],
        tx: m[4],
        ty: m[5],
    };
    if affine.is_identity() {
        None
    } else {
        Some(affine)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextOverflow {
    #[default]
    Clip,
    Ellipsis,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CustomLayoutEmitContext {
    pub key: u64,
    pub rect: Rect,
    pub state: unbound_widgets::ControlState,
    pub theme: unbound_theme::ThemeKind,
    pub palette: unbound_theme::Palette,
    pub effective_scale: f32,
    pub z_base: u16,
}

impl CustomLayoutEmitContext {
    #[must_use]
    pub const fn palette(&self) -> &unbound_theme::Palette {
        &self.palette
    }

    #[must_use]
    pub fn resolve_token(&self, token: unbound_theme::Token) -> unbound_math::Color {
        self.palette.color(token)
    }
}

pub(crate) type CustomLayoutEmitFn = dyn FnMut(
    &CustomLayoutEmitContext,
    &mut unbound_widgets::TextCtx<'_>,
) -> unbound_widgets::WidgetOutput;

#[derive(Clone)]
pub struct CustomLayoutEmitter(Rc<RefCell<CustomLayoutEmitFn>>);

impl CustomLayoutEmitter {
    pub(crate) fn new(
        emit: impl FnMut(
            &CustomLayoutEmitContext,
            &mut unbound_widgets::TextCtx<'_>,
        ) -> unbound_widgets::WidgetOutput
        + 'static,
    ) -> Self {
        Self(Rc::new(RefCell::new(emit)))
    }

    pub(crate) fn emit(
        &self,
        ctx: &CustomLayoutEmitContext,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> unbound_widgets::WidgetOutput {
        (self.0.borrow_mut())(ctx, text_ctx)
    }
}

impl core::fmt::Debug for CustomLayoutEmitter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("CustomLayoutEmitter(..)")
    }
}

#[derive(Clone, Debug)]
pub struct ScrollScopeBeginSpec {
    pub scroll_key: u64,
    pub content_node: NodeId,
    pub axis: unbound_widgets::ScrollAxis,
    pub scrollbar_visibility: unbound_widgets::ScrollBarVisibility,
    pub scrollbar_style: unbound_widgets::ScrollBarStyle,
    pub persistence: unbound_widgets::ScrollPersistence,
    pub viewport_depth_z: u16,
    pub scrollbar_host_rect: Option<Rect>,
    pub scrollbar_host_node: Option<NodeId>,
    pub overscroll_behavior: unbound_widgets::OverscrollBehavior,
}

#[derive(Clone, Debug)]
pub struct TreeViewSpec {
    pub desc: unbound_widgets::TreeViewDesc,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub content_width: f32,
    pub content_height: f32,
    pub hovered_row: Option<u64>,
    pub rows: Vec<TreeViewRowSnapshot>,
    pub collapsing_rows: Vec<TreeViewCollapsingRowSnapshot>,
    pub skeleton_rows: Vec<TreeViewSkeletonRowSnapshot>,
    pub has_active_subtree_transitions: bool,
    pub subtree_transition_settle_revision: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DagTableRowInput {
    pub index: usize,
    pub layout: unbound_widgets::DagRowLayout,
    pub emphasis: unbound_widgets::RowEmphasis,
    pub cells: Vec<String>,
    pub badges: Vec<unbound_widgets::InlineBadgeItem>,
    pub badge_column: usize,
    pub text_overflow: TextOverflow,
}

impl DagTableRowInput {
    #[must_use]
    pub fn new(index: usize, layout: unbound_widgets::DagRowLayout, cells: Vec<String>) -> Self {
        Self {
            index,
            layout,
            emphasis: unbound_widgets::RowEmphasis::Normal,
            cells,
            badges: Vec::new(),
            badge_column: 0,
            text_overflow: TextOverflow::Ellipsis,
        }
    }

    #[must_use]
    pub const fn with_emphasis(mut self, emphasis: unbound_widgets::RowEmphasis) -> Self {
        self.emphasis = emphasis;
        self
    }

    #[must_use]
    pub fn with_badges(mut self, badges: Vec<unbound_widgets::InlineBadgeItem>) -> Self {
        self.badges = badges;
        self
    }

    #[must_use]
    pub const fn with_badge_column(mut self, column: usize) -> Self {
        self.badge_column = column;
        self
    }

    #[must_use]
    pub const fn with_text_overflow(mut self, overflow: TextOverflow) -> Self {
        self.text_overflow = overflow;
        self
    }
}

#[derive(Clone, Debug)]
pub struct DagTableSpec {
    pub desc: unbound_widgets::DagTableDesc,
    pub state: unbound_widgets::DagTableState,
    pub total_rows: usize,
    pub max_lanes: u16,
    pub rows: Vec<DagTableRowInput>,
    pub font_size: f32,
    pub cell_padding_x: f32,
    pub badge_max_column_ratio: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineBadgeStripSpec {
    pub desc: unbound_widgets::InlineBadgeStripDesc,
    pub font_size: f32,
}

#[derive(Clone, Debug)]
pub struct ColumnHeaderBarSpec {
    pub desc: unbound_widgets::ColumnHeaderBarDesc,
    pub state: unbound_widgets::ColumnHeaderBarState,
}

#[derive(Clone, Debug)]
pub struct ContextMenuSpec {
    pub owner_key: u64,
    pub anchor_key: u64,
    pub session_token: unbound_widgets::SessionToken,
    pub desc: unbound_widgets::MenuDesc,
    pub menu_state: unbound_widgets::MenuState,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteSpec {
    pub desc: unbound_widgets::CommandPaletteDesc,
    pub state: unbound_widgets::CommandPaletteState,
}

#[derive(Clone, Debug)]
pub struct CustomViewportSpec {
    pub viewport_id: unbound_gpu::ViewportId,
    pub size: Vec2,
    pub radius: [f32; 4],
    pub border_width: f32,
    pub border_color: unbound_theme::Token,
    pub tint: unbound_theme::Token,
    pub opacity: f32,
    pub render_scale: f32,
    pub placeholder_color: unbound_theme::Token,
    pub fallback_external_texture: Option<ExternalTextureHandle>,
    pub texture_slot: Option<u32>,
    pub interactive: bool,
    pub suppress_middle_auto_scroll: bool,
    pub consume_wheel: bool,
    pub cursor: unbound_input::CursorKind,
    pub alt: String,
    pub z: u16,
}

pub(crate) fn build_custom_viewport_spec(
    desc: &unbound_widgets::CustomViewportDesc<'_>,
    effective_z: u16,
) -> WidgetSpec {
    WidgetSpec::CustomViewport(Box::new(CustomViewportSpec {
        viewport_id: desc.viewport_id,
        size: desc.size,
        radius: desc.radius,
        border_width: desc.border_width,
        border_color: desc.border_color,
        tint: desc.tint,
        opacity: desc.opacity,
        render_scale: desc.render_scale,
        placeholder_color: desc.placeholder_color,
        fallback_external_texture: desc.fallback_external_texture.map(ExternalTextureHandle),
        texture_slot: desc.texture_slot,
        interactive: desc.interactive,
        suppress_middle_auto_scroll: desc.suppress_middle_auto_scroll,
        consume_wheel: desc.consume_wheel,
        cursor: desc.cursor,
        alt: desc.alt.to_owned(),
        z: effective_z,
    }))
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum WidgetSpec {
    UiWidget(Arc<dyn ErasedUiWidget>),
    Text {
        text: String,
        style: TextStyle,
        color: unbound_theme::Token,
    },
    TextInline {
        text: String,
        style: TextStyle,
        color: unbound_theme::Token,
        overflow: TextOverflow,
    },
    TitleBarSlotShield,
    RichTextLine(unbound_widgets::RichTextLineDesc),
    BoxSurface {
        fill: unbound_abi::FillColor,
        border: unbound_abi::FillColor,
        border_width: f32,
        radii: [f32; 4],
        shadow_blur: f32,
        opacity: f32,
        local_z_offset: u16,
        hit_scrim: bool,
    },
    BoxOutline {
        color: unbound_abi::FillColor,
        width: f32,
        offset: f32,
        radii: [f32; 4],
        opacity: f32,
        local_z_offset: u16,
    },
    GradientSurface(unbound_widgets::GradientSurfaceDesc),
    Checkerboard(unbound_widgets::CheckerboardDesc),
    InteractiveHit {
        local_z_offset: u16,
        cursor: CursorKind,
        receive_ancestor_hover: bool,
        block_ancestor_hover: bool,
        focusable: bool,
        focus_radius: f32,
    },
    CanvasDrawList {
        commands: Vec<Draw2dCommand>,
        bounds_hint: Option<Vec2>,
        clip: bool,
        depth_z: u16,
        pass_layer: unbound_gpu::data::PassLayer,
        chunk_id: [i32; 2],
    },
    CanvasTileLayer {
        tiles: Vec<CanvasTileDraw>,
        clip: bool,
        depth_z: u16,
        pass_layer: unbound_gpu::data::PassLayer,
        chunk_id: [i32; 2],
    },
    ClipScopeBegin {
        radii: [f32; 4],
        kind: unbound_widgets::ClipKind,
    },
    ClipScopeEnd,
    ScrollScopeBegin(Box<ScrollScopeBeginSpec>),
    ScrollScopeEnd,
    VirtualViewportScopeBegin {
        viewport_key: u64,
        config: VirtualViewportConfig,
        viewport_depth_z: u16,
    },
    VirtualViewportScopeEnd,
    MarqueeOverlay {
        marquee_rect: Rect,
    },
    SurfaceChrome(unbound_widgets::SurfaceChrome),
    Progress {
        desc: ProgressDesc,
        state: ProgressState,
    },
    Badge(BadgeDesc),
    Divider(DividerDesc),
    Image(unbound_widgets::ImageDesc),
    ProceduralGrid(unbound_widgets::ProceduralGridDesc),
    ExternalImage(ExternalTextureDesc),
    Gizmo {
        desc: unbound_widgets::GizmoDesc,
        preview: Option<(unbound_canvas::Handle, Rect)>,
        guides: Vec<unbound_canvas::SnapGuide>,
    },
    TransformScopeBegin {
        transform: [f32; 6],
    },
    TransformScopeEnd,
    OpacityScopeBegin {
        opacity: f32,
    },
    OpacityScopeEnd,
    OpaqueSurfaceScopeBegin,
    OpaqueSurfaceScopeEnd,
    RedactionScopeBegin {
        mode: unbound_widgets::RedactionMode,
    },
    RedactionScopeEnd,
    PopupSlideScopeBegin {
        panel_key: u64,
        panel_rect: Rect,
        edge: unbound_anim::SlideEdge,
    },
    PopupSlideScopeEnd,
    LayoutTransitionScopeBegin {
        scope_key: u64,
        config: LayoutTransitionConfig,
    },
    LayoutTransitionScopeEnd {
        scope_key: u64,
    },
    LayoutTransitionItemBegin {
        item_key: u64,
        enter_hint: unbound_anim::LayoutEnterHint,
    },
    LayoutTransitionItemEnd {
        item_key: u64,
    },
    LayoutTransitionSuppress(unbound_widgets::layout_transition::ReorderSuppressionSignal),
    OverlayLayoutTransitionBegin {
        scope_key: u64,
        overlay_key: u64,
        snapshot: Box<unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot>,
        options: OverlayFlipOptions,
    },
    OverlayLayoutTransitionEnd {
        scope_key: u64,
        overlay_key: u64,
    },
    VideoSurface(VideoSurfaceDesc),
    SettingsPreviewCard(unbound_widgets::SettingsPreviewCardDesc),
    TreeView(Box<TreeViewSpec>),
    DagTable(Box<DagTableSpec>),
    InlineBadgeStrip(Box<InlineBadgeStripSpec>),
    ColumnHeaderBar(Box<ColumnHeaderBarSpec>),
    Minimap {
        desc: unbound_widgets::MinimapDesc,
        items: Vec<unbound_widgets::MinimapItem>,
    },
    TooltipShell {
        anchor_key: u64,
        desc: unbound_widgets::TooltipDesc,
        render_content: bool,
    },
    ContextMenu(Box<ContextMenuSpec>),
    CommandPalette(Box<CommandPaletteSpec>),
    FocusScopeBegin(FocusScope),
    FocusScopeEnd,
    RawOutput(Box<WidgetOutput>),
    CustomViewport(Box<CustomViewportSpec>),
    CustomLayoutWidget {
        emitter: CustomLayoutEmitter,
        z_offset: u16,
    },
}

#[must_use]
pub(crate) const fn container_depth_z_offset(z_base: u16, depth: u16) -> u16 {
    layout_pending::ZResolver::container_depth_offset(z_base, depth)
}

#[derive(Clone, Debug)]
pub struct PendingWidget {
    pub key: u64,
    pub node: NodeId,
    pub spec: WidgetSpec,
    pub z_base: u16,
    pub depth_z: u16,
}

pub type TitleBarSlot<'a> = Box<dyn for<'b> FnOnce(&mut ViewBuilder<'b>) + 'a>;

#[derive(Default)]
pub struct TitleBarSlots<'a> {
    pub leading: Option<TitleBarSlot<'a>>,
    pub left: Option<TitleBarSlot<'a>>,
    pub center: Option<TitleBarSlot<'a>>,
    pub center_in_window: Option<TitleBarSlot<'a>>,
    pub actions: Option<TitleBarSlot<'a>>,
}

impl<'a> TitleBarSlots<'a> {
    #[must_use]
    pub fn leading(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.leading = Some(Box::new(f));
        self
    }

    #[must_use]
    pub fn left(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.left = Some(Box::new(f));
        self
    }

    #[must_use]
    pub fn center(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.center = Some(Box::new(f));
        self
    }

    #[must_use]
    pub fn center_in_window(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.center_in_window = Some(Box::new(f));
        self
    }

    #[must_use]
    pub fn actions(mut self, f: impl FnOnce(&mut ViewBuilder<'_>) + 'a) -> Self {
        self.actions = Some(Box::new(f));
        self
    }
}

#[derive(Clone, Debug)]
pub struct ActiveSelectPopup {
    pub select_key: u64,
    pub bounds: Rect,
    pub option_keys: Vec<u64>,
    pub(crate) popup_key: u64,
    pub(crate) popup_node: NodeId,
    pub(crate) owner_key: Option<u64>,
    pub(crate) popup_z: u16,
    pub(crate) required_min_width: f32,
    pub(crate) disabled_options: Vec<usize>,
    pub(crate) disabled_reasons: std::collections::BTreeMap<usize, String>,
}

impl ActiveSelectPopup {
    #[inline]
    pub(crate) fn is_option_disabled(&self, index: usize) -> bool {
        self.disabled_options.contains(&index) || self.disabled_reasons.contains_key(&index)
    }

    #[inline]
    pub(crate) fn option_disabled_reason(&self, index: usize) -> Option<&str> {
        self.disabled_reasons.get(&index).map(String::as_str)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingSelectCommit {
    pub(crate) prev_idx: Option<usize>,
    pub(crate) committed_idx: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectOptionClickOutcome {
    NotHandled,
    Committed,
    BlockedDisabled,
}

#[derive(Clone, Debug)]
pub(crate) struct DisabledSelectOptionWidget(pub(crate) ButtonDesc);

impl unbound_widgets::UiWidget for DisabledSelectOptionWidget {
    type State = unbound_widgets::spinner::SpinnerState;
    const FOCUS_CONTRACT: unbound_widgets::FocusContract =
        unbound_widgets::FocusContract::Decorative;

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &unbound_widgets::WidgetInputEvent,
        _ctx: &unbound_widgets::WidgetReduceCtx,
    ) -> unbound_widgets::WidgetReduceOutcome {
        unbound_widgets::WidgetReduceOutcome::ignored()
    }

    fn intrinsic_size(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        self.0.intrinsic_size(text_ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: unbound_widgets::ControlState,
        state: &Self::State,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> unbound_widgets::WidgetOutput {
        let disabled_control = unbound_widgets::ControlState {
            phase: unbound_widgets::PointerPhase::Idle,
            focused: false,
            focus_visible: false,
            disabled: true,
            selected: control.selected,
        };
        let mut out = self
            .0
            .emit_laid_out(node, rect, disabled_control, state, text_ctx);
        out.hit = Some(
            unbound_input::HitRegion::new(
                node,
                unbound_widgets::button::BUTTON_LAYER,
                u32::from(self.0.z),
                rect,
            )
            .with_shape(unbound_input::Shape::Rounded {
                radii: [self.0.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(unbound_input::CursorKind::Default),
        );
        out.focusable = false;
        out
    }
}

#[derive(Clone, Debug)]
pub struct ActiveAddressBarOverlay {
    pub bar_key: u64,
    pub bar_rect: Rect,
    pub active: bool,
    pub dropdown_rect: Rect,
    pub shortcut_popover: unbound_widgets::NestedHoverPopoverState,
}

#[derive(Clone, Debug)]
pub struct ActiveSearchBoxOverlay {
    pub box_key: u64,
    pub box_rect: Rect,
    pub dropdown_rect: Rect,
    pub shortcut_popover: unbound_widgets::NestedHoverPopoverState,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TooltipTriggerSource {
    Pointer,
    Keyboard,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ManagedTooltipState {
    pub(crate) active_anchor: Option<u64>,
    pub(crate) visible: bool,
    pub(crate) source: Option<TooltipTriggerSource>,
    pub(crate) pending_timer: Option<TimerToken>,
    pub(crate) last_hidden_ms: Option<u64>,
    pub(crate) suppressed_focus_anchor: Option<u64>,
    pub(crate) last_pointer_hover: Option<u64>,
    pub(crate) last_focus_anchor: Option<u64>,
    pub(crate) registered_anchors: FxHashMap<u64, u64>,
}

impl ManagedTooltipState {
    const WARMUP_MS: u64 = unbound_widgets::TOOLTIP_WARMUP_MS as u64;

    pub(crate) fn visible_anchor(&self) -> Option<u64> {
        self.visible.then_some(self.active_anchor).flatten()
    }

    pub(crate) fn in_warmup(&self, now_ms: u64) -> bool {
        if self.visible {
            return true;
        }
        self.last_hidden_ms
            .is_some_and(|t| now_ms >= t && now_ms.saturating_sub(t) <= Self::WARMUP_MS)
    }

    pub(crate) fn cancel_timer(&mut self, timers: &mut TimerQueue) {
        if let Some(token) = self.pending_timer.take() {
            timers.cancel(token);
        }
    }

    pub(crate) fn hide(&mut self, timers: &mut TimerQueue, now_ms: u64) -> bool {
        self.cancel_timer(timers);
        let was_visible = self.visible;
        if was_visible {
            self.last_hidden_ms = Some(now_ms);
        }
        self.visible = false;
        self.active_anchor = None;
        self.source = None;
        was_visible
    }

    pub(crate) fn on_timer(&mut self, token: TimerToken) -> bool {
        if self.pending_timer == Some(token) {
            self.pending_timer = None;
            if self.active_anchor.is_some() {
                self.visible = true;
                return true;
            }
        }
        false
    }
}

pub(crate) fn extract_view_panic_summary(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_owned()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "unknown view panic".to_owned()
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) struct MemoImpureSnapshot {
    pub(crate) declared_overlays_len: usize,
    pub(crate) overlay_pending_ranges_len: usize,
    pub(crate) workspace_pending_ranges_len: usize,
    pub(crate) pending_flyout_placements_len: usize,
    pub(crate) pending_resizable_modals_len: usize,
    pub(crate) avoidance_exclusion_zones_len: usize,
    pub(crate) window_content_overlay_active: Option<u64>,
    pub(crate) title_bar_bindings_len: usize,
    pub(crate) title_bar_binding_seq: u64,
    pub(crate) form_bindings_seq: u64,
    pub(crate) registered_selects_len: usize,
    pub(crate) active_select_popups_len: usize,
    pub(crate) registered_path_pickers_len: usize,
    pub(crate) path_picker_inputs_len: usize,
    pub(crate) managed_path_pickers_len: usize,
    pub(crate) active_settings_expanders_len: usize,
    pub(crate) scroll_areas_len: usize,
    pub(crate) collector_scroll_areas_len: usize,
    pub(crate) collector_primitives_len: usize,
    pub(crate) collector_regions_len: usize,
    pub(crate) collector_backdrops_len: usize,
    pub(crate) extra_atlas_uploads_len: usize,
    pub(crate) ephemeral_nodes_len: usize,
}

#[derive(Debug, Default)]
pub(crate) struct ActiveContentAnimations {
    pub(crate) content_hosts: Vec<u64>,
    pub(crate) loading_scopes: Vec<u64>,
    pub(crate) tabs: Vec<u64>,
    pub(crate) nav_views: Vec<(u64, unbound_widgets::NavigationViewDesc)>,
    pub(crate) collapsible_panes: Vec<u64>,
    pub(crate) drawers: Vec<u64>,
    pub(crate) panel_stacks: Vec<u64>,
    pub(crate) presence_motions: Vec<u64>,
    pub(crate) dynamic_split_panes: Vec<u64>,
    pub(crate) has_continuous: bool,
    pub(crate) loading_discrete_wake: Option<Duration>,
    pub(crate) ready_scroll_keys: Vec<unbound_widgets::PersistKey>,
    pub(crate) collapsible_split_snapshots: Vec<(u64, u64, Rect, u16)>,
    pub(crate) dynamic_split_snapshots: Vec<DynamicSplitSnapshotEntry>,
}

#[derive(Debug)]
pub(crate) struct DynamicSplitSnapshotEntry {
    pub(crate) effective_key: u64,
    pub(crate) container_key: u64,
    pub(crate) container_policy: unbound_anim::GhostPolicy,
    pub(crate) pane_meta: Vec<(u64, unbound_anim::GhostPolicy)>,
    pub(crate) z_base: u16,
}

impl ActiveContentAnimations {
    pub(crate) fn clear(&mut self) {
        self.content_hosts.clear();
        self.loading_scopes.clear();
        self.tabs.clear();
        self.nav_views.clear();
        self.collapsible_panes.clear();
        self.drawers.clear();
        self.panel_stacks.clear();
        self.presence_motions.clear();
        self.dynamic_split_panes.clear();
        self.has_continuous = false;
        self.loading_discrete_wake = None;
        self.ready_scroll_keys.clear();
        self.collapsible_split_snapshots.clear();
        self.dynamic_split_snapshots.clear();
    }

    pub(crate) fn record_discrete_wake_ms(&mut self, ms: u32) {
        let wake = Duration::from_millis(u64::from(ms.max(1)));
        self.loading_discrete_wake = Some(
            self.loading_discrete_wake
                .map_or(wake, |prev| prev.min(wake)),
        );
    }
}

pub struct ViewBuilder<'a> {
    pub(crate) collector: &'a mut SceneCollector,
    pub(crate) prev_frame_snapshot_source: &'a unbound_widgets::SceneSnapshotSource,
    pub(crate) compare_diff_params: &'a mut Vec<unbound_gpu::GpuCompareDiffParams>,
    pub ctx: ViewContext,
    pub(crate) world: &'a mut UiWorld,
    pub(crate) assets: &'a mut AssetHub,
    pub(crate) parent: NodeId,
    pub(crate) pending: &'a mut Vec<PendingWidget>,
    pub(crate) widget_state: Rc<RefCell<WidgetStateStore>>,
    pub(crate) scroll_areas: Rc<RefCell<Vec<unbound_widgets::ScrollableArea>>>,
    pub(crate) active_settings_expanders: Rc<RefCell<Vec<u64>>>,
    pub(crate) active_panel_stacks: Rc<RefCell<Vec<u64>>>,
    pub(crate) animation_demand: Rc<RefCell<AnimationDemandTracker>>,
    pub(crate) active_content_animations: Rc<RefCell<ActiveContentAnimations>>,
    pub(crate) pointer: Vec2,
    pub(crate) i18n: Rc<RefCell<I18nBundle>>,
    pub(crate) node_keys: &'a mut FxHashMap<u64, NodeId>,
    pub(crate) sub_widget_rects: &'a FxHashMap<u64, (Rect, u64)>,
    pub(crate) layout_revision: u64,
    pub(crate) seen_keys: &'a mut FxHashSet<u64>,
    pub(crate) declared_children: &'a mut FxHashMap<NodeId, Vec<NodeId>>,
    pub(crate) ephemeral_nodes: &'a mut Vec<NodeId>,
    pub(crate) scope_shortcut_contexts: &'a mut FxHashMap<ScopeId, String>,
    pub(crate) pointer_target_contexts: &'a mut FxHashMap<u64, PointerTargetContext>,
    pub(crate) title_bar_bindings: &'a mut FxHashMap<u64, TitleBarBinding>,
    pub(crate) title_bar_binding_seq: &'a mut u64,
    pub(crate) title_bar_slot_shields: &'a mut FxHashSet<u64>,
    pub(crate) semantic_intents: &'a mut FxHashMap<u64, SemanticIntent>,
    pub(crate) semantic_regions: &'a mut Vec<(Option<NodeId>, SemanticRegion)>,
    pub(crate) frame_text_arena: &'a mut text_copy_fallback::FrameTextArena,
    pub(crate) event_sender: Option<AppEventSender>,
    pub(crate) depth: u16,
    pub(crate) z_base: u16,
    pub(crate) key_scope: KeyScope,
    pub(crate) key_scope_stack: Vec<key_scope::KeyScopeFrame>,
    pub(crate) root_key_seq: u64,
    pub(crate) owner_scope_stack: Vec<u64>,
    pub(crate) transition_scope: TransitionScopeContext,
    pub(crate) form_bindings: &'a mut FormBindingStore,
    pub(crate) bound_action_keys: &'a mut FxHashSet<u64>,
    pub(crate) registered_selects: &'a mut Vec<(u64, unbound_widgets::SelectDesc)>,
    pub(crate) active_select_popups: &'a mut Vec<ActiveSelectPopup>,
    pub(crate) registered_path_pickers: &'a mut Vec<u64>,
    pub(crate) registered_path_pickers_meta:
        &'a mut Vec<crate::path_picker_drop::RegisteredPathPickerMeta>,
    pub(crate) path_picker_inputs: &'a mut FxHashMap<u64, u64>,
    pub(crate) managed_path_pickers:
        &'a mut FxHashMap<u64, crate::path_picker_dialog::ManagedPathPickerBinding>,
    pub(crate) path_picker_descs: &'a mut FxHashMap<u64, unbound_widgets::PathPickerDesc>,
    pub(crate) path_completion_cache: &'a FxHashMap<u64, (u64, String, Vec<String>)>,
    pub(crate) path_picker_persisted_history:
        &'a std::collections::BTreeMap<unbound_widgets::PersistKey, Vec<String>>,
    pub(crate) global_drag_state: &'a GlobalDragState,
    pub(crate) blocked_path_picker_roots: &'a [u64],
    pub(crate) overlays: &'a mut OverlayManager,
    pub(crate) focus: &'a mut FocusManager,
    pub(crate) declared_overlays: &'a mut FxHashSet<u64>,
    pub(crate) overlay_pending_ranges: &'a mut Vec<(u64, NodeId, usize, usize)>,
    pub(crate) pending_flyout_placements: &'a mut Vec<crate::flyout::PendingFlyoutPlacement>,
    pub(crate) avoidance_exclusion_zones: &'a mut Vec<crate::flyout::FrameExclusionZoneDecl>,
    pub(crate) window_content_overlay: &'a mut WindowContentOverlayState,
    pub(crate) workspace_pending_ranges: &'a mut Vec<(usize, usize)>,
    pub(crate) in_tooltip_overlay: bool,
    pub(crate) overlay_primary_cta_scope: Option<(u64, bool)>,
    pub(crate) in_settings_trailing_slot: bool,
    pub(crate) managed_tooltip_anchors: &'a mut FxHashMap<u64, u64>,
    pub(crate) active_managed_tooltip_anchor: Option<u64>,
    pub(crate) text_engine: &'a mut unbound_text::TextEngine,
    pub(crate) glyph_cache: &'a mut unbound_text::GlyphCache,
    pub(crate) icon_atlas: &'a mut unbound_icons::IconAtlas,
    pub(crate) icon_motions: &'a mut crate::icon_motion::IconMotionController,
    pub(crate) atlas_clock: u64,
    pub(crate) canvas_camera_override: Option<Option<CanvasCamera2D>>,
    pub(crate) devtools_top_inset_hint: Option<f32>,
    pub(crate) extra_atlas_uploads: &'a mut Vec<AtlasUpload>,
    pub(crate) memo_cache: &'a mut ViewMemoCache,
    pub(crate) popup_resize_session: &'a PopupResizeSession,
    pub(crate) pending_resizable_modals: &'a mut Vec<dialogs::PendingResizableModal>,
    pub(crate) opaque_surface_depth: u32,
    pub(crate) app_ctx: &'a AppContext,
}

impl<'a> ViewBuilder<'a> {
    #[must_use]
    pub fn locale(&self) -> Locale {
        self.ctx.locale
    }

    #[track_caller]
    pub fn column(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        self.container(key, RawNodeDesc::container().column().gap(8.0), build)
    }

    #[track_caller]
    pub fn row(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        self.container(key, RawNodeDesc::container().row().gap(8.0), build)
    }

    #[track_caller]
    #[inline]
    pub fn container(
        &mut self,
        key: u64,
        desc: RawNodeDesc,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let caller = core::panic::Location::caller();
        let mut build = Some(build);
        self.container_dyn(key, desc, caller, &mut |ui| {
            if let Some(f) = build.take() {
                f(ui);
            }
        })
    }

    #[track_caller]
    pub fn add<W: unbound_widgets::UiWidget + 'static>(&mut self, key: u64, widget: W) -> NodeId {
        let mut desc = RawNodeDesc::container();
        desc.flex_shrink = 0.0;
        self.add_with_layout(key, desc, widget)
    }

    #[track_caller]
    pub fn add_with_layout<W: unbound_widgets::UiWidget + 'static>(
        &mut self,
        key: u64,
        mut desc: RawNodeDesc,
        mut widget: W,
    ) -> NodeId {
        desc.key = key;
        let has_external_explicit_width =
            desc.width.unit != unbound_abi::DimUnit::Auto as u8 || desc.flex_grow > 0.0;
        if self.in_settings_trailing_slot && !has_external_explicit_width {
            apply_settings_trailing_slot_width(&mut widget as &mut dyn Any, &mut desc);
        }
        let effective_zoom =
            apply_global_font_scale_to_widget(&mut widget as &mut dyn Any, self.ctx.font_scale());
        if let Some(alert_desc) = (&widget as &dyn Any).downcast_ref::<unbound_widgets::AlertDesc>()
            && alert_desc.rect.height() <= 0.0
            && desc.height.unit == unbound_abi::DimUnit::Auto as u8
        {
            desc = desc.flags(NodeFlags::WRAP);
            if desc.width.unit != unbound_abi::DimUnit::Px as u8 {
                desc.min_width = Dim::px(0.0);
            }
        }
        let (effective_key, node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        if let Some(btn) =
            (&mut widget as &mut dyn Any).downcast_mut::<unbound_widgets::ButtonDesc>()
            && matches!(btn.variant, unbound_widgets::ButtonVariant::Primary)
            && let Some((overlay_key, primary_seen)) = self.overlay_primary_cta_scope.as_mut()
        {
            if *primary_seen {
                tracing::debug!(
                    overlay_key = *overlay_key,
                    action_key = effective_key,
                    "demoted extra Primary CTA in overlay subtree to Secondary to enforce single-primary-CTA contract"
                );
                btn.variant = unbound_widgets::ButtonVariant::Secondary;
            } else {
                *primary_seen = true;
            }
        }
        if let Some(zoom) = effective_zoom {
            self.world
                .set_measure_fingerprint(node, compute_zoom_measure_fingerprint(zoom));
        } else if let Some(alert_desc) =
            (&widget as &dyn Any).downcast_ref::<unbound_widgets::AlertDesc>()
        {
            self.world
                .set_measure_fingerprint(node, compute_alert_measure_fingerprint(alert_desc));
            self.world.set_text(node, alert_desc.copy_text());
        }
        if let Some(select_desc) =
            (&widget as &dyn Any).downcast_ref::<unbound_widgets::SelectDesc>()
        {
            self.registered_selects
                .push((effective_key, select_desc.clone()));
        }
        let outline_z_base = self.resolved_node_z_base(&desc);
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::UiWidget(Arc::new(widget)),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        self.emit_node_outline_if_visible(effective_key, node, &desc, outline_z_base);
        node
    }

    #[track_caller]
    pub fn button(&mut self, key: u64, desc: ButtonDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn checkbox(&mut self, key: u64, desc: CheckboxDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn switch(&mut self, key: u64, desc: SwitchDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn slider(&mut self, key: u64, desc: SliderDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn badge(&mut self, key: u64, desc: BadgeDesc) -> NodeId {
        let mut node_desc = RawNodeDesc::container().flags(NodeFlags::POINTER_THROUGH);
        node_desc.flex_shrink = 0.0;
        self.add_with_layout(key, node_desc, desc)
    }

    #[track_caller]
    pub fn divider(&mut self, key: u64, desc: DividerDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn alert(&mut self, key: u64, desc: AlertDesc) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        } else {
            node_desc = node_desc.width(Dim::percent(100.0));
            node_desc.min_width = Dim::px(0.0);
        }
        if desc.rect.height() > 0.0 {
            node_desc = node_desc.height(Dim::px(desc.rect.height()));
        } else {
            node_desc = node_desc.flags(NodeFlags::WRAP);
        }
        node_desc.flex_shrink = 0.0;
        self.add_with_layout(key, node_desc, desc)
    }

    #[track_caller]
    pub fn progress(&mut self, key: u64, desc: ProgressDesc) -> NodeId {
        self.add(key, desc)
    }

    pub fn spacer(&mut self, key: u64) -> NodeId {
        let mut desc = RawNodeDesc::container();
        desc.flex_grow = 1.0;
        let node = self
            .reconcile_node(key, desc, core::panic::Location::caller())
            .1;
        self.world
            .set_debug_meta_if_absent(node, NodeDebugMeta::new("Spacer").with_role_name("Spacer"));
        node
    }

    #[track_caller]
    pub fn text(&mut self, key: u64, text: impl Into<String>, style: TextStyle) -> NodeId {
        let text = text.into();
        let is_long_paragraph = text.len() > 64 || text.contains('\n');
        let mut desc = RawNodeDesc::container().key(key);
        if is_long_paragraph {
            desc = desc.width(Dim::percent(100.0)).flags(NodeFlags::WRAP);
        } else {
            desc.flex_shrink = 0.0;
        }
        let (effective_key, node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        self.world.set_text(node, text.clone());
        let fp = compute_text_measure_fingerprint(&style, is_long_paragraph, self.ctx.font_scale());
        self.world.set_measure_fingerprint(node, fp);
        if is_long_paragraph {
            self.pending.push(PendingWidget {
                key: effective_key,
                node,
                spec: WidgetSpec::Text {
                    text,
                    style,
                    color: unbound_theme::Token::TEXT_PRIMARY,
                },
                z_base: self.z_base,
                depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
            });
        } else {
            self.pending.push(PendingWidget {
                key: effective_key,
                node,
                spec: WidgetSpec::TextInline {
                    text,
                    style,
                    color: unbound_theme::Token::TEXT_PRIMARY,
                    overflow: TextOverflow::Clip,
                },
                z_base: self.z_base,
                depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
            });
        }
        node
    }
}
