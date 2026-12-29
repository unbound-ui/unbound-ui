use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

static IDLE_MEMORY_RECLAIM_HOOK: RwLock<Option<fn()>> = RwLock::new(None);

pub fn set_idle_memory_reclaim_hook(hook: Option<fn()>) {
    let mut slot = IDLE_MEMORY_RECLAIM_HOOK
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = hook;
}

pub fn trigger_idle_memory_reclaim() {
    let hook = *IDLE_MEMORY_RECLAIM_HOOK
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(reclaim) = hook {
        reclaim();
    }
}

use rustc_hash::FxHashMap;
use unbound_asset::{AssetId, AtlasPageId};
use unbound_gpu::atlas::AtlasSet;
use unbound_gpu::data::PassLayer;
use unbound_gpu::debug::{is_device_lost, recover_with};
use unbound_gpu::device::{Gpu, detect_rtss_vulkan_layer_loaded};
use unbound_gpu::surface::{AcquireOutcome, Surface, Swapchain};
use unbound_gpu::swapchain::{CompositeAlphaMode, PresentConfig};
use unbound_gpu::{Camera, Renderer, SceneUpload};
use unbound_math::{Rect, Vec2};
use unbound_platform::backend::{Flow, PlatformApp, PlatformWindow};
use unbound_platform::win32_frame::{FrameHitMetrics, WindowBackdropMaterial};
use unbound_platform::window::{
    ButtonState, ImeEvent, Modifiers, MouseButton, PlatformError, PlatformEvent, PlatformState,
    ScreenRect, SurfaceAlpha, SystemSessionEvent, WindowConfig, WindowPosition,
};
use unbound_platform::{
    ExternalDragFeedback, FloatingLiveSync, InboundDragEvent, NativeWindow, OutboundDragRequest,
    OutboundFileDragOutcome, PlatformDragPayload, PopupHostRegistry, PopupWindowConfig, WindowId,
    WindowLaunchToken, begin_outbound_drag, screen_physical_to_client_logical,
};
use unbound_theme::ThemeSet;
use unbound_widgets::ContextKey;
use unbound_widgets::context_menu::ContextMenuState;

use crate::appearance::WindowAppearance;
#[cfg(feature = "control-plane")]
use crate::control_plane::{
    ControlBridgeHandle, ControlPlaneConfig, ControlPlaneGateway, ExtensionCallback, WindowSummary,
};
use crate::theme_driver::{ThemeTransitionDriver, make_theme_snapshot_key};
use crate::tray_menu_host::{TrayCustomMenuHost, TrayCustomMenuPresentResult, TrayMenuRenderFrame};
use crate::window_host_core::{
    ExternalGpuSlotMap, VulkanWaitStrategy, WindowAppearanceHost, WindowGpuOpsContext,
    WindowHostDriver, WindowThrottleLifecycle, dispatch_platform_key_input,
    drive_accessibility_action, drive_accessibility_update_for_window, drive_attach_waker,
    drive_event, drive_frame, drive_next_wake, drive_take_pending_floating_syncs,
    drive_take_popup_close_requests, drive_take_popup_sync_requests,
    drive_take_window_close_requests, drive_take_window_request, register_all_viewport_passes,
    register_viewport_pass_factory, resolve_composite_alpha, resolve_frame_anim_dt,
    resolve_initial_backdrop_extension, sync_os_scale, translate_modifiers,
    translate_pointer_button, translate_tray_context_key, window_instance_extensions,
};
use crate::{
    AppRuntime, Application, Bc7GpuOp, DirtyFlags, ExternalTextureOp, ImeUpdate,
    ManagedExternalTextureOp, TileAtlasOp, VideoSurfaceOp,
};
use unbound_theme::ThemeKind;

type FrameHook<A> = Box<dyn FnMut(&mut AppRuntime<A>) + Send>;

pub type ViewportPassFactory =
    Box<dyn Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync>;

#[cfg(feature = "control-plane")]
pub(crate) struct RendererControlHooks<'a> {
    pub(crate) renderer: &'a mut Option<Renderer>,
    pub(crate) swapchain_meta: unbound_gpu::vram_inventory::SwapchainVramMeta,
    #[cfg(feature = "offscreen")]
    pub(crate) scene_generation: &'a mut u64,
    #[cfg(feature = "offscreen")]
    pub(crate) fallback_size: (u32, u32),
    #[cfg(feature = "offscreen")]
    pub(crate) clear_alpha: f32,
}

#[cfg(feature = "control-plane")]
impl<A: Application> crate::control_plane::ScopedHostHooks<A> for RendererControlHooks<'_> {
    fn capture_screenshot(
        &mut self,
        rt: &mut AppRuntime<A>,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        #[cfg(feature = "offscreen")]
        {
            let Some(renderer) = self.renderer.as_mut() else {
                return Err("offscreen screenshot renderer is not initialized".to_owned());
            };
            capture_runtime_offscreen_rgba(
                rt,
                renderer,
                self.scene_generation,
                self.fallback_size,
                self.clear_alpha,
            )
        }
        #[cfg(not(feature = "offscreen"))]
        {
            let _ = rt;
            Err("screenshot readback is not available on this window".to_owned())
        }
    }

    fn collect_vram_inventory(
        &mut self,
        rt: &mut AppRuntime<A>,
    ) -> Option<unbound_gpu::GpuVramInventorySnapshot> {
        self.renderer
            .as_ref()
            .map(|renderer| rt.collect_vram_inventory_l1(renderer, self.swapchain_meta))
    }

    fn has_live_gpu_renderer(&self) -> bool {
        self.renderer.is_some()
    }

    fn query_pixel_history(
        &mut self,
        capture: &unbound_gpu::capture::FrameCaptureResult,
        scene_x: u32,
        scene_y: u32,
        node_spans: &[unbound_gpu::NodePrimitiveSpan],
        custom_viewports: &[unbound_gpu::CustomViewportPlacement],
    ) -> Option<Result<Vec<unbound_gpu::capture::PixelHistoryEntry>, String>> {
        let renderer = self.renderer.as_mut()?;
        let query = unbound_gpu::PixelHistoryQuery {
            x: scene_x,
            y: scene_y,
            node_spans: node_spans.to_vec(),
            custom_viewports: custom_viewports.to_vec(),
        };
        Some(
            renderer
                .query_pixel_history(capture, &query)
                .map(|res| res.entries)
                .map_err(|err| err.to_string()),
        )
    }

    fn readback_captured_rt(
        &mut self,
        capture: &unbound_gpu::capture::FrameCaptureResult,
        snapshot_index: usize,
    ) -> Option<Result<crate::control_plane::ReadbackPixels, String>> {
        let renderer = self.renderer.as_ref()?;
        let tex = capture.rt_textures.get(snapshot_index)?;
        let width = tex.meta.width;
        let height = tex.meta.height;
        if tex.meta.is_depth {
            Some(
                tex.readback_depth_f32(&renderer.gpu)
                    .map(|depths| crate::control_plane::ReadbackPixels::DepthF32 {
                        width,
                        height,
                        depths,
                    })
                    .map_err(|err| err.to_string()),
            )
        } else {
            let is_bgra = matches!(
                tex.meta.format,
                unbound_gpu::vk::Format::B8G8R8A8_SRGB | unbound_gpu::vk::Format::B8G8R8A8_UNORM
            );
            Some(
                tex.readback_color_bytes(&renderer.gpu)
                    .map(|mut bytes| {
                        if is_bgra {
                            for px in bytes.chunks_exact_mut(4) {
                                px.swap(0, 2);
                            }
                        }
                        crate::control_plane::ReadbackPixels::Rgba8 {
                            width,
                            height,
                            rgba: bytes,
                        }
                    })
                    .map_err(|err| err.to_string()),
            )
        }
    }

    fn set_live_diagnostic_mode(&mut self, mode: unbound_gpu::capture::DiagnosticViewMode) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_live_diagnostic_mode(mode);
        }
    }
}

#[cfg(all(feature = "control-plane", feature = "offscreen"))]
pub(crate) fn capture_runtime_offscreen_rgba<A: Application>(
    runtime: &mut AppRuntime<A>,
    renderer: &mut Renderer,
    scene_generation: &mut u64,
    fallback_size: (u32, u32),
    clear_alpha: f32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let phys = runtime.context().physical_viewport();
    let (phys_w, phys_h) = (
        phys.x.round().max(0.0) as u32,
        phys.y.round().max(0.0) as u32,
    );
    let (w, h) = if phys_w > 0 && phys_h > 0 {
        (phys_w, phys_h)
    } else if fallback_size.0 > 0 && fallback_size.1 > 0 {
        let os_scale = runtime.context().os_scale.max(0.25);
        runtime.sync_physical_viewport(
            Vec2::new(fallback_size.0 as f32, fallback_size.1 as f32),
            os_scale,
        );
        fallback_size
    } else {
        let os_scale = runtime.context().os_scale.max(0.25);
        runtime.sync_physical_viewport(Vec2::new(1280.0, 720.0), os_scale);
        (1280, 720)
    };
    let effective_scale = runtime.context().effective_scale().max(0.25);
    let report = runtime.frame(0.0);
    if let Some(atlases) = renderer
        .atlases()
        .filter(|_| !report.atlas_uploads.is_empty())
    {
        atlases
            .upload_batch(&renderer.gpu, &report.atlas_uploads)
            .map_err(|e| format!("offscreen atlas upload failed: {e:?}"))?;
    }
    renderer
        .resize(w, h)
        .map_err(|e| format!("offscreen renderer resize failed: {e:?}"))?;
    *scene_generation = scene_generation.wrapping_add(1).max(1);
    let camera = Camera::ui((w as f32, h as f32), effective_scale);
    let active_theme = runtime.context().theme;
    let active_palette = runtime.active_palette();
    let theme_lut = unbound_theme::ThemeLut::from_palette(&active_palette);
    let _ = renderer.write_theme_lut(&theme_lut);
    if clear_alpha >= 0.999 {
        renderer.clear_opaque_theme_lut();
    }
    let backdrops = crate::collect_backdrops_for_theme(
        &report.backdrops,
        effective_scale,
        active_theme,
        &active_palette,
        true,
    );
    let canvas_camera = runtime.resolved_canvas_gpu_camera();
    let scene_data = runtime.scene();
    let scene = crate::scene_upload_with_canvas_camera(
        scene_data,
        &backdrops,
        camera,
        canvas_camera,
        *scene_generation,
        &[],
        true,
    );
    crate::sync_scene_inspector_params(renderer, scene_data);
    runtime.sync_renderer_compare_diff_params(renderer);
    runtime.sync_renderer_exploded_view(renderer);
    renderer.set_clear_alpha(clear_alpha);
    renderer
        .render(&scene)
        .map_err(|e| format!("offscreen render failed: {e:?}"))?;
    let mut rgba = renderer
        .read_pixels()
        .map_err(|e| format!("offscreen read_pixels failed: {e:?}"))?;
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Ok((w, h, rgba))
}

fn scale_logical_rect_to_physical_ime_area(
    rect: unbound_math::Rect,
    scale: f32,
) -> Option<(i32, i32, u32, u32)> {
    if !scale.is_finite()
        || scale <= 0.0
        || !rect.origin.x.is_finite()
        || !rect.origin.y.is_finite()
        || !rect.size.x.is_finite()
        || !rect.size.y.is_finite()
    {
        return None;
    }
    let scaled_x = (f64::from(rect.origin.x) * f64::from(scale)).round();
    let scaled_y = (f64::from(rect.origin.y) * f64::from(scale)).round();
    let scaled_w = (f64::from(rect.size.x.max(0.0)) * f64::from(scale)).round();
    let scaled_h = (f64::from(rect.size.y.max(0.0)) * f64::from(scale)).round();
    if !scaled_x.is_finite()
        || !scaled_y.is_finite()
        || !scaled_w.is_finite()
        || !scaled_h.is_finite()
    {
        return None;
    }
    let x = scaled_x.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let y = scaled_y.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let width = (scaled_w.clamp(0.0, f64::from(u32::MAX)) as u32).max(1);
    let height = (scaled_h.clamp(0.0, f64::from(u32::MAX)) as u32).max(1);
    Some((x, y, width, height))
}

pub(crate) fn focused_ime_cursor_area<A: Application>(
    runtime: &AppRuntime<A>,
) -> Option<(i32, i32, u32, u32)> {
    if !runtime.context().is_ime_allowed() {
        return None;
    }
    let rect = match runtime.context().text_input_mode() {
        unbound_input::TextInputMode::Active {
            cursor_area: Some(area),
            ..
        } => unbound_math::Rect::new(area[0], area[1], area[2], area[3]),
        _ => {
            let focused_key = runtime.context().focused_raw()?;
            runtime
                .widget_rect(focused_key)
                .or_else(|| runtime.devtools_docked_focused_rect())?
        }
    };
    scale_logical_rect_to_physical_ime_area(rect, runtime.ctx.effective_scale())
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImeCursorSyncState {
    last_area: Option<(i32, i32, u32, u32)>,
}

impl ImeCursorSyncState {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self { last_area: None }
    }

    pub(crate) fn record_explicit(&mut self, area: (i32, i32, u32, u32)) {
        self.last_area = Some(area);
    }

    pub(crate) fn resolve_auto_update(
        &mut self,
        computed: Option<(i32, i32, u32, u32)>,
        explicit_override_this_frame: bool,
    ) -> Option<(i32, i32, u32, u32)> {
        if explicit_override_this_frame {
            self.last_area = computed;
            return None;
        }
        if computed == self.last_area {
            return None;
        }
        self.last_area = computed;
        computed
    }
}

pub(crate) struct TrayMenuWindowSurface {
    surface: Surface,
    swapchain: Swapchain,
    renderer: Renderer,
    atlases: Arc<AtlasSet>,
    glyph_cache: unbound_text::GlyphCache,
    icon_atlas: unbound_icons::IconAtlas,
    atlas_clock: u64,
    scene_generation: u64,
    pub(crate) pointer: Vec2,
    pub(crate) swapchain_dirty: bool,
}

impl TrayMenuWindowSurface {
    pub(crate) fn new(gpu: Arc<Gpu>, window: &NativeWindow) -> Result<Self, String> {
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        if gpu.is_software_rasterizer() {
            window.set_dwm_frame_extension_disabled(true);
        }
        let surface = window
            .create_vulkan_surface(&gpu)
            .map_err(|err| format!("tray menu surface creation failed: {err:?}"))?;
        let composite_alpha = resolve_composite_alpha(SurfaceAlpha::PreMultiplied, &surface, &gpu);
        let present = PresentConfig::from_sync_mode(
            &gpu.enabled_device_extensions,
            unbound_gpu::PresentSyncMode::Auto,
        )
        .with_composite_alpha(composite_alpha);
        let swapchain = match Swapchain::new(&gpu, &surface, width, height, &present) {
            Ok(sc) => sc,
            Err(err) => {
                surface.destroy(&gpu);
                return Err(format!("tray menu swapchain creation failed: {err:?}"));
            }
        };
        let mut renderer = match Renderer::new_shared(Arc::clone(&gpu), width, height) {
            Ok(r) => r,
            Err(err) => {
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                return Err(format!("tray menu renderer creation failed: {err:?}"));
            }
        };
        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(err) => {
                swapchain.destroy(&renderer.gpu);
                surface.destroy(&renderer.gpu);
                renderer.destroy();
                return Err(format!("tray menu atlas creation failed: {err:?}"));
            }
        };
        if let Err(err) = renderer.install_atlases(Arc::clone(&atlases)) {
            atlases.free();
            swapchain.destroy(&renderer.gpu);
            surface.destroy(&renderer.gpu);
            renderer.destroy();
            return Err(format!("tray menu atlas install failed: {err:?}"));
        }
        Ok(Self {
            surface,
            swapchain,
            renderer,
            atlases,
            glyph_cache: unbound_text::GlyphCache::new(),
            icon_atlas: unbound_icons::IconAtlas::new(),
            atlas_clock: 0,
            scene_generation: 0,
            pointer: Vec2::ZERO,
            swapchain_dirty: false,
        })
    }

    pub(crate) fn caches_and_clock_mut(
        &mut self,
    ) -> (
        &mut unbound_text::GlyphCache,
        &mut unbound_icons::IconAtlas,
        u64,
    ) {
        self.atlas_clock = self.atlas_clock.wrapping_add(1);
        (
            &mut self.glyph_cache,
            &mut self.icon_atlas,
            self.atlas_clock,
        )
    }

    pub(crate) fn render_frame(
        &mut self,
        frame: &TrayMenuRenderFrame,
        theme_lut: &unbound_theme::ThemeLut,
        target_rect: ScreenRect,
    ) -> Result<(), String> {
        let target_w = target_rect.width.max(1);
        let target_h = target_rect.height.max(1);
        if self.swapchain_dirty || self.swapchain.extent() != (target_w, target_h) {
            let composite_alpha = resolve_composite_alpha(
                SurfaceAlpha::PreMultiplied,
                &self.surface,
                &self.renderer.gpu,
            );
            let present = PresentConfig::from_sync_mode(
                &self.renderer.gpu.enabled_device_extensions,
                unbound_gpu::PresentSyncMode::Auto,
            )
            .with_composite_alpha(composite_alpha);
            self.swapchain
                .recreate(
                    &self.renderer.gpu,
                    &self.surface,
                    target_w,
                    target_h,
                    &present,
                )
                .map_err(|err| format!("tray menu swapchain recreate failed: {err:?}"))?;
            let (actual_w, actual_h) = self.swapchain.extent();
            let _ = self.renderer.ensure_depth_size(actual_w, actual_h);
            self.swapchain_dirty = false;
        }

        let _ = self.renderer.write_theme_lut(theme_lut);
        if !frame.atlas_uploads.is_empty() {
            self.atlases
                .upload_batch(&self.renderer.gpu, &frame.atlas_uploads)
                .map_err(|err| format!("tray menu atlas upload failed: {err:?}"))?;
        }
        self.renderer
            .wait_for_previous_frame()
            .map_err(|err| format!("tray menu wait_for_previous_frame failed: {err:?}"))?;

        match self.swapchain.acquire_outcome(500_000_000) {
            Ok(AcquireOutcome::Ready { image, suboptimal }) => {
                if suboptimal {
                    self.swapchain_dirty = true;
                }
                self.scene_generation = self.scene_generation.wrapping_add(1).max(1);
                let (actual_w, actual_h) = self.swapchain.extent();
                let camera = Camera::ui((actual_w as f32, actual_h as f32), frame.scale_factor);
                let scene = SceneUpload {
                    primitives: &frame.primitives,
                    transforms: &[],
                    clips: &[],
                    payloads: &frame.payloads,
                    generation: self.scene_generation,
                    camera,
                    key_prefix: (PassLayer::Ui as u64) << 56,
                    dirty_ranges: &[],
                    aux_changed: true,
                    backdrops: &[],
                    canvas_camera: None,
                    canvas_primitive_count: 0,
                };
                self.renderer.clear_inspector_params();
                self.renderer.clear_compare_diff_params();
                self.renderer.set_clear_alpha(0.0);
                let present_damage = match self.renderer.render_into_swapchain_ring(
                    &scene,
                    &mut self.swapchain,
                    &image,
                    None,
                ) {
                    Ok((_, dmg)) => dmg,
                    Err(err) => {
                        self.swapchain_dirty = true;
                        return Err(format!("tray menu render failed: {err:?}"));
                    }
                };
                match self.swapchain.present_outcome_with_damage(
                    &self.renderer.gpu,
                    image.index,
                    image.render_finished,
                    present_damage,
                ) {
                    Ok(unbound_gpu::surface::PresentOutcome::Optimal) => Ok(()),
                    Ok(unbound_gpu::surface::PresentOutcome::Recreate) => {
                        self.swapchain_dirty = true;
                        Ok(())
                    }
                    Err(err) => {
                        self.swapchain_dirty = true;
                        Err(format!("tray menu present failed: {err:?}"))
                    }
                }
            }
            Ok(AcquireOutcome::OutOfDate) => {
                self.swapchain_dirty = true;
                Err("tray menu swapchain out of date".to_owned())
            }
            Err(err) => Err(format!("tray menu acquire failed: {err:?}")),
        }
    }

    pub(crate) fn destroy(self) {
        self.renderer.gpu.wait_idle();
        self.swapchain.destroy(&self.renderer.gpu);
        self.surface.destroy(&self.renderer.gpu);
        self.atlases.free();
        self.renderer.destroy();
    }
}

const TITLE_BAR_CAPTION_WIDTH: f32 = 46.0;
const TITLE_BAR_MIN_DRAG_WIDTH: f32 = 48.0;
const TITLE_BAR_LEFT_PADDING: f32 = 12.0;
const TITLE_BAR_ICON_SIZE: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBarConfig {
    pub enabled: bool,
    pub height: f32,
    pub show_icon: bool,
    pub show_minimize: bool,
    pub show_maximize: bool,
    pub show_close: bool,
}

impl Default for TitleBarConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TitleBarConfig {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: true,
            height: 32.0,
            show_icon: true,
            show_minimize: true,
            show_maximize: true,
            show_close: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBarRegions {
    pub bar: Rect,
    pub drag: Rect,
    pub icon: Option<Rect>,
    pub min_btn: Rect,
    pub max_btn: Rect,
    pub close_btn: Rect,
}

impl TitleBarRegions {
    #[must_use]
    pub fn compute_for_config(width: f32, config: &TitleBarConfig, splash_showing: bool) -> Self {
        Self::compute_with_buttons(
            width,
            config.height,
            config.show_icon && !splash_showing,
            config.show_minimize,
            config.show_maximize,
            config.show_close,
        )
    }

    #[must_use]
    pub fn compute_with_buttons(
        width: f32,
        height: f32,
        show_icon: bool,
        show_minimize: bool,
        show_maximize: bool,
        show_close: bool,
    ) -> Self {
        let w = width.max(0.0);
        let h = height.max(24.0);
        let bar = Rect::new(0.0, 0.0, w, h);

        let btn_w = TITLE_BAR_CAPTION_WIDTH;
        let mut cursor_x = w;
        let close_btn = if show_close {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };
        let max_btn = if show_maximize {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };
        let min_btn = if show_minimize {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };

        let caption_total = (w - cursor_x).max(0.0);
        let drag_w = (w - caption_total)
            .max(TITLE_BAR_MIN_DRAG_WIDTH.min(w))
            .min(w);
        let drag = Rect::new(0.0, 0.0, drag_w, h);

        let icon = if show_icon && drag_w >= TITLE_BAR_LEFT_PADDING + TITLE_BAR_ICON_SIZE + 8.0 {
            Some(Rect::new(
                TITLE_BAR_LEFT_PADDING,
                ((h - TITLE_BAR_ICON_SIZE) * 0.5).max(0.0),
                TITLE_BAR_ICON_SIZE,
                TITLE_BAR_ICON_SIZE,
            ))
        } else {
            None
        };

        Self {
            bar,
            drag,
            icon,
            min_btn,
            max_btn,
            close_btn,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBarHit {
    Minimize,
    ToggleMaximize,
    Close,
    Drag,
}

impl TitleBarHit {
    #[must_use]
    pub const fn is_caption_button(self) -> bool {
        matches!(self, Self::Minimize | Self::ToggleMaximize | Self::Close)
    }
}

fn rect_contains(r: Rect, x: f32, y: f32) -> bool {
    r.size.x > 0.0
        && r.size.y > 0.0
        && x >= r.origin.x
        && x < r.origin.x + r.size.x
        && y >= r.origin.y
        && y < r.origin.y + r.size.y
}

#[must_use]
pub fn hit_test_title_bar(regions: TitleBarRegions, x: f32, y: f32) -> Option<TitleBarHit> {
    if !rect_contains(regions.bar, x, y) {
        return None;
    }
    if rect_contains(regions.close_btn, x, y) {
        Some(TitleBarHit::Close)
    } else if rect_contains(regions.max_btn, x, y) {
        Some(TitleBarHit::ToggleMaximize)
    } else if rect_contains(regions.min_btn, x, y) {
        Some(TitleBarHit::Minimize)
    } else {
        Some(TitleBarHit::Drag)
    }
}

pub struct WindowedRunner<A: Application> {
    runtime: AppRuntime<A>,
    renderer: Option<Renderer>,
    surface: Option<Surface>,
    swapchain: Option<Swapchain>,
    dcomp_controller: Option<Arc<unbound_gpu::Win32DCompVisualController>>,
    win32_dcomp_window_enabled: bool,
    atlases: Option<Arc<AtlasSet>>,
    pointer: Vec2,
    modifiers: Modifiers,
    last_frame: Instant,
    last_clock_sync: Instant,
    swapchain_dirty: bool,
    committed_request: (u32, u32),
    app_icon: Option<crate::icon::AppIcon>,
    applied_icon_dark: Option<bool>,
    surface_alpha: SurfaceAlpha,
    scene_generation: u64,
    frame_dropped: bool,
    os_scale: f32,
    frame_metrics: Option<Arc<FrameHitMetrics>>,
    theme_driver: ThemeTransitionDriver,
    on_hwnd_created: Option<Box<dyn FnMut(isize) + Send>>,
    on_frame: Option<FrameHook<A>>,
    on_before_render_context: Option<SingleWindowBeforeRenderContextHook<A>>,
    appearance: WindowAppearance,
    live_motion_clock: unbound_widgets::LiveMotionClock,
    live_motion_epoch: Instant,
    external_gpu_slots: ExternalGpuSlotMap,
    bound_snapshots:
        FxHashMap<crate::ExternalTextureHandle, Arc<unbound_gpu::SharedSnapshotTexture>>,
    blur_tracker: unbound_gpu::TextureBlurSlotTracker,
    bc7_fallback_pages: FxHashMap<AtlasPageId, (u32, Vec<u8>)>,
    bc7_fallback_standalone: FxHashMap<AssetId, u32>,
    primary_window_id: Option<WindowId>,
    main_screen_origin: (i32, i32),
    outer_bounds: ScreenRect,
    normal_bounds: Option<ScreenRect>,
    native_popup_windows: FxHashMap<WindowId, u64>,
    popup_host: PopupHostRegistry,
    pending_popup_syncs: Vec<(u64, PopupWindowConfig)>,
    pending_popup_closes: Vec<u64>,
    was_suspended: bool,
    residency: crate::WindowResidencyState,
    deferred_reveal: crate::DeferredRevealState,
    software_surface_committed: bool,
    deferred_hide: crate::DeferredHideState,
    content_shield: crate::WindowContentShieldState,
    viewport_pass_factories: Vec<crate::window_host_core::RegisteredViewportPassFactory>,
    ime_allowed: Option<bool>,
    ime_cursor_sync: ImeCursorSyncState,
    explicit_ime_area_set: bool,
    #[cfg(feature = "control-plane")]
    control_config: ControlPlaneConfig,
    #[cfg(feature = "control-plane")]
    control_gateway: Option<ControlPlaneGateway>,
    #[cfg(feature = "control-plane")]
    control_handle: Option<ControlBridgeHandle>,
    #[cfg(feature = "control-plane")]
    control_extension: Option<ExtensionCallback<A>>,
    control_title: String,
    tray_menu_host: TrayCustomMenuHost,
    tray_menu_surface: Option<TrayMenuWindowSurface>,
    pending_tray_menu_sync: Option<(WindowId, FloatingLiveSync)>,
    pending_tray_menu_close: Option<WindowId>,
    tray_menu_dirty: bool,
    tray_menu_shown: bool,
    tray_menu_last_rect: Option<ScreenRect>,
    tray_menu_last_surface_ctx: Option<unbound_widgets::SurfaceContext>,
    devtools_window: Option<crate::devtools_window::DevToolsWindowSurface>,
    devtools_window_pending: bool,
    pending_devtools_close: Option<WindowId>,
    theme_editor_window: Option<Box<crate::theme_editor_window::ThemeEditorWindowSurface>>,
    theme_editor_window_pending: bool,
    pending_theme_editor_close: Option<WindowId>,
    theme_editor_bridge: Option<crate::theme_editor_window::ThemeEditorBridge>,
    theme_editor_factory: Option<crate::theme_editor_window::ThemeEditorAppFactory>,
    theme_editor_force_active_held: bool,
    gpu_recovery_breaker: crate::crash::GpuRecoveryBreaker,
    startup_trace: crate::startup_trace::StartupTrace,
    first_frame_presented: bool,
    deferred_show_on_first_frame: bool,
    preloaded_gpu: Option<std::thread::JoinHandle<Result<Gpu, unbound_gpu::GpuError>>>,
    preloaded_gpu_ready: Option<Result<Gpu, unbound_gpu::GpuError>>,
    preloaded_font_db: Option<std::thread::JoinHandle<()>>,
    post_present_warmup_triggered: bool,
    splash_controller: Option<crate::splash::SplashController>,
    startup_handle: Option<crate::splash::StartupHandle>,
    splash_waker: Option<Arc<dyn Fn() + Send + Sync>>,
    splash_timer_spawned: bool,
    title_bar_config: Option<TitleBarConfig>,
    hovered_caption: Option<TitleBarHit>,
    pressed_caption: Option<TitleBarHit>,
    last_title_press: Option<(Instant, Vec2)>,
}

impl<A: Application> WindowedRunner<A> {
    pub fn new(app: A, config: &WindowConfig) -> Self {
        Self::with_host_capabilities(
            app,
            config,
            crate::host_capabilities::HostCapabilities::desktop_app(),
        )
    }

    pub fn with_host_capabilities(
        app: A,
        config: &WindowConfig,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Self {
        Self::with_tray_backend_and_host_capabilities(
            app,
            config,
            unbound_platform::default_tray_backend(),
            host_capabilities,
        )
    }

    #[must_use]
    pub fn with_custom_palettes(mut self, palettes: unbound_theme::CustomPaletteSet) -> Self {
        if self.runtime.context().custom_palettes().is_none() {
            self.runtime.context_mut().set_custom_palettes(palettes);
            let ctx = self.runtime.context();
            self.theme_driver = ThemeTransitionDriver::new(ctx.resolve_theme_set(), ctx.theme);
        }
        self
    }

    pub fn with_tray_backend(
        app: A,
        config: &WindowConfig,
        tray_backend: Arc<dyn unbound_platform::TrayBackend>,
    ) -> Self {
        Self::with_tray_backend_and_host_capabilities(
            app,
            config,
            tray_backend,
            crate::host_capabilities::HostCapabilities::desktop_app(),
        )
    }

    pub fn with_tray_backend_and_host_capabilities(
        app: A,
        config: &WindowConfig,
        tray_backend: Arc<dyn unbound_platform::TrayBackend>,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Self {
        crate::crash::install_ffi_panic_flight_observer();
        let (w, h) = (config.width.max(1), config.height.max(1));
        let viewport = Vec2::new(w as f32, h as f32);
        let initial_outer_bounds = match config.position {
            WindowPosition::Physical { x, y } | WindowPosition::Logical { x, y } => {
                ScreenRect::new(x, y, w, h)
            }
            _ => ScreenRect::new(0, 0, w, h),
        };
        let mut runtime = AppRuntime::with_tray_backend_and_host_capabilities(
            app,
            viewport,
            tray_backend,
            host_capabilities,
        );
        runtime.set_window_outer_bounds(initial_outer_bounds);
        if runtime.backdrop().is_none() && config.backdrop.is_some() {
            runtime.set_backdrop(config.backdrop);
        }
        runtime.set_clipboard(Box::new(unbound_platform::SystemClipboard::new()));
        let ctx = runtime.context();
        let theme_driver = ThemeTransitionDriver::new(
            ThemeSet::for_product_with_system_accent(
                ctx.preset,
                ctx.accent,
                ctx.resolved_system_accent(),
            ),
            ctx.theme,
        );

        let surface_alpha = match runtime.backdrop().or(config.backdrop) {
            Some(material) if material != WindowBackdropMaterial::None => {
                SurfaceAlpha::PreMultiplied
            }
            _ => config.surface_alpha,
        };

        Self {
            runtime,
            theme_driver,
            on_hwnd_created: None,
            on_frame: None,
            on_before_render_context: None,
            renderer: None,
            surface: None,
            swapchain: None,
            dcomp_controller: None,
            win32_dcomp_window_enabled:
                crate::win32_dcomp_bridge::should_enable_win32_no_redirection_bitmap(
                    config,
                    config.win32_no_redirection_bitmap,
                ),
            atlases: None,
            pointer: Vec2::ZERO,
            modifiers: Modifiers::default(),
            last_frame: Instant::now(),
            last_clock_sync: Instant::now(),
            swapchain_dirty: false,
            committed_request: (w, h),
            app_icon: host_capabilities
                .default_window_icon
                .then(crate::icon::AppIcon::framework_default),
            applied_icon_dark: None,
            surface_alpha,
            scene_generation: 0,
            frame_dropped: false,
            os_scale: 1.0,
            frame_metrics: None,
            appearance: WindowAppearance::new(),
            live_motion_clock: unbound_widgets::LiveMotionClock::default(),
            live_motion_epoch: Instant::now(),
            external_gpu_slots: FxHashMap::default(),
            bound_snapshots: FxHashMap::default(),
            blur_tracker: unbound_gpu::TextureBlurSlotTracker::new(),
            bc7_fallback_pages: FxHashMap::default(),
            bc7_fallback_standalone: FxHashMap::default(),
            primary_window_id: None,
            main_screen_origin: (initial_outer_bounds.x, initial_outer_bounds.y),
            outer_bounds: initial_outer_bounds,
            normal_bounds: Some(initial_outer_bounds),
            native_popup_windows: FxHashMap::default(),
            popup_host: PopupHostRegistry::new(),
            pending_popup_syncs: Vec::new(),
            pending_popup_closes: Vec::new(),
            was_suspended: false,
            residency: {
                let mut residency = crate::WindowResidencyState::new();
                residency.set_visible(config.visible);
                residency
            },
            deferred_reveal: crate::DeferredRevealState::new(),
            software_surface_committed: false,
            deferred_hide: crate::DeferredHideState::new(),
            content_shield: crate::WindowContentShieldState::new(),
            viewport_pass_factories: Vec::new(),
            ime_allowed: None,
            ime_cursor_sync: ImeCursorSyncState::new(),
            explicit_ime_area_set: false,
            #[cfg(feature = "control-plane")]
            control_config: ControlPlaneConfig::default()
                .with_policy(host_capabilities.control_plane_policy),
            #[cfg(feature = "control-plane")]
            control_gateway: None,
            #[cfg(feature = "control-plane")]
            control_handle: None,
            #[cfg(feature = "control-plane")]
            control_extension: None,
            control_title: config.title.clone(),
            tray_menu_host: TrayCustomMenuHost::new(),
            tray_menu_surface: None,
            pending_tray_menu_sync: None,
            pending_tray_menu_close: None,
            tray_menu_dirty: false,
            tray_menu_shown: false,
            tray_menu_last_rect: None,
            tray_menu_last_surface_ctx: None,
            devtools_window: None,
            devtools_window_pending: false,
            pending_devtools_close: None,
            theme_editor_window: None,
            theme_editor_window_pending: false,
            pending_theme_editor_close: None,
            theme_editor_bridge: None,
            theme_editor_factory: None,
            theme_editor_force_active_held: false,
            gpu_recovery_breaker: crate::crash::GpuRecoveryBreaker::default(),
            startup_trace: crate::startup_trace::StartupTrace::disabled(),
            first_frame_presented: false,
            deferred_show_on_first_frame: false,
            preloaded_gpu: None,
            preloaded_gpu_ready: None,
            preloaded_font_db: None,
            post_present_warmup_triggered: false,
            splash_controller: None,
            startup_handle: None,
            splash_waker: None,
            splash_timer_spawned: false,
            title_bar_config: None,
            hovered_caption: None,
            pressed_caption: None,
            last_title_press: None,
        }
    }

    #[must_use]
    pub fn with_splash_controller(
        mut self,
        controller: crate::splash::SplashController,
        startup_handle: crate::splash::StartupHandle,
    ) -> Self {
        self.splash_controller = Some(controller);
        self.startup_handle = Some(startup_handle);
        self
    }

    #[must_use]
    pub const fn splash_controller(&self) -> Option<&crate::splash::SplashController> {
        self.splash_controller.as_ref()
    }

    pub fn splash_controller_mut(&mut self) -> Option<&mut crate::splash::SplashController> {
        self.splash_controller.as_mut()
    }

    #[must_use]
    pub fn splash_is_showing(&self) -> bool {
        self.splash_controller
            .as_ref()
            .is_some_and(crate::splash::SplashController::is_showing)
    }

    #[must_use]
    pub fn with_title_bar_config(mut self, config: TitleBarConfig) -> Self {
        self.title_bar_config = Some(config);
        self
    }

    #[must_use]
    pub const fn title_bar_config(&self) -> Option<&TitleBarConfig> {
        self.title_bar_config.as_ref()
    }

    #[must_use]
    pub fn title_bar_regions(&self, width: f32) -> Option<TitleBarRegions> {
        let cfg = self.title_bar_config.as_ref()?;
        if !cfg.enabled {
            return None;
        }
        Some(TitleBarRegions::compute_for_config(
            width,
            cfg,
            self.splash_is_showing(),
        ))
    }

    #[must_use]
    pub fn hit_test_title_bar_at(&self, x: f32, y: f32, width: f32) -> Option<TitleBarHit> {
        let regions = self.title_bar_regions(width)?;
        hit_test_title_bar(regions, x, y)
    }

    #[must_use]
    pub const fn hovered_caption(&self) -> Option<TitleBarHit> {
        self.hovered_caption
    }

    #[must_use]
    pub const fn pressed_caption(&self) -> Option<TitleBarHit> {
        self.pressed_caption
    }

    #[must_use]
    pub const fn host_capabilities(&self) -> crate::host_capabilities::HostCapabilities {
        *self.runtime.host_capabilities()
    }

    #[must_use]
    pub const fn host_profile(&self) -> crate::host_capabilities::HostProfile {
        self.runtime.host_profile()
    }

    #[must_use]
    pub const fn has_app_icon(&self) -> bool {
        self.app_icon.is_some()
    }

    #[must_use]
    pub fn with_app_icon(mut self, icon: crate::icon::AppIcon) -> Self {
        self.app_icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_startup_trace(mut self, trace: crate::startup_trace::StartupTrace) -> Self {
        self.startup_trace = trace;
        self
    }

    #[must_use]
    pub const fn with_deferred_show_on_first_frame(mut self, enabled: bool) -> Self {
        self.deferred_show_on_first_frame = enabled;
        self
    }

    #[must_use]
    pub fn with_preloaded_gpu(
        mut self,
        handle: std::thread::JoinHandle<Result<Gpu, unbound_gpu::GpuError>>,
    ) -> Self {
        self.preloaded_gpu = Some(handle);
        self
    }

    #[must_use]
    pub fn with_preloaded_gpu_ready(mut self, ready: Result<Gpu, unbound_gpu::GpuError>) -> Self {
        self.preloaded_gpu_ready = Some(ready);
        self
    }

    #[must_use]
    pub fn with_preloaded_font_db(mut self, handle: std::thread::JoinHandle<()>) -> Self {
        self.preloaded_font_db = Some(handle);
        self
    }

    #[must_use]
    pub fn with_startup_warmup(
        mut self,
        warmup: crate::startup_warmup::WindowedStartupWarmup,
    ) -> Self {
        self.win32_dcomp_window_enabled = warmup.win32_dcomp_window_enabled;
        self.startup_trace = warmup.startup_trace;
        self.deferred_show_on_first_frame = warmup.deferred_show;
        if warmup.deferred_show {
            self.residency.set_visible(false);
        }
        self.preloaded_gpu = warmup.preloaded_gpu;
        self.preloaded_gpu_ready = warmup.preloaded_gpu_ready;
        self.preloaded_font_db = warmup.preloaded_font_db;
        self
    }

    fn spawn_splash_wake_timer(&mut self) {
        if self.splash_timer_spawned {
            return;
        }
        let Some(splash) = self.splash_controller.as_ref() else {
            return;
        };
        if !splash.is_active() {
            return;
        }
        let Some(waker) = self.splash_waker.clone() else {
            return;
        };
        self.splash_timer_spawned = true;
        let min_duration = splash.config().min_duration;
        let max_timeout = splash.config().max_timeout;
        let handle = self.startup_handle.clone();
        let _ = std::thread::Builder::new()
            .name(String::from("unbound-splash-timer"))
            .spawn(move || {
                if !min_duration.is_zero() {
                    std::thread::sleep(min_duration);
                }
                waker();
                let not_ready = handle.as_ref().is_none_or(|h| !h.is_ready());
                if !max_timeout.is_zero() && max_timeout > min_duration && not_ready {
                    std::thread::sleep(max_timeout.saturating_sub(min_duration));
                    waker();
                }
            });
    }

    #[must_use]
    pub fn with_hwnd_callback(mut self, callback: impl FnMut(isize) + Send + 'static) -> Self {
        self.on_hwnd_created = Some(Box::new(callback));
        self
    }

    #[must_use]
    pub fn with_frame_callback(
        mut self,
        callback: impl FnMut(&mut AppRuntime<A>) + Send + 'static,
    ) -> Self {
        self.on_frame = Some(Box::new(callback));
        self
    }

    #[must_use]
    pub fn with_on_before_render_context(
        mut self,
        callback: impl FnMut(&mut crate::BeforeRenderContext<'_, A>) -> crate::DirtyFlags
        + Send
        + 'static,
    ) -> Self {
        self.on_before_render_context = Some(Box::new(callback));
        self
    }

    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_control_plane_config(mut self, config: ControlPlaneConfig) -> Self {
        self.control_config = config;
        self
    }

    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_control_extension(
        mut self,
        handler: impl FnMut(
            &mut AppRuntime<A>,
            &str,
            serde_json::Value,
        ) -> Result<serde_json::Value, String>
        + Send
        + 'static,
    ) -> Self {
        self.control_extension = Some(Box::new(handler));
        self
    }

    #[cfg(feature = "control-plane")]
    fn ensure_control_gateway_started(&mut self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        if self.control_gateway.is_none() {
            if let Ok(Some(gw)) = ControlPlaneGateway::start_if_enabled(self.control_config.clone())
            {
                let _ = gw.apply_capability_registrar(self.runtime.collect_capability_registrar());
                let (w, h) = self.committed_request;
                let handle = gw.register_window(WindowSummary {
                    id: 1,
                    title: self.control_title.clone(),
                    is_main: true,
                    is_focused: true,
                    width: w,
                    height: h,
                });
                self.control_handle = Some(handle);
                self.control_gateway = Some(gw);
            }
        }
        if let (Some(gw), Some(w)) = (&self.control_gateway, waker) {
            gw.set_waker(w);
        }
    }

    #[cfg(feature = "control-plane")]
    fn drain_control_plane(&mut self) {
        let Some(handle) = self.control_handle.as_ref() else {
            return;
        };
        let mut step_repro = Vec::new();
        let swapchain_meta = self
            .swapchain
            .as_ref()
            .map(Swapchain::vram_meta)
            .unwrap_or_default();
        let mut hooks = RendererControlHooks {
            renderer: &mut self.renderer,
            swapchain_meta,
            #[cfg(feature = "offscreen")]
            scene_generation: &mut self.scene_generation,
            #[cfg(feature = "offscreen")]
            fallback_size: self.committed_request,
            #[cfg(feature = "offscreen")]
            clear_alpha: self.appearance.applied_clear_alpha(),
        };
        handle.drain_with_hooks(
            &mut self.runtime,
            1,
            self.control_extension.as_mut(),
            Some(&mut hooks),
            Some(&mut step_repro),
        );
        if let Some(gw) = self.control_gateway.as_ref() {
            gw.record_repro_steps(step_repro);
        }
    }

    #[must_use]
    pub fn runtime(&self) -> &AppRuntime<A> {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut AppRuntime<A> {
        &mut self.runtime
    }

    pub fn set_canvas_camera(&mut self, camera: Option<crate::CanvasCamera2D>) {
        self.runtime.set_canvas_camera(camera);
    }

    #[must_use]
    pub const fn canvas_camera(&self) -> Option<crate::CanvasCamera2D> {
        self.runtime.canvas_camera()
    }

    #[must_use]
    pub const fn residency(&self) -> crate::WindowResidencyState {
        self.residency
    }

    #[must_use]
    pub const fn outer_position(&self) -> (i32, i32) {
        (self.outer_bounds.x, self.outer_bounds.y)
    }

    #[must_use]
    pub const fn outer_bounds(&self) -> ScreenRect {
        self.outer_bounds
    }

    #[must_use]
    pub const fn normal_bounds(&self) -> Option<ScreenRect> {
        self.normal_bounds
    }

    pub fn set_outer_bounds(&mut self, bounds: ScreenRect) {
        self.outer_bounds = bounds;
        self.main_screen_origin = (bounds.x, bounds.y);
        let id = self.primary_window_id.unwrap_or(WindowId(0));
        self.runtime
            .set_window_screen_origin(self.main_screen_origin, id);
        self.runtime.set_window_outer_bounds(bounds);
        self.sync_geometry_snapshot_to_runtime();
    }

    #[must_use]
    pub fn all_window_geometries(&self) -> Vec<crate::WindowGeometry> {
        let id = self.primary_window_id.unwrap_or(WindowId(0));
        vec![crate::WindowGeometry {
            id,
            role: unbound_platform::WindowRole::Standard,
            outer_position: (self.outer_bounds.x, self.outer_bounds.y),
            outer_bounds: self.outer_bounds,
            client_origin: self.main_screen_origin,
            effective_scale: self.runtime.context().effective_scale(),
            visible: self.residency.is_visible(),
            click_through: false,
            accepts_dock_drop: self.residency.is_visible()
                && self.runtime.runtime_accepts_dock_drop(),
        }]
    }

    #[must_use]
    pub fn window_at_screen_pos(&self, screen_x: i32, screen_y: i32) -> Option<WindowId> {
        self.all_window_geometries()
            .into_iter()
            .find(|geom| {
                geom.visible && !geom.click_through && geom.contains_screen_pos(screen_x, screen_y)
            })
            .map(|geom| geom.id)
    }

    fn sync_geometry_snapshot_to_runtime(&mut self) {
        let snapshot = Arc::new(self.all_window_geometries());
        self.runtime.set_all_window_geometries(snapshot);
    }

    fn sync_live_window_geometry(&mut self, window: &NativeWindow) {
        let id = WindowId(window.id().0 as u64);
        self.primary_window_id = Some(id);
        let client_screen = window.client_rect_on_screen();
        let size = window.inner_size();
        let width = client_screen.width.max(size.width).max(1);
        let height = client_screen.height.max(size.height).max(1);
        let (outer_x, outer_y) = window
            .outer_position()
            .unwrap_or((client_screen.x, client_screen.y));
        let maximized = window.is_maximized();
        self.main_screen_origin = (client_screen.x, client_screen.y);
        self.outer_bounds = ScreenRect::new(outer_x, outer_y, width, height);
        if let Some(native_normal) = window.normal_bounds() {
            self.normal_bounds = Some(native_normal);
        } else if !maximized {
            self.normal_bounds = Some(self.outer_bounds);
        }
        self.runtime.context_mut().window_maximized = maximized;
        self.runtime
            .set_window_screen_origin(self.main_screen_origin, id);
        self.runtime.set_window_outer_bounds(self.outer_bounds);
        self.runtime.set_window_normal_bounds(self.normal_bounds);
        let (native_hwnd, monitor_id) = crate::extract_platform_window_handles(window);
        self.runtime.set_native_hwnd(native_hwnd);
        if monitor_id.is_some() {
            self.runtime.set_monitor_id(monitor_id);
        }
        self.runtime
            .set_monitor_work_areas(Arc::new(unbound_platform::all_monitors()));
        self.sync_geometry_snapshot_to_runtime();
    }

    #[must_use]
    pub fn with_viewport_pass_factory(
        mut self,
        factory: impl Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync + 'static,
    ) -> Self {
        self.viewport_pass_factories
            .push(crate::window_host_core::RegisteredViewportPassFactory {
                id: None,
                factory: Box::new(factory),
            });
        self
    }

    fn gpu_ops_context(&mut self) -> WindowGpuOpsContext<'_, A> {
        WindowGpuOpsContext {
            runtime: &mut self.runtime,
            renderer: &mut self.renderer,
            external_gpu_slots: &mut self.external_gpu_slots,
            bound_snapshots: &mut self.bound_snapshots,
            blur_tracker: &mut self.blur_tracker,
            bc7_fallback_pages: &mut self.bc7_fallback_pages,
            bc7_fallback_standalone: &mut self.bc7_fallback_standalone,
            viewport_pass_factories: &mut self.viewport_pass_factories,
        }
    }

    fn throttle_lifecycle(&mut self) -> WindowThrottleLifecycle<'_, A> {
        WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
    }

    pub fn register_viewport_pass_factory(
        &mut self,
        factory: impl Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync + 'static,
    ) {
        register_viewport_pass_factory(
            &mut self.runtime,
            self.renderer.as_mut(),
            &mut self.viewport_pass_factories,
            factory,
        );
    }

    fn register_all_viewport_passes(&mut self) {
        register_all_viewport_passes(
            &mut self.runtime,
            self.renderer.as_mut(),
            &self.viewport_pass_factories,
        );
    }

    fn sync_os_scale(&mut self, window: &NativeWindow) -> f32 {
        sync_os_scale(&mut self.os_scale, window)
    }

    fn sync_theme(&mut self, window: &NativeWindow) -> bool {
        let (key, sys_accent, transition_cfg, custom_sync) = {
            let ctx = self.runtime.context();
            let sys_accent = ctx.resolved_system_accent();
            let custom_sync = ctx.custom_palettes().map(|_| {
                let sync_id = crate::theme_driver::make_custom_palette_sync_id(
                    ctx.custom_palette_revision(),
                    ctx.theme,
                );
                (sync_id, ctx.active_palette())
            });
            (
                make_theme_snapshot_key(ctx.theme, ctx.preset, ctx.accent, sys_accent),
                sys_accent,
                ctx.theme_transition,
                custom_sync,
            )
        };
        if self.renderer.is_none() {
            return false;
        }
        let policy = self.runtime.motion_policy();
        let _ = self
            .theme_driver
            .sync_outline_settings(self.runtime.context().outline_settings());
        let outcome = if let Some((sync_id, palette)) = custom_sync {
            self.theme_driver.sync_palette(
                sync_id,
                &palette,
                transition_cfg,
                policy,
                false,
                self.renderer.as_mut(),
            )
        } else {
            self.theme_driver.sync_preset(
                key,
                sys_accent,
                transition_cfg,
                policy,
                self.renderer.as_mut(),
            )
        };
        self.runtime.context_mut().theme_transition_remaining_secs = outcome.remaining_secs;
        if outcome.lut_updated {
            window.request_redraw();
        }
        self.sync_open_tray_menu_appearance(outcome.lut_updated);
        outcome.lut_updated
    }

    fn sync_window_refresh_rate(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        now: Instant,
    ) {
        let hz = unbound_platform::resolve_display_refresh_hz(window.refresh_rate_hz());
        state.pacer.set_display_refresh_hz(hz);
        self.runtime
            .context_mut()
            .sync_frame_pacing_telemetry(state.pacer.telemetry(now));
        self.runtime
            .context_mut()
            .sync_frame_headroom(state.pacer.frame_headroom(now));
    }

    fn sync_frame_pacing_from_context(&mut self, state: &mut PlatformState, now: Instant) {
        let pending_cfg = self
            .runtime
            .context_mut()
            .take_pending_frame_pacing_config();
        let interactive = self.runtime.context_mut().take_pending_interactive_notify();
        let actual_mode = self.swapchain.as_ref().map(Swapchain::present_mode);
        if unbound_platform::apply_frame_pacing_context_sync(
            &mut state.pacer,
            pending_cfg,
            interactive,
            actual_mode,
            now,
        ) {
            self.swapchain_dirty = true;
        }
        self.runtime
            .context_mut()
            .sync_frame_pacing_telemetry(state.pacer.telemetry(now));
        self.runtime
            .context_mut()
            .sync_frame_headroom(state.pacer.frame_headroom(now));
    }

    fn refresh_theme_driver_for_tray(&mut self) -> bool {
        let _ = self
            .theme_driver
            .sync_outline_settings(self.runtime.context().outline_settings());
        let (key, sys_accent, transition_cfg, custom_sync) = {
            let ctx = self.runtime.context();
            let sys_accent = ctx.resolved_system_accent();
            let custom_sync = ctx.custom_palettes().map(|_| {
                let sync_id = crate::theme_driver::make_custom_palette_sync_id(
                    ctx.custom_palette_revision(),
                    ctx.theme,
                );
                (sync_id, ctx.active_palette())
            });
            (
                make_theme_snapshot_key(ctx.theme, ctx.preset, ctx.accent, sys_accent),
                sys_accent,
                ctx.theme_transition,
                custom_sync,
            )
        };
        if let Some((sync_id, palette)) = custom_sync {
            let policy = self.runtime.motion_policy();
            let now = self.theme_driver.elapsed_secs();
            self.theme_driver
                .sync_palette_at(sync_id, &palette, transition_cfg, now, policy, true)
                .lut_updated
        } else {
            self.theme_driver
                .sync_preset_without_renderer(key, sys_accent)
        }
    }

    fn sync_open_tray_menu_appearance(&mut self, theme_changed: bool) {
        if !self.tray_menu_host.is_open() {
            return;
        }
        let driver_updated = self.refresh_theme_driver_for_tray();
        let surface_ctx = self.runtime.context().surface_context();
        if crate::tray_menu_host::sync_open_tray_menu_appearance_state(
            &mut self.tray_menu_host,
            self.tray_menu_last_surface_ctx,
            surface_ctx,
            theme_changed || driver_updated,
        ) {
            self.tray_menu_dirty = true;
            self.queue_tray_menu_sync(None, None, true);
        }
    }

    #[must_use]
    pub const fn force_active_appearance(&self) -> bool {
        self.runtime.force_active_appearance()
    }

    #[must_use]
    pub const fn effective_window_active(&self) -> bool {
        self.runtime.effective_window_active()
    }

    pub fn set_force_active_appearance(&mut self, force: bool) -> DirtyFlags {
        self.runtime.set_force_active_appearance(force)
    }

    #[must_use]
    pub fn with_theme_editor(
        mut self,
        bridge: crate::theme_editor_window::ThemeEditorBridge,
        factory: crate::theme_editor_window::ThemeEditorAppFactory,
    ) -> Self {
        self.theme_editor_bridge = Some(bridge);
        self.theme_editor_factory = Some(factory);
        self
    }

    pub fn set_theme_editor(
        &mut self,
        bridge: crate::theme_editor_window::ThemeEditorBridge,
        factory: crate::theme_editor_window::ThemeEditorAppFactory,
    ) {
        self.theme_editor_bridge = Some(bridge);
        self.theme_editor_factory = Some(factory);
    }

    pub fn open_theme_editor(&mut self) {
        if let Some(bridge) = self.theme_editor_bridge.as_ref() {
            bridge.request_open();
        }
    }

    pub fn close_theme_editor(&mut self) {
        if let Some(bridge) = self.theme_editor_bridge.as_ref() {
            bridge.request_close();
        }
        self.sync_theme_editor_lifecycle();
    }

    #[must_use]
    pub fn is_theme_editor_open(&self) -> bool {
        self.theme_editor_window.is_some()
    }

    fn release_theme_editor_force_active(&mut self) {
        if self.theme_editor_force_active_held {
            self.theme_editor_force_active_held = false;
            let _ = self.runtime.set_force_active_appearance(false);
        }
    }

    fn sync_theme_editor_lifecycle(&mut self) {
        if let Some(bridge) = self.theme_editor_bridge.clone() {
            if bridge.take_close_request() {
                self.theme_editor_window_pending = false;
                if let Some(surf) = self.theme_editor_window.take() {
                    let wid = surf.window_id();
                    surf.destroy();
                    self.pending_theme_editor_close = Some(wid);
                }
            }
            if let Some(update) = bridge.take_host_update() {
                let dirty = crate::theme_editor_window::apply_resolved_theme_to_context(
                    self.runtime.context_mut(),
                    &update.resolved,
                    update.dirty_flags,
                );
                self.runtime.mark(dirty);
            }
            let env = crate::theme_editor_window::ThemeEditorHostEnv {
                host_theme: self.runtime.context().theme,
                a11y: unbound_theme::AccessibilityContext::new(self.runtime.context().theme, true),
                corner_ctx: self.runtime.context().corner_context(),
                dpi_scale: self.os_scale,
                host_title: self.control_title.clone(),
                locale: self.runtime.context().locale(),
            };
            let _ = bridge.sync_host_environment(env);
        }

        if let Some(surf) = self.theme_editor_window.as_mut() {
            surf.sync_safe_theme_from_host(self.runtime.context().theme);
            let want_force = surf.should_force_host_active_appearance();
            if want_force != self.theme_editor_force_active_held {
                self.theme_editor_force_active_held = want_force;
                let _ = self.runtime.set_force_active_appearance(want_force);
            }
        } else {
            self.release_theme_editor_force_active();
        }
    }

    pub(crate) fn sync_wall_clock_at(&mut self, now: Instant) {
        let dt = now
            .saturating_duration_since(self.last_clock_sync)
            .as_secs_f64();
        self.last_clock_sync = now;
        self.runtime.sync_wall_clock(dt);
    }

    fn sync_appearance(&mut self, window: &NativeWindow) {
        WindowAppearanceHost {
            appearance: &mut self.appearance,
            renderer: &mut self.renderer,
            surface_alpha: &mut self.surface_alpha,
            swapchain_dirty: &mut self.swapchain_dirty,
            app_icon: self.app_icon.as_ref(),
            applied_icon_dark: &mut self.applied_icon_dark,
        }
        .sync_appearance(&self.runtime, &self.theme_driver, window);
        let transparent_backdrop = self.appearance.applied_clear_alpha() < 0.999;
        self.runtime.context_mut().backdrop_active = transparent_backdrop;
        if let Some(pref) = self.runtime.context_mut().take_pending_corner_preference() {
            let _ = window.set_corner_preference(pref);
        }
        self.theme_driver
            .set_transparent_backdrop(transparent_backdrop);
        self.sync_open_tray_menu_appearance(false);
    }

    fn resolve_popup_id(&self, window: &NativeWindow) -> Option<u64> {
        if let Some(id) = window.popup_id() {
            return Some(id);
        }
        let win_id = WindowId(window.id().0 as u64);
        self.native_popup_windows
            .get(&win_id)
            .copied()
            .or_else(|| self.popup_host.get_by_window(win_id).map(|e| e.id))
    }

    #[must_use]
    pub fn map_popup_pointer_to_main_logical(
        &self,
        popup_screen_rect: unbound_platform::ScreenRect,
        local_x: f64,
        local_y: f64,
    ) -> Vec2 {
        let effective_scale = self.runtime.context().effective_scale().max(0.01);
        let main_phys_x = local_x as f32 + (popup_screen_rect.x - self.main_screen_origin.0) as f32;
        let main_phys_y = local_y as f32 + (popup_screen_rect.y - self.main_screen_origin.1) as f32;
        Vec2::new(main_phys_x / effective_scale, main_phys_y / effective_scale)
    }

    pub fn should_skip_frame_for_throttle(&mut self, state: &PlatformState) -> bool {
        self.throttle_lifecycle()
            .should_skip_frame_for_throttle(&state.pacer)
            .0
    }

    #[must_use]
    pub fn content_shield(&self) -> &crate::WindowContentShieldState {
        &self.content_shield
    }

    pub fn content_shield_mut(&mut self) -> &mut crate::WindowContentShieldState {
        &mut self.content_shield
    }

    #[must_use]
    fn swapchain_image_count(&self) -> u32 {
        self.swapchain
            .as_ref()
            .map_or(3, Swapchain::image_count)
            .max(2)
    }

    pub(crate) fn apply_system_session_event_on_window(
        &mut self,
        state: &mut PlatformState,
        event: SystemSessionEvent,
        window: Option<&NativeWindow>,
    ) -> bool {
        let image_count = self.swapchain_image_count();
        self.throttle_lifecycle()
            .apply_system_session_event_with_buffer_count(
                &mut state.pacer,
                event,
                image_count,
                window,
            )
    }

    #[cfg(test)]
    pub(crate) fn apply_system_session_event(
        &mut self,
        state: &mut PlatformState,
        event: SystemSessionEvent,
    ) -> bool {
        self.apply_system_session_event_on_window(state, event, None)
    }

    pub(crate) fn apply_minimized_event_on_window(
        &mut self,
        state: &mut PlatformState,
        minimized: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        if minimized {
            trigger_idle_memory_reclaim();
        }
        self.throttle_lifecycle()
            .apply_minimized_event(&mut state.pacer, minimized, window)
    }

    #[cfg(test)]
    pub(crate) fn apply_minimized_event(
        &mut self,
        state: &mut PlatformState,
        minimized: bool,
    ) -> bool {
        self.apply_minimized_event_on_window(state, minimized, None)
    }

    #[must_use]
    pub(crate) fn should_exit_zombie_now(&self) -> bool {
        !(self.deferred_show_on_first_frame && !self.first_frame_presented)
            && !self.deferred_reveal.is_pending()
            && !self.deferred_hide.is_pending()
            && !self.content_shield.requires_high_priority_redraw()
            && self
                .residency
                .should_exit_zombie(self.runtime.has_live_tray())
    }

    fn arm_deferred_reveal(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        activate_foreground: bool,
    ) -> bool {
        let currently_visible = self.residency.is_visible();
        let image_count = self.swapchain_image_count();
        self.throttle_lifecycle().arm_deferred_reveal(
            currently_visible,
            activate_foreground,
            &mut state.pacer,
            None,
            window,
            image_count,
        )
    }

    fn finish_deferred_reveal(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        fallback: bool,
    ) -> Option<crate::DeferredRevealAction> {
        self.finish_deferred_reveal_with_context(state, window, fallback, false, false)
    }

    fn finish_deferred_reveal_with_context(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        fallback: bool,
        swapchain_recreated_this_frame: bool,
        unrecoverable_error: bool,
    ) -> Option<crate::DeferredRevealAction> {
        let clear_alpha = self.appearance.applied_clear_alpha();
        let renderer = &mut self.renderer;
        let swapchain = &mut self.swapchain;
        let mut lifecycle = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        };
        lifecycle.finish_deferred_reveal(
            state,
            None,
            window,
            fallback,
            false,
            swapchain_recreated_this_frame,
            unrecoverable_error,
            || match (renderer.as_mut(), swapchain.as_mut()) {
                (Some(r), Some(sc)) => {
                    crate::window_host_core::try_present_solid_clear_color_frame(r, sc, clear_alpha)
                }
                _ => false,
            },
        )
    }

    fn arm_deferred_hide(&mut self, state: &mut PlatformState, window: &NativeWindow) -> bool {
        let currently_visible = self.residency.is_visible();
        self.throttle_lifecycle().arm_deferred_hide(
            currently_visible,
            Instant::now(),
            &mut state.pacer,
            None,
            Some(window),
        )
    }

    fn arm_deferred_minimize(&mut self, state: &mut PlatformState, window: &NativeWindow) -> bool {
        let currently_visible = self.residency.is_visible();
        self.throttle_lifecycle().arm_deferred_minimize(
            currently_visible,
            Instant::now(),
            &mut state.pacer,
            None,
            Some(window),
        )
    }

    fn finish_deferred_hide(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        fallback: bool,
    ) -> bool {
        matches!(
            self.throttle_lifecycle()
                .finish_deferred_hide(state, None, window, fallback),
            Some(crate::DeferredHideTarget::Hide)
        )
    }

    fn poll_deferred_hide_timeout(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        now: Instant,
    ) -> bool {
        matches!(
            self.throttle_lifecycle()
                .poll_deferred_hide_timeout(now, state, None, window),
            Some(crate::DeferredHideTarget::Hide)
        )
    }

    pub fn handle_minimize_requested_headless(&mut self, state: &mut PlatformState) -> bool {
        let currently_visible = self.residency.is_visible();
        self.throttle_lifecycle().arm_deferred_minimize(
            currently_visible,
            Instant::now(),
            &mut state.pacer,
            None,
            None,
        )
    }

    pub(crate) fn apply_visibility_changed_event_on_window(
        &mut self,
        state: &mut PlatformState,
        visible: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        if !visible {
            trigger_idle_memory_reclaim();
        }
        self.throttle_lifecycle()
            .apply_visibility_changed_event(&mut state.pacer, visible, window)
    }

    #[cfg(test)]
    pub(crate) fn apply_visibility_changed_event(
        &mut self,
        state: &mut PlatformState,
        visible: bool,
    ) -> bool {
        self.apply_visibility_changed_event_on_window(state, visible, None)
    }

    pub(crate) fn apply_occluded_event_on_window(
        &mut self,
        state: &mut PlatformState,
        occluded: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        if occluded {
            trigger_idle_memory_reclaim();
        }
        self.throttle_lifecycle()
            .apply_occluded_event(&mut state.pacer, occluded, window)
    }

    #[cfg(test)]
    pub(crate) fn apply_occluded_event(
        &mut self,
        state: &mut PlatformState,
        occluded: bool,
    ) -> bool {
        self.apply_occluded_event_on_window(state, occluded, None)
    }

    fn drain_runtime_commands(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        self.drain_runtime_commands_with_outcome(state, window).0
    }

    fn drain_runtime_commands_with_outcome(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> (Flow, Option<bool>) {
        let (flow, explicit_visible, _) = self.drain_runtime_commands_inner(state, window, true);
        (flow, explicit_visible)
    }

    fn drain_runtime_commands_inner(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        allow_request_close: bool,
    ) -> (Flow, Option<bool>, bool) {
        struct SingleWindowLiveCommandAdapter<'a, A: Application> {
            runner: &'a mut WindowedRunner<A>,
            state: &'a mut PlatformState,
            window: &'a NativeWindow,
            outbound_drag: &'a mut Option<OutboundDragRequest>,
        }

        impl<A: Application> crate::window_host_core::WindowCommandHost
            for SingleWindowLiveCommandAdapter<'_, A>
        {
            fn drain_commands(&mut self) -> Vec<crate::WindowCommand> {
                self.runner.runtime.drain_window_commands()
            }

            fn begin_request_close(&mut self) -> crate::window_host_core::RequestCloseActionResult {
                let policy = self.runner.runtime.window_close_policy();
                let visible_count = usize::from(self.runner.residency.is_visible());
                let has_live_tray = self.runner.runtime.has_live_tray();
                match self.runner.residency.handle_close_request(
                    policy,
                    visible_count,
                    has_live_tray,
                ) {
                    crate::CloseAction::HideToTray => {
                        let _ = self.runner.deferred_reveal.cancel();
                        let _ = self.runner.deferred_hide.cancel();
                        self.window.set_visible(false);
                        self.state.pacer.set_visible(false);
                        self.runner.was_suspended = true;
                        crate::window_host_core::RequestCloseActionResult::HiddenToTray {
                            explicit_visible: Some(false),
                        }
                    }
                    crate::CloseAction::Exit => {
                        self.runner.destroy_vulkan();
                        crate::window_host_core::RequestCloseActionResult::Exit { exit_now: true }
                    }
                    crate::CloseAction::DispatchToApp => {
                        let outcome = self.runner.runtime.request_close_outcome();
                        self.state.pacer.note_activity(Instant::now());
                        crate::window_host_core::RequestCloseActionResult::Dispatched {
                            policy,
                            stopped: outcome.propagation == crate::Propagation::Stop,
                        }
                    }
                }
            }

            fn apply_fallback_close(&mut self) -> bool {
                self.runner.destroy_vulkan();
                true
            }

            fn dispatch_command(
                &mut self,
                cmd: crate::WindowCommand,
            ) -> crate::window_host_core::CommandStepOutcome {
                let window = self.window;
                let state = &mut *self.state;
                let outbound_drag = &mut *self.outbound_drag;
                let mut explicit_visible = None;
                let mut handled_close_or_hide = false;
                match cmd {
                    crate::WindowCommand::RequestClose => {}
                    crate::WindowCommand::StartDrag => {
                        let _ = window.drag_window();
                    }
                    crate::WindowCommand::Minimize => {
                        window.set_minimized(true);
                    }
                    crate::WindowCommand::ToggleMaximize => {
                        window.set_maximized(!window.is_maximized());
                    }
                    crate::WindowCommand::Close | crate::WindowCommand::ExitApp => {
                        self.runner.destroy_vulkan();
                        return crate::window_host_core::CommandStepOutcome::exit();
                    }
                    crate::WindowCommand::ShowSystemMenu { pos } => {
                        let os_scale = (window.scale_factor() as f32).max(0.5);
                        let ui_scale =
                            (self.runner.runtime.context().effective_scale() / os_scale).max(0.5);
                        let os_logical_pos = pos.map(|(x, y)| (x * ui_scale, y * ui_scale));
                        window.show_system_menu(os_logical_pos);
                    }
                    crate::WindowCommand::SetThrottlePolicy(policy) => {
                        state.pacer.set_throttle_policy(policy);
                    }
                    crate::WindowCommand::BeginExternalFileDrag(request) => {
                        *outbound_drag = Some(OutboundDragRequest {
                            payload: PlatformDragPayload::from_files(request.paths),
                            allow_copy: request.allow_copy,
                            allow_move: request.allow_move,
                            allow_link: request.allow_link,
                            excluded_hwnds: Vec::new(),
                        });
                    }
                    crate::WindowCommand::BeginExternalDrag(request) => {
                        *outbound_drag = Some(request);
                    }
                    crate::WindowCommand::SyncNativePopup { id, config } => {
                        if self.runner.popup_host.sync_popup(id, config).is_some() {
                            self.runner.pending_popup_syncs.push((id, config));
                        }
                    }
                    crate::WindowCommand::CloseNativePopup { id } => {
                        if self.runner.popup_host.close_popup(id).is_some() {
                            self.runner.pending_popup_closes.push(id);
                        }
                    }
                    crate::WindowCommand::OpenWindow(_) => {
                        eprintln!(
                            "[unbound-app] WindowCommand::OpenWindow requires MultiWindowCoordinator"
                        );
                    }
                    crate::WindowCommand::CloseWindow(target)
                    | crate::WindowCommand::CloseFloatingWindow(target) => {
                        handled_close_or_hide = true;
                        if target == WindowId(window.id().0 as u64) {
                            self.runner.destroy_vulkan();
                            return crate::window_host_core::CommandStepOutcome::exit();
                        }
                    }
                    crate::WindowCommand::SetImeCursorArea {
                        x,
                        y,
                        width,
                        height,
                    } => {
                        window.set_ime_cursor_area(
                            unbound_platform::PhysicalPosition::new(x, y),
                            unbound_platform::PhysicalSize::new(width, height),
                        );
                        self.runner
                            .ime_cursor_sync
                            .record_explicit((x, y, width, height));
                        self.runner.explicit_ime_area_set = true;
                    }
                    crate::WindowCommand::SetVisible(visible) => {
                        if !visible {
                            handled_close_or_hide = true;
                        }
                        explicit_visible = Some(visible);
                        if visible {
                            let _ = self.runner.deferred_hide.cancel();
                            if !self.runner.arm_deferred_reveal(state, window, false) {
                                window.set_visible(true);
                                state.pacer.set_visible(true);
                                self.runner.residency.set_visible(true);
                                self.runner.was_suspended = false;
                                self.runner.frame_dropped = true;
                                self.runner.runtime.invalidate();
                                state.pacer.request_immediate(Instant::now());
                                window.request_redraw();
                            }
                        } else {
                            let _ = self.runner.deferred_reveal.cancel();
                            let _ = self.runner.deferred_hide.cancel();
                            if self.runner.content_shield.is_active() {
                                self.runner.content_shield.on_immediate_cloak_hide();
                                window.set_dwm_cloaked(true);
                                window.set_needs_clean_present_before_uncloak(true);
                            }
                            window.set_visible(false);
                            state.pacer.set_visible(false);
                            self.runner.residency.set_visible(false);
                            self.runner.was_suspended = true;
                        }
                    }
                    crate::WindowCommand::HideAfterCleanPresent => {
                        handled_close_or_hide = true;
                        explicit_visible = Some(false);
                        if !self.runner.arm_deferred_hide(state, window) {
                            window.set_visible(false);
                            state.pacer.set_visible(false);
                            self.runner.residency.set_visible(false);
                            self.runner.was_suspended = true;
                        }
                    }
                    crate::WindowCommand::MinimizeAfterCleanPresent => {
                        if !self.runner.arm_deferred_minimize(state, window) {
                            self.runner
                                .throttle_lifecycle()
                                .apply_deferred_exit_completion(
                                    crate::DeferredHideTarget::Minimize,
                                    Some(state),
                                    None,
                                    Some(window),
                                );
                        }
                    }
                    crate::WindowCommand::HideAfterImmediateCloak => {
                        handled_close_or_hide = true;
                        explicit_visible = Some(false);
                        self.runner.throttle_lifecycle().apply_immediate_cloak_hide(
                            Some(state),
                            None,
                            Some(window),
                        );
                    }
                    crate::WindowCommand::SetContentShieldPolicy(policy) => {
                        self.runner.content_shield.set_policy(policy);
                        window.set_content_shield_policy(policy);
                    }
                    crate::WindowCommand::SetContentShieldActive {
                        active,
                        iconic_placeholder,
                    } => {
                        let image_count = self.runner.swapchain_image_count();
                        let pacer_suspended = state.pacer.is_suspended();
                        let _ = self
                            .runner
                            .throttle_lifecycle()
                            .apply_content_shield_active(
                                active,
                                iconic_placeholder,
                                image_count,
                                state.minimized,
                                state.occluded,
                                pacer_suspended,
                                Some(&mut state.pacer),
                                None,
                                Some(window),
                            );
                    }
                    crate::WindowCommand::SetContentShieldIconicSpec(spec) => {
                        self.runner.content_shield.set_iconic_spec(spec);
                        window.set_iconic_placeholder_spec(spec);
                        if self.runner.content_shield.is_active() {
                            window.invalidate_iconic_bitmaps();
                        }
                    }
                    crate::WindowCommand::ActivateForeground => {
                        let _ = self.runner.deferred_hide.cancel();
                        if !self.runner.deferred_reveal.note_activate_foreground() {
                            window.activate_foreground();
                        }
                    }
                    crate::WindowCommand::SetOuterPosition { x, y } => {
                        window.set_outer_position(x, y);
                    }
                    crate::WindowCommand::SetInnerSize { width, height } => {
                        window.set_inner_size(width, height);
                    }
                    crate::WindowCommand::SetOuterRect(rect) => {
                        window.set_outer_rect(rect);
                    }
                    crate::WindowCommand::SetMinSize(min_size) => {
                        window.set_min_size(min_size);
                    }
                    crate::WindowCommand::SetMaxSize(max_size) => {
                        window.set_max_size(max_size);
                    }
                    crate::WindowCommand::SetMaximized {
                        maximized,
                        normal_bounds,
                    } => {
                        window.set_maximized_with_bounds(maximized, normal_bounds);
                    }
                    crate::WindowCommand::SetAlwaysOnTop(topmost) => {
                        let effective = topmost && window.capabilities().supports_topmost;
                        window.set_always_on_top(effective);
                        self.runner.runtime.sync_window_always_on_top(effective);
                    }
                    crate::WindowCommand::SetWindowRegion(region) => {
                        window.set_window_region(region.as_ref());
                    }
                    crate::WindowCommand::SetFullscreen(fullscreen) => {
                        window.set_fullscreen(fullscreen);
                        self.runner
                            .runtime
                            .sync_window_fullscreen(window.is_fullscreen());
                    }
                    crate::WindowCommand::SetWindowFullscreen { id, fullscreen } => {
                        if id == WindowId(window.id().0 as u64) {
                            window.set_fullscreen(fullscreen);
                            self.runner
                                .runtime
                                .sync_window_fullscreen(window.is_fullscreen());
                        }
                    }
                    crate::WindowCommand::SetTaskbarProgress {
                        completed,
                        total,
                        state: progress_state,
                    } => {
                        if let Some(raw_window_handle::RawWindowHandle::Win32(handle)) =
                            unbound_platform::backend::raw_window_handle(window)
                        {
                            unbound_platform::set_taskbar_progress(
                                handle.hwnd.get(),
                                completed,
                                total,
                                progress_state,
                            );
                        }
                    }
                    crate::WindowCommand::OpenFloatingWindow { .. }
                    | crate::WindowCommand::OpenFloatingWindowWithTag { .. } => {
                        eprintln!(
                            "[unbound-app] WindowCommand::OpenFloatingWindow requires MultiWindowCoordinator"
                        );
                    }
                    crate::WindowCommand::UpdateFloatingPolicy { id, policy } => {
                        if id == WindowId(window.id().0 as u64) {
                            let caps = window.capabilities();
                            let eff = crate::effective_policy(policy, caps);
                            window.set_always_on_top(eff.always_on_top);
                            window.set_click_through(eff.click_through);
                            self.runner
                                .runtime
                                .sync_window_always_on_top(eff.always_on_top);
                        }
                    }
                    crate::WindowCommand::SetWindowVisibleNoActivate { id, visible } => {
                        if id == WindowId(window.id().0 as u64) {
                            window.set_visible_no_activate(visible);
                        }
                    }
                    crate::WindowCommand::SetWindowAlwaysOnTop { id, topmost } => {
                        if id == WindowId(window.id().0 as u64) {
                            let caps = window.capabilities();
                            let effective = topmost && caps.supports_topmost;
                            window.set_always_on_top(effective);
                            self.runner.runtime.sync_window_always_on_top(effective);
                        }
                    }
                    crate::WindowCommand::SetWindowClickThrough { id, click_through } => {
                        if id == WindowId(window.id().0 as u64) {
                            let caps = window.capabilities();
                            window.set_click_through(click_through && caps.supports_click_through);
                        }
                    }
                    crate::WindowCommand::SetWindowOuterRect { id, rect } => {
                        if id == WindowId(window.id().0 as u64)
                            && window.capabilities().supports_global_positioning
                        {
                            window.set_outer_rect(rect);
                        }
                    }
                    crate::WindowCommand::SnapFloatingWindow { .. } => {
                        eprintln!(
                            "[unbound-app] WindowCommand::SnapFloatingWindow requires MultiWindowCoordinator"
                        );
                    }
                    crate::WindowCommand::SetTargetVisualStealth { target, stealth } => {
                        if target == WindowId(window.id().0 as u64) {
                            window.set_visual_stealth(stealth);
                        } else {
                            eprintln!(
                                "[unbound-app] Cross-window visual stealth requires MultiWindowCoordinator"
                            );
                        }
                    }
                    crate::WindowCommand::SetTargetVisualOpacity { target, opacity } => {
                        if target == WindowId(window.id().0 as u64) {
                            window.set_visual_opacity(opacity);
                        } else {
                            eprintln!(
                                "[unbound-app] Cross-window visual opacity requires MultiWindowCoordinator"
                            );
                        }
                    }
                    crate::WindowCommand::SetTargetClickThrough {
                        target,
                        click_through,
                    } => {
                        if target == WindowId(window.id().0 as u64) {
                            let caps = window.capabilities();
                            window.set_click_through(click_through && caps.supports_click_through);
                        } else {
                            eprintln!(
                                "[unbound-app] Cross-window click-through requires MultiWindowCoordinator"
                            );
                        }
                    }
                    crate::WindowCommand::SyncDragProxyGhost { .. }
                    | crate::WindowCommand::SyncDragProxyComposite { .. }
                    | crate::WindowCommand::CloseDragProxyGhost
                    | crate::WindowCommand::SetTargetOuterPosition { .. }
                    | crate::WindowCommand::SetTargetVisible { .. }
                    | crate::WindowCommand::ActivateTargetWindow { .. }
                    | crate::WindowCommand::HideTargetAfterImmediateCloak { .. }
                    | crate::WindowCommand::SetTargetContentShieldPolicy { .. }
                    | crate::WindowCommand::SetTargetContentShieldActive { .. } => {
                        eprintln!(
                            "[unbound-app] Cross-window commands require MultiWindowCoordinator"
                        );
                    }
                }
                crate::window_host_core::CommandStepOutcome {
                    exit: false,
                    handled_close_or_hide,
                    explicit_visible,
                    stop_draining: false,
                }
            }
        }

        let mut outbound_drag = None;
        let dispatch_outcome = {
            let mut adapter = SingleWindowLiveCommandAdapter {
                runner: self,
                state,
                window,
                outbound_drag: &mut outbound_drag,
            };
            crate::window_host_core::dispatch_window_commands(&mut adapter, allow_request_close)
        };
        if dispatch_outcome.should_exit {
            return (Flow::Exit, dispatch_outcome.explicit_visible, true);
        }
        if let Some(request) = outbound_drag {
            let _ = self.runtime.handoff_pointer_to_outbound_drag();
            let feedback_log =
                std::rc::Rc::new(std::cell::RefCell::new(Vec::<ExternalDragFeedback>::new()));
            let feedback_sink = std::rc::Rc::clone(&feedback_log);
            let outcome = match begin_outbound_drag(
                &request,
                Some(Box::new(move |fb| {
                    feedback_sink.borrow_mut().push(fb);
                })),
            ) {
                Ok(outcome) => outcome,
                Err(error) => {
                    eprintln!("[unbound-app] Outbound native drag failed: {error:?}");
                    OutboundFileDragOutcome::Cancelled
                }
            };
            for fb in feedback_log.borrow_mut().drain(..) {
                let _ = self.runtime.notify_external_drag_feedback(fb);
            }
            let _ = self.runtime.notify_external_file_drag_finished(outcome);
            state.pacer.note_activity(Instant::now());
            window.request_redraw();
        }
        let desired_cursor = crate::cursor_icon_from_kind(self.runtime.cursor());
        if window.current_cursor() != desired_cursor {
            window.set_cursor(desired_cursor);
        }
        (
            Flow::Continue,
            dispatch_outcome.explicit_visible,
            dispatch_outcome.handled_close_or_hide,
        )
    }

    fn queue_tray_menu_sync(
        &mut self,
        visible: Option<bool>,
        outer_rect: Option<ScreenRect>,
        request_redraw: bool,
    ) {
        let Some(win_id) = self.tray_menu_host.prewarmed_window_id() else {
            return;
        };
        match &mut self.pending_tray_menu_sync {
            Some((existing_id, sync)) if *existing_id == win_id => {
                if visible.is_some() {
                    sync.visible = visible;
                }
                if outer_rect.is_some() {
                    sync.outer_rect = outer_rect;
                }
                sync.topmost = Some(true);
                sync.click_through = Some(false);
                sync.request_redraw |= request_redraw;
            }
            slot => {
                *slot = Some((
                    win_id,
                    FloatingLiveSync {
                        visible,
                        topmost: Some(true),
                        click_through: Some(false),
                        visual_stealth: None,
                        visual_alpha: None,
                        outer_rect,
                        fullscreen: None,
                        request_redraw,
                    },
                ));
            }
        }
    }

    fn hide_tray_menu_window(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        window.set_visible(false);
        state.visible = false;
        state.pacer.set_visible(false);
        self.tray_menu_shown = false;
        self.tray_menu_last_rect = None;
        self.tray_menu_last_surface_ctx = None;
        self.tray_menu_dirty = false;
    }

    fn drain_custom_tray_menu_requests_live(&mut self) {
        let requests = self.runtime.drain_custom_menu_requests();
        if requests.is_empty() {
            return;
        }
        for request in requests {
            let scale_factor = request.anchor.scale_factor;
            let _ = self.refresh_theme_driver_for_tray();
            let result = {
                let host_rc = self.runtime.tray_host_handle();
                let host = host_rc.borrow();
                let surface_ctx = self.runtime.context().surface_context();
                let text_engine = self.runtime.text_engine_mut();
                let theme_driver = &self.theme_driver;
                let tray_menu_surface = &mut self.tray_menu_surface;
                self.tray_menu_host.present_request(
                    &host,
                    request,
                    |popup_rect, menu_desc, theme| {
                        let Some(surface) = tray_menu_surface.as_mut() else {
                            return Err("prewarmed tray menu surface not ready".to_owned());
                        };
                        let initial_state = ContextMenuState::new();
                        let (glyph_cache, icon_atlas, clock) = surface.caches_and_clock_mut();
                        let frame = TrayCustomMenuHost::build_render_frame_for(
                            menu_desc,
                            &initial_state,
                            theme,
                            surface_ctx,
                            scale_factor,
                            text_engine,
                            glyph_cache,
                            icon_atlas,
                            clock,
                        );
                        let (theme_lut, _) = theme_driver.lut_for_tray_theme(theme);
                        surface.render_frame(&frame, &theme_lut, popup_rect)
                    },
                )
            };
            if let TrayCustomMenuPresentResult::PresentedCustom { popup_rect } = result {
                self.tray_menu_dirty = true;
                self.tray_menu_shown = false;
                self.tray_menu_last_rect = None;
                self.queue_tray_menu_sync(None, Some(popup_rect), true);
            }
        }
    }

    fn render_active_tray_menu_surface(&mut self) -> Result<bool, String> {
        let Some(popup_rect) = self.tray_menu_host.active_popup_rect() else {
            return Ok(false);
        };
        let _ = self.refresh_theme_driver_for_tray();
        let Some(surface) = self.tray_menu_surface.as_mut() else {
            return Err("tray menu surface unavailable".to_owned());
        };
        let surface_ctx = self.runtime.context().surface_context();
        let text_engine = self.runtime.text_engine_mut();
        let (glyph_cache, icon_atlas, clock) = surface.caches_and_clock_mut();
        let Some(frame) = self.tray_menu_host.build_render_frame(
            surface_ctx,
            text_engine,
            glyph_cache,
            icon_atlas,
            clock,
        ) else {
            return Ok(false);
        };
        let (theme_lut, is_dark) = self.theme_driver.lut_for_tray_theme(frame.theme);
        surface.render_frame(&frame, &theme_lut, popup_rect)?;
        self.tray_menu_last_surface_ctx = Some(surface_ctx);
        Ok(is_dark)
    }

    fn drain_tray_and_sync_residency(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> Flow {
        self.drain_custom_tray_menu_requests_live();
        let (tray_dirty, tray_events) = self.runtime.drain_tray_events_with_list();
        self.runtime.report_tray_heartbeats();
        let saw_activated = tray_events
            .iter()
            .any(|ev| matches!(ev, unbound_platform::TrayEvent::Activated { .. }));

        let (flow, explicit_visible) =
            if tray_dirty != crate::DirtyFlags::NONE || !tray_events.is_empty() {
                self.drain_runtime_commands_with_outcome(state, window)
            } else {
                (Flow::Continue, None)
            };
        if flow == Flow::Exit {
            return Flow::Exit;
        }

        if saw_activated && explicit_visible != Some(false) {
            if self.deferred_hide.cancel() {
                window.activate_foreground();
                state.pacer.request_immediate(Instant::now());
                window.request_redraw();
            } else if !self.deferred_reveal.is_pending()
                && self
                    .residency
                    .should_restore_on_tray_activate(self.runtime.window_close_policy())
            {
                self.residency.set_visible(false);
                let _ = self.arm_deferred_reveal(state, window, true);
            }
        }

        if self.should_exit_zombie_now() {
            self.destroy_vulkan();
            return Flow::Exit;
        }

        Flow::Continue
    }

    fn drain_runtime_commands_headless(
        &mut self,
        state: &mut PlatformState,
    ) -> (bool, Option<bool>) {
        let (should_exit, explicit_visible, _) =
            self.drain_runtime_commands_headless_inner(state, true);
        (should_exit, explicit_visible)
    }

    fn drain_runtime_commands_headless_inner(
        &mut self,
        state: &mut PlatformState,
        allow_request_close: bool,
    ) -> (bool, Option<bool>, bool) {
        struct SingleWindowHeadlessCommandAdapter<'a, A: Application> {
            runner: &'a mut WindowedRunner<A>,
            state: &'a mut PlatformState,
        }

        impl<A: Application> crate::window_host_core::WindowCommandHost
            for SingleWindowHeadlessCommandAdapter<'_, A>
        {
            fn drain_commands(&mut self) -> Vec<crate::WindowCommand> {
                self.runner.runtime.drain_window_commands()
            }

            fn begin_request_close(&mut self) -> crate::window_host_core::RequestCloseActionResult {
                let policy = self.runner.runtime.window_close_policy();
                let visible_count = usize::from(self.runner.residency.is_visible());
                let has_live_tray = self.runner.runtime.has_live_tray();
                match self.runner.residency.handle_close_request(
                    policy,
                    visible_count,
                    has_live_tray,
                ) {
                    crate::CloseAction::HideToTray => {
                        let _ = self.runner.deferred_reveal.cancel();
                        let _ = self.runner.deferred_hide.cancel();
                        self.state.pacer.set_visible(false);
                        self.runner.was_suspended = true;
                        crate::window_host_core::RequestCloseActionResult::HiddenToTray {
                            explicit_visible: Some(false),
                        }
                    }
                    crate::CloseAction::Exit => {
                        self.runner.runtime.invoke_on_app_exit();
                        crate::window_host_core::RequestCloseActionResult::Exit { exit_now: true }
                    }
                    crate::CloseAction::DispatchToApp => {
                        let outcome = self.runner.runtime.request_close_outcome();
                        crate::window_host_core::RequestCloseActionResult::Dispatched {
                            policy,
                            stopped: outcome.propagation == crate::Propagation::Stop,
                        }
                    }
                }
            }

            fn apply_fallback_close(&mut self) -> bool {
                self.runner.runtime.invoke_on_app_exit();
                true
            }

            fn dispatch_command(
                &mut self,
                cmd: crate::WindowCommand,
            ) -> crate::window_host_core::CommandStepOutcome {
                let mut explicit_visible = None;
                let mut handled_close_or_hide = false;
                match cmd {
                    crate::WindowCommand::Close
                    | crate::WindowCommand::ExitApp
                    | crate::WindowCommand::CloseWindow(_)
                    | crate::WindowCommand::CloseFloatingWindow(_) => {
                        self.runner.runtime.invoke_on_app_exit();
                        return crate::window_host_core::CommandStepOutcome::exit();
                    }
                    crate::WindowCommand::SetVisible(visible) => {
                        let _ = self.runner.deferred_hide.cancel();
                        explicit_visible = Some(visible);
                        if visible {
                            if self.runner.content_shield.requires_cloak_before_reveal() {
                                let now = Instant::now();
                                let non_min = self.runner.residency.is_visible()
                                    || self.runner.content_shield.needs_swapchain_recreate();
                                let count = self.runner.swapchain_image_count();
                                self.runner
                                    .content_shield
                                    .arm_cloak_before_reveal(now, count, non_min);
                                if self.runner.content_shield.needs_swapchain_recreate() {
                                    self.runner.swapchain_dirty = true;
                                }
                                let _ = self
                                    .runner
                                    .deferred_reveal
                                    .request_cloaked_reveal(false, true);
                            }
                            self.state.pacer.set_visible(true);
                            self.state.pacer.set_occluded(false);
                            self.state.pacer.set_minimized(false);
                            self.state.pacer.request_immediate(Instant::now());
                            self.runner.residency.set_visible(true);
                            self.runner.was_suspended = false;
                            self.runner.frame_dropped = true;
                            self.runner.runtime.invalidate();
                        } else {
                            let _ = self.runner.deferred_reveal.cancel();
                            handled_close_or_hide = true;
                            if self.runner.content_shield.is_active() {
                                self.runner.content_shield.on_immediate_cloak_hide();
                            }
                            self.state.pacer.set_visible(false);
                            self.runner.residency.set_visible(false);
                            self.runner.was_suspended = true;
                        }
                    }
                    crate::WindowCommand::HideAfterCleanPresent => {
                        handled_close_or_hide = true;
                        explicit_visible = Some(false);
                        let currently_visible = self.runner.residency.is_visible();
                        if !self.runner.throttle_lifecycle().arm_deferred_hide(
                            currently_visible,
                            Instant::now(),
                            &mut self.state.pacer,
                            None,
                            None,
                        ) {
                            self.state.pacer.set_visible(false);
                            self.runner.residency.set_visible(false);
                            self.runner.was_suspended = true;
                        }
                    }
                    crate::WindowCommand::MinimizeAfterCleanPresent => {
                        let currently_visible = self.runner.residency.is_visible();
                        if !self.runner.throttle_lifecycle().arm_deferred_minimize(
                            currently_visible,
                            Instant::now(),
                            &mut self.state.pacer,
                            None,
                            None,
                        ) {
                            self.runner
                                .throttle_lifecycle()
                                .apply_deferred_exit_completion(
                                    crate::DeferredHideTarget::Minimize,
                                    Some(self.state),
                                    None,
                                    None,
                                );
                        }
                    }
                    crate::WindowCommand::HideAfterImmediateCloak => {
                        handled_close_or_hide = true;
                        explicit_visible = Some(false);
                        self.runner.throttle_lifecycle().apply_immediate_cloak_hide(
                            Some(self.state),
                            None,
                            None,
                        );
                    }
                    crate::WindowCommand::SetContentShieldPolicy(policy) => {
                        self.runner.content_shield.set_policy(policy);
                    }
                    crate::WindowCommand::SetContentShieldActive {
                        active,
                        iconic_placeholder,
                    } => {
                        let image_count = self.runner.swapchain_image_count();
                        let pacer_suspended = self.state.pacer.is_suspended();
                        let _ = self
                            .runner
                            .throttle_lifecycle()
                            .apply_content_shield_active(
                                active,
                                iconic_placeholder,
                                image_count,
                                self.state.minimized,
                                self.state.occluded,
                                pacer_suspended,
                                Some(&mut self.state.pacer),
                                None,
                                None,
                            );
                    }
                    crate::WindowCommand::SetContentShieldIconicSpec(spec) => {
                        self.runner.content_shield.set_iconic_spec(spec);
                    }
                    crate::WindowCommand::ActivateForeground => {
                        let _ = self.runner.deferred_hide.cancel();
                    }
                    crate::WindowCommand::SetThrottlePolicy(policy) => {
                        self.state.pacer.set_throttle_policy(policy);
                    }
                    _ => {}
                }
                crate::window_host_core::CommandStepOutcome {
                    exit: false,
                    handled_close_or_hide,
                    explicit_visible,
                    stop_draining: false,
                }
            }
        }

        let mut adapter = SingleWindowHeadlessCommandAdapter {
            runner: self,
            state,
        };
        let outcome =
            crate::window_host_core::dispatch_window_commands(&mut adapter, allow_request_close);
        (
            outcome.should_exit,
            outcome.explicit_visible,
            outcome.handled_close_or_hide,
        )
    }

    pub fn handle_close_requested_headless(&mut self, state: &mut PlatformState) -> bool {
        let policy = self.runtime.window_close_policy();
        let visible_count = usize::from(self.residency.is_visible());
        let has_live_tray = self.runtime.has_live_tray();
        match self
            .residency
            .handle_close_request(policy, visible_count, has_live_tray)
        {
            crate::CloseAction::HideToTray => {
                let _ = self.deferred_reveal.cancel();
                let _ = self.deferred_hide.cancel();
                state.pacer.set_visible(false);
                self.was_suspended = true;
                false
            }
            crate::CloseAction::Exit => {
                self.runtime.invoke_on_app_exit();
                true
            }
            crate::CloseAction::DispatchToApp => {
                let outcome = self.runtime.request_close_outcome();
                let (should_exit, _, handled_close_or_hide) =
                    self.drain_runtime_commands_headless_inner(state, false);
                if should_exit {
                    self.runtime.invoke_on_app_exit();
                    return true;
                }
                if policy == crate::WindowClosePolicy::ExitOnLastWindow
                    && outcome.propagation != crate::Propagation::Stop
                    && !handled_close_or_hide
                {
                    self.runtime.invoke_on_app_exit();
                    return true;
                }
                let zombie_exit = self.should_exit_zombie_now();
                if zombie_exit {
                    self.runtime.invoke_on_app_exit();
                }
                zombie_exit
            }
        }
    }

    pub fn step_tray_residency_headless(&mut self, state: &mut PlatformState) -> bool {
        let (_, tray_events) = self.runtime.drain_tray_events_with_list();
        self.runtime.report_tray_heartbeats();
        let saw_activated = tray_events
            .iter()
            .any(|ev| matches!(ev, unbound_platform::TrayEvent::Activated { .. }));

        let (should_exit, explicit_visible) = self.drain_runtime_commands_headless(state);
        if should_exit {
            return true;
        }

        if saw_activated
            && explicit_visible != Some(false)
            && self
                .residency
                .should_restore_on_tray_activate(self.runtime.window_close_policy())
        {
            state.pacer.set_visible(true);
            self.was_suspended = false;
            self.frame_dropped = true;
            self.runtime.invalidate();
        }

        let zombie_exit = self.should_exit_zombie_now();
        if zombie_exit {
            self.runtime.invoke_on_app_exit();
        }
        zombie_exit
    }

    pub fn step_custom_tray_menu_headless(
        &mut self,
        prepare_ok: bool,
    ) -> Vec<TrayCustomMenuPresentResult> {
        let requests = self.runtime.drain_custom_menu_requests();
        let mut results = Vec::with_capacity(requests.len());
        let host = self.runtime.tray_host();
        for request in requests {
            let res =
                self.tray_menu_host
                    .present_request(&host, request, |_rect, _desc, _theme| {
                        if prepare_ok {
                            Ok(())
                        } else {
                            Err("headless tray menu surface prepare failed".to_owned())
                        }
                    });
            results.push(res);
        }
        results
    }

    #[must_use]
    pub const fn tray_menu_host(&self) -> &TrayCustomMenuHost {
        &self.tray_menu_host
    }

    pub fn tray_menu_host_mut(&mut self) -> &mut TrayCustomMenuHost {
        &mut self.tray_menu_host
    }

    pub fn handle_tray_menu_key_headless(
        &mut self,
        key: ContextKey,
    ) -> Option<unbound_platform::TrayMenuId> {
        let host = self.runtime.tray_host();
        self.tray_menu_host.handle_key(&host, key)
    }

    pub fn handle_tray_menu_click_headless(
        &mut self,
        logical_pos: Vec2,
    ) -> Option<unbound_platform::TrayMenuId> {
        let host = self.runtime.tray_host();
        self.tray_menu_host.handle_pointer_click(&host, logical_pos)
    }

    fn process_external_texture_ops(&mut self, ops: Vec<ExternalTextureOp>, window: &NativeWindow) {
        let _ = self
            .gpu_ops_context()
            .process_external_texture_ops(ops, window);
    }

    fn process_managed_external_texture_ops(
        &mut self,
        ops: Vec<ManagedExternalTextureOp>,
        window: &NativeWindow,
    ) {
        let _ = self
            .gpu_ops_context()
            .process_managed_external_texture_ops(ops, window);
    }

    fn process_video_surface_ops(
        &mut self,
        ops: Vec<VideoSurfaceOp>,
        texture_blurs: &mut [crate::TextureBlurRequest],
        window: &NativeWindow,
    ) {
        let _ = self
            .gpu_ops_context()
            .process_video_surface_ops(ops, Some(texture_blurs), window);
    }

    fn process_texture_blurs(
        &mut self,
        requests: &[crate::TextureBlurRequest],
        window: &NativeWindow,
    ) -> bool {
        self.gpu_ops_context()
            .process_texture_blurs(requests, window)
    }

    fn sync_custom_viewports(
        &mut self,
        entries: &[crate::CustomViewportFrameEntry],
        window: &NativeWindow,
    ) -> bool {
        self.gpu_ops_context()
            .sync_custom_viewports(entries, window)
    }

    fn process_bc7_ops(&mut self, ops: Vec<Bc7GpuOp>, window: &NativeWindow) {
        self.gpu_ops_context().process_bc7_ops(ops, window, true);
    }

    fn process_tile_atlas_ops(&mut self, ops: Vec<TileAtlasOp>, window: &NativeWindow) {
        self.gpu_ops_context().process_tile_atlas_ops(ops, window);
    }

    fn sync_devtools_window_lifecycle(&mut self) {
        if !self.runtime.devtools_wants_undocked_window() {
            self.devtools_window_pending = false;
            if let Some(mut surf) = self.devtools_window.take() {
                surf.wait_all_in_flight_and_unbind_preview();
                let wid = surf.window_id();
                #[cfg(feature = "control-plane")]
                if let Some(gw) = self.control_gateway.as_ref() {
                    gw.unbind_undocked_devtools_host(wid.0);
                }
                surf.destroy();
                self.pending_devtools_close = Some(wid);
                self.runtime.reset_undocked_devtools_accessibility();
            }
        }
    }

    fn destroy_vulkan(&mut self) {
        self.runtime.invoke_on_app_exit();
        self.theme_editor_window_pending = false;
        if let Some(editor_surface) = self.theme_editor_window.take() {
            let wid = editor_surface.window_id();
            editor_surface.destroy();
            self.pending_theme_editor_close = Some(wid);
        }
        self.release_theme_editor_force_active();
        self.devtools_window_pending = false;
        if let Some(mut devtools_surface) = self.devtools_window.take() {
            devtools_surface.wait_all_in_flight_and_unbind_preview();
            let wid = devtools_surface.window_id();
            #[cfg(feature = "control-plane")]
            if let Some(gw) = self.control_gateway.as_ref() {
                gw.unbind_undocked_devtools_host(wid.0);
            }
            devtools_surface.destroy();
            self.pending_devtools_close = Some(wid);
            self.runtime.reset_undocked_devtools_accessibility();
        }
        if let Some(tray_surface) = self.tray_menu_surface.take() {
            tray_surface.destroy();
        }
        self.tray_menu_host.dismiss();
        self.pending_tray_menu_sync = None;
        self.tray_menu_shown = false;
        self.tray_menu_last_rect = None;
        self.tray_menu_dirty = false;
        if let Some(renderer) = self.renderer.as_mut() {
            let _ = renderer.wait_all_in_flight_and_unbind_preview();
            self.runtime.clear_bound_frame_preview_slots();
            let gpu = renderer.shared_gpu();
            let _ = self
                .runtime
                .render_captures_mut()
                .on_window_closed(Some(&gpu));
        } else {
            self.runtime.clear_bound_frame_preview_slots();
            let _ = self.runtime.render_captures_mut().on_window_closed(None);
        }
        self.atlases = None;
        let mut swapchain = self.swapchain.take();
        let mut surface = self.surface.take();
        self.gpu_ops_context().destroy_window_vulkan(
            &mut swapchain,
            &mut surface,
            VulkanWaitStrategy::DeviceWaitIdle,
        );
    }

    fn recover_gpu_or_trip_breaker(&mut self, window: &NativeWindow, detail: &str) -> Flow {
        let frame = self.runtime.frame_count();
        log::error!("[unbound-app] Single-window GPU device lost (frame={frame}): {detail}");
        let gpu_report = unbound_gpu::DeviceLostReport::capture();
        crate::crash::GLOBAL_FLIGHT_RECORDER.sync_gpu_report(gpu_report);
        crate::crash::record_breadcrumb(
            frame,
            "gpu_recovery",
            format!("single_window_device_lost ({detail}) | {gpu_report}"),
        );
        if self.gpu_recovery_breaker.record_failure(Instant::now()) {
            let failures = self.gpu_recovery_breaker.consecutive_failures();
            let _ = crate::crash::report_runtime_fault(
                crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                    consecutive_failures: failures,
                },
                format!("GPU device lost {failures} consecutive times; halting recovery."),
                format!("{detail} | frame={frame}"),
            );
            return Flow::Exit;
        }
        if let Err((summary, unrecoverable_detail)) = self.recover_gpu(window) {
            let failures = self.gpu_recovery_breaker.consecutive_failures().max(1);
            let _ = crate::crash::report_runtime_fault(
                crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                    consecutive_failures: failures,
                },
                summary,
                format!("{unrecoverable_detail} | origin: {detail} frame={frame}"),
            );
            return Flow::Exit;
        }
        if self.renderer.is_none() && self.gpu_recovery_breaker.record_failure(Instant::now()) {
            let failures = self.gpu_recovery_breaker.consecutive_failures();
            let _ = crate::crash::report_runtime_fault(
                crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                    consecutive_failures: failures,
                },
                format!("GPU recovery failed after {failures} attempts."),
                detail,
            );
            return Flow::Exit;
        }
        Flow::Continue
    }

    pub(crate) fn invalidate_gpu_state_for_device_lost(&mut self) {
        self.external_gpu_slots.clear();
        self.bound_snapshots.clear();
        self.runtime.on_snapshot_pool_device_lost();
        self.blur_tracker = unbound_gpu::TextureBlurSlotTracker::new();
        self.bc7_fallback_pages.clear();
        self.bc7_fallback_standalone.clear();
        self.runtime.clear_deferred_gpu_queues();
        self.runtime
            .asset_hub_mut()
            .invalidate_all_external_textures();
        self.runtime.asset_hub_mut().invalidate_all_video_surfaces();
        self.runtime.invalidate_all_viewport_slots();
        self.runtime.asset_hub_mut().invalidate_all_bc7_pages();
        self.runtime.asset_hub_mut().invalidate_all_tile_atlas();
        self.runtime.asset_hub_mut().invalidate_all_rgba_atlas();
        self.runtime.asset_hub_mut().set_bc7_gpu_backed(false);
        self.runtime
            .asset_hub_mut()
            .set_tile_atlas_gpu_backed(false);
        self.runtime.asset_hub_mut().set_gpu_device_luid(None);
        self.theme_driver.invalidate_uploaded();
        let _ = self.runtime.render_captures_mut().on_device_lost(None);
        self.runtime.clear_icon_atlas();
        self.runtime.request_full_rebuild();
    }

    fn recover_gpu(&mut self, window: &NativeWindow) -> Result<(), (String, String)> {
        let _heartbeat_guard =
            unbound_platform::MainLoopHeartbeat::global().enter_gpu_recovery_guard();
        if detect_rtss_vulkan_layer_loaded() {
            self.theme_editor_window_pending = false;
            if let Some(editor_surface) = self.theme_editor_window.take() {
                let wid = editor_surface.window_id();
                std::mem::forget(editor_surface);
                self.pending_theme_editor_close = Some(wid);
            }
            self.release_theme_editor_force_active();
            self.devtools_window_pending = false;
            if let Some(devtools_surface) = self.devtools_window.take() {
                let wid = devtools_surface.window_id();
                #[cfg(feature = "control-plane")]
                if let Some(gw) = self.control_gateway.as_ref() {
                    gw.unbind_undocked_devtools_host(wid.0);
                }
                std::mem::forget(devtools_surface);
                self.pending_devtools_close = Some(wid);
                self.runtime.reset_undocked_devtools_accessibility();
            }
            self.runtime.clear_bound_frame_preview_slots();
            if let Some(tray_surface) = self.tray_menu_surface.take() {
                std::mem::forget(tray_surface);
            }
            if let Some(prewarmed_win) = self.tray_menu_host.prewarmed_window_id() {
                self.pending_tray_menu_close = Some(prewarmed_win);
                let _ = self.tray_menu_host.unbind_prewarmed_window(prewarmed_win);
            } else {
                self.tray_menu_host.dismiss();
            }
            self.pending_tray_menu_sync = None;
            self.tray_menu_shown = false;
            self.tray_menu_last_rect = None;
            self.tray_menu_dirty = false;
            self.invalidate_gpu_state_for_device_lost();
            if let Some(renderer) = self.renderer.take() {
                renderer.gpu.abandon_after_device_lost();
                std::mem::forget(renderer);
            }
            if let Some(swapchain) = self.swapchain.take() {
                std::mem::forget(swapchain);
            }
            let _ = self.surface.take();
            if let Some(atlases) = self.atlases.take() {
                std::mem::forget(atlases);
            }
            let frame = self.runtime.frame_count();
            let (summary, detail) = crate::multi_window::rtss_recovery_abort_messages(None);
            log::error!("[unbound-app] {summary} ({detail})");
            crate::crash::record_breadcrumb(frame, "gpu_recovery", "abort_rtss_layer_conflict");
            return Err((summary, detail));
        }
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.gpu.mark_device_lost();
        }
        self.theme_editor_window_pending = false;
        if let Some(editor_surface) = self.theme_editor_window.take() {
            let wid = editor_surface.window_id();
            editor_surface.destroy();
            self.pending_theme_editor_close = Some(wid);
        }
        self.release_theme_editor_force_active();
        self.devtools_window_pending = false;
        if let Some(mut devtools_surface) = self.devtools_window.take() {
            devtools_surface.wait_all_in_flight_and_unbind_preview();
            let wid = devtools_surface.window_id();
            #[cfg(feature = "control-plane")]
            if let Some(gw) = self.control_gateway.as_ref() {
                gw.unbind_undocked_devtools_host(wid.0);
            }
            devtools_surface.destroy();
            self.pending_devtools_close = Some(wid);
            self.runtime.reset_undocked_devtools_accessibility();
        }
        self.runtime.clear_bound_frame_preview_slots();
        if let Some(tray_surface) = self.tray_menu_surface.take() {
            tray_surface.destroy();
        }
        if let Some(prewarmed_win) = self.tray_menu_host.prewarmed_window_id() {
            self.pending_tray_menu_close = Some(prewarmed_win);
            let _ = self.tray_menu_host.unbind_prewarmed_window(prewarmed_win);
        } else {
            self.tray_menu_host.dismiss();
        }
        self.pending_tray_menu_sync = None;
        self.tray_menu_shown = false;
        self.tray_menu_last_rect = None;
        self.tray_menu_dirty = false;
        self.invalidate_gpu_state_for_device_lost();
        let renderer = self.renderer.take();
        let swapchain = self.swapchain.take();
        let surface = self.surface.take();
        self.atlases = None;
        let old_gpu = if let Some(renderer) = renderer {
            let gpu = Arc::clone(&renderer.gpu);
            gpu.mark_device_lost();
            if let Some(swapchain) = swapchain {
                swapchain.destroy(&gpu);
            }
            if let Some(surface) = surface {
                surface.destroy(&gpu);
            }
            renderer.destroy();
            Some(gpu)
        } else {
            None
        };

        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        let policy = crate::multi_window::conservative_recovery_policy();
        let requested_alpha = self.surface_alpha;
        let sync_mode = self
            .runtime
            .context()
            .frame_pacing_config()
            .present_sync_mode;

        let recovered = crate::multi_window::run_gpu_recovery_gate(
            old_gpu,
            false,
            |owned| {
                owned.destroy_after_device_lost();
            },
            || {
                let instance_extensions = window_instance_extensions(window)
                    .map_err(|error| format!("GPU recovery cannot continue: {error}"))?;
                let device_config = crate::multi_window::conservative_recovery_gpu_config(
                    instance_extensions,
                    None,
                );
                let existing_dcomp_controller = self.dcomp_controller.clone();
                let allow_win32_dcomp = self.win32_dcomp_window_enabled;
                recover_with(policy, || {
                    let gpu = Gpu::new(device_config.clone())?;
                    let surface = match window.create_vulkan_surface(&gpu) {
                        Ok(s) => s,
                        Err(err) => {
                            gpu.destroy();
                            return Err(err);
                        }
                    };
                    if gpu.is_software_rasterizer() {
                        window.set_dwm_frame_extension_disabled(true);
                    }
                    let composite_alpha = resolve_composite_alpha(requested_alpha, &surface, &gpu);
                    let present = crate::multi_window::build_present_config(
                        &gpu.enabled_device_extensions,
                        sync_mode,
                        composite_alpha,
                        window.resize_anchor(),
                    );
                    let (swapchain, _dcomp_controller) =
                        match crate::win32_dcomp_bridge::create_swapchain_with_dcomp_hook(
                            &gpu,
                            &surface,
                            window,
                            width,
                            height,
                            &present,
                            allow_win32_dcomp,
                            existing_dcomp_controller.clone(),
                        ) {
                            Ok(result) => result,
                            Err(err) => {
                                surface.destroy(&gpu);
                                gpu.destroy();
                                return Err(err);
                            }
                        };
                    let mut renderer = match Renderer::new(gpu, width, height) {
                        Ok(r) => r,
                        Err(err) => {
                            return Err(err);
                        }
                    };
                    let atlases = match AtlasSet::new(&renderer.gpu, 64) {
                        Ok(a) => Arc::new(a),
                        Err(err) => {
                            swapchain.destroy(&renderer.gpu);
                            surface.destroy(&renderer.gpu);
                            renderer.destroy();
                            return Err(err);
                        }
                    };
                    if let Err(err) = renderer.install_atlases(atlases.clone()) {
                        drop(atlases);
                        swapchain.destroy(&renderer.gpu);
                        surface.destroy(&renderer.gpu);
                        renderer.destroy();
                        return Err(err);
                    }
                    let premultiplied = composite_alpha == CompositeAlphaMode::PreMultiplied;
                    Ok((renderer, swapchain, surface, atlases, premultiplied))
                })
                .map_err(|e| format!("{e:?}"))
            },
        );

        match recovered {
            Ok(((mut renderer, swapchain, surface, atlases, premultiplied), attempts)) => {
                log::warn!("[unbound-app] GPU recovered successfully after {attempts} attempt(s).");
                crate::multi_window::record_gpu_runtime_metadata(
                    renderer.gpu.device_name(),
                    detect_rtss_vulkan_layer_loaded(),
                );
                crate::crash::record_breadcrumb(
                    self.runtime.frame_count(),
                    "gpu_recovery",
                    "single_window_recovered",
                );
                self.runtime.on_snapshot_pool_device_recovered();
                renderer.demote_video_upload_to_async_staging();
                let video_tier = renderer.video_upload_capabilities().active_tier;
                self.runtime
                    .asset_hub_mut()
                    .set_video_upload_tier(video_tier);
                let bc7_caps = renderer.compressed_texture_capabilities();
                self.runtime.asset_hub_mut().set_bc7_capabilities(bc7_caps);
                self.runtime.asset_hub_mut().set_bc7_gpu_backed(true);
                self.runtime.asset_hub_mut().set_tile_atlas_gpu_backed(true);
                self.runtime
                    .asset_hub_mut()
                    .set_gpu_device_luid(renderer.device_luid().map(|luid| luid.bytes));
                self.renderer = Some(renderer);
                self.dcomp_controller = swapchain.dcomp_controller();
                self.swapchain = Some(swapchain);
                self.surface = Some(surface);
                self.atlases = Some(atlases);
                self.register_all_viewport_passes();
                self.runtime.set_premultiplied_surface(premultiplied);
                self.swapchain_dirty = true;
                self.frame_dropped = true;
                self.theme_driver.invalidate_uploaded();
                self.sync_theme(window);
                self.runtime.clear_icon_atlas();
                self.runtime.request_full_rebuild();
                window.request_redraw();
            }
            Err(crate::multi_window::SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                summary,
                detail,
            }) => {
                log::error!("[unbound-app] {summary} ({detail})");
                crate::crash::record_breadcrumb(
                    self.runtime.frame_count(),
                    "gpu_recovery",
                    "circuit_breaker_aborted",
                );
                return Err((summary, detail));
            }
            Err(crate::multi_window::SharedGpuRecoveryError::RecoverableFailed(err)) => {
                log::error!("[unbound-app] GPU recovery failed: {err}");
            }
        }
        Ok(())
    }
}

const fn is_internal_drag_kind(kind: unbound_workspace::ActiveDragKind) -> bool {
    !matches!(
        kind,
        unbound_workspace::ActiveDragKind::None
            | unbound_workspace::ActiveDragKind::DataDrag {
                is_external: true,
                ..
            }
    )
}

impl<A: Application> WindowHostDriver for WindowedRunner<A> {
    type App = A;

    fn is_popup_window(&self, window: &NativeWindow) -> bool {
        self.resolve_popup_id(window).is_some()
    }

    fn is_prewarmed_tray_window(&self, window_id: WindowId) -> bool {
        self.tray_menu_host.is_prewarmed_window(window_id)
    }

    fn resolve_devtools_host_runtime_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)> {
        if self
            .devtools_window
            .as_ref()
            .is_some_and(|surf| surf.window_id() == window_id)
        {
            Some((&mut self.runtime, self.control_title.as_str()))
        } else {
            None
        }
    }

    fn resolve_host_runtime_mut(
        &mut self,
        _window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)> {
        Some((&mut self.runtime, self.control_title.as_str()))
    }

    fn on_attach_waker(&mut self, waker: &Arc<dyn Fn() + Send + Sync>) {
        #[cfg(feature = "control-plane")]
        self.ensure_control_gateway_started(Some(Arc::clone(waker)));
        #[cfg(not(feature = "control-plane"))]
        let _ = waker;
    }

    fn for_each_runtime_mut(&mut self, mut f: impl FnMut(&mut AppRuntime<Self::App>)) {
        f(&mut self.runtime);
    }

    fn has_urgent_wake(&self) -> bool {
        self.deferred_reveal.is_pending()
            || self.deferred_hide.is_pending()
            || self.content_shield.requires_high_priority_redraw()
    }

    fn next_runtime_wake_at(&self, _now: Instant) -> Option<Instant> {
        self.runtime
            .next_wake_in()
            .map(|delay| self.last_frame + delay)
    }

    fn take_pending_popup_syncs_slot(&mut self) -> Vec<(u64, PopupWindowConfig)> {
        core::mem::take(&mut self.pending_popup_syncs)
    }

    fn take_pending_popup_closes_slot(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.pending_popup_closes)
    }

    fn has_gpu_surface_for_aux_windows(&self) -> bool {
        self.surface.is_some()
    }

    fn take_pending_devtools_window_request(&mut self) -> Option<WindowConfig> {
        if self.runtime.devtools_wants_undocked_window()
            && self.devtools_window.is_none()
            && !self.devtools_window_pending
        {
            let token = WindowLaunchToken::next();
            self.devtools_window_pending = true;
            return Some(
                crate::devtools_window::devtools_window_config(&self.control_title)
                    .with_launch_token(token),
            );
        }
        None
    }

    fn take_pending_theme_editor_window_request(&mut self) -> Option<WindowConfig> {
        let wants_open = self
            .theme_editor_bridge
            .as_ref()
            .is_some_and(|bridge| bridge.take_open_request());
        if !wants_open {
            return None;
        }
        if self.theme_editor_window.is_some() || self.theme_editor_window_pending {
            return None;
        }
        self.theme_editor_factory.as_ref()?;
        let token = WindowLaunchToken::next();
        self.theme_editor_window_pending = true;
        Some(
            crate::theme_editor_window::theme_editor_window_config_for_locale(
                &self.control_title,
                self.primary_window_id,
                self.runtime.context().locale(),
            )
            .with_launch_token(token),
        )
    }

    fn take_pending_tray_prewarm_request(&mut self) -> Option<WindowConfig> {
        if self.tray_menu_host.should_prewarm(
            self.runtime.has_live_tray(),
            self.runtime.supports_custom_menu(),
        ) {
            let token = WindowLaunchToken::next();
            self.tray_menu_host.mark_prewarm_requested(token);
            return Some(TrayCustomMenuHost::prewarm_window_config().with_launch_token(token));
        }
        None
    }

    fn take_pending_window_closes_slot(&mut self) -> Vec<WindowId> {
        let mut closes = Vec::new();
        if let Some(wid) = self.pending_tray_menu_close.take() {
            closes.push(wid);
        }
        if let Some(wid) = self.pending_devtools_close.take() {
            closes.push(wid);
        }
        if let Some(wid) = self.pending_theme_editor_close.take() {
            closes.push(wid);
        }
        closes
    }

    fn take_pending_floating_syncs_slot(&mut self) -> Vec<(WindowId, FloatingLiveSync)> {
        self.pending_tray_menu_sync.take().into_iter().collect()
    }

    fn handle_host_event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        self.handle_window_event(state, window, event)
    }

    fn handle_host_frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        self.handle_window_frame(state, window)
    }
}

impl<A: Application> PlatformApp for WindowedRunner<A> {
    fn accessibility_update(&mut self) -> Option<accesskit::TreeUpdate> {
        self.runtime.take_accessibility_update()
    }

    fn accessibility_update_for_window(
        &mut self,
        window: &NativeWindow,
    ) -> Option<accesskit::TreeUpdate> {
        drive_accessibility_update_for_window(self, window)
    }

    fn accessibility_action(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        request: unbound_platform::A11yRequest,
    ) -> Flow {
        drive_accessibility_action(self, state, window, request)
    }

    fn attach_waker(&mut self, waker: Arc<dyn Fn() + Send + Sync>) {
        if let Some(handle) = &self.startup_handle {
            handle.bind_waker(Arc::clone(&waker));
        }
        self.splash_waker = Some(Arc::clone(&waker));
        drive_attach_waker(self, waker);
    }

    fn is_internal_drag_active(&self) -> bool {
        is_internal_drag_kind(self.runtime.drag_arbitrator().active())
    }

    fn on_elevated_drag_hover(
        &mut self,
        window: &NativeWindow,
        hovering: bool,
        cursor_screen: (i32, i32),
    ) {
        let client_screen = window.client_rect_on_screen();
        let (lx, ly) = screen_physical_to_client_logical(
            cursor_screen.0,
            cursor_screen.1,
            client_screen.x,
            client_screen.y,
            window.scale_factor(),
        );
        let _ = self.runtime.notify_elevated_drag_hover(
            hovering,
            Some(Vec2::new(lx, ly)),
            cursor_screen,
        );
        window.request_redraw();
    }

    fn on_inbound_drag_payload(&mut self, window: &NativeWindow, event: &InboundDragEvent) {
        let _ = self.runtime.notify_inbound_drag_event(event.clone());
        window.request_redraw();
    }

    fn next_wake(&self) -> Option<Instant> {
        drive_next_wake(self)
    }

    fn take_popup_sync_requests(&mut self) -> Vec<(u64, PopupWindowConfig)> {
        drive_take_popup_sync_requests(self)
    }

    fn take_window_request(&mut self) -> Option<WindowConfig> {
        drive_take_window_request(self)
    }

    fn take_window_close_requests(&mut self) -> Vec<WindowId> {
        drive_take_window_close_requests(self)
    }

    fn take_pending_floating_syncs(&mut self) -> Vec<(WindowId, FloatingLiveSync)> {
        drive_take_pending_floating_syncs(self)
    }

    fn take_popup_close_requests(&mut self) -> Vec<u64> {
        drive_take_popup_close_requests(self)
    }

    fn window_created(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        if let Some(popup_id) = self.resolve_popup_id(window) {
            let win_id = WindowId(window.id().0 as u64);
            self.native_popup_windows.insert(win_id, popup_id);
            let _ = self.popup_host.bind_native_window(popup_id, win_id);
            return;
        }
        if self.surface.is_some() && self.theme_editor_window_pending {
            self.theme_editor_window_pending = false;
            if let (Some(renderer), Some(bridge), Some(factory)) = (
                self.renderer.as_ref(),
                self.theme_editor_bridge.clone(),
                self.theme_editor_factory.as_mut(),
            ) {
                let shared_gpu = renderer.shared_gpu();
                let env = crate::theme_editor_window::ThemeEditorHostEnv {
                    host_theme: self.runtime.context().theme,
                    a11y: unbound_theme::AccessibilityContext::new(
                        self.runtime.context().theme,
                        true,
                    ),
                    corner_ctx: self.runtime.context().corner_context(),
                    dpi_scale: self.os_scale,
                    host_title: self.control_title.clone(),
                    locale: self.runtime.context().locale(),
                };
                let _ = bridge.sync_host_environment(env);
                let app = factory(bridge.clone());
                match crate::theme_editor_window::ThemeEditorWindowSurface::create(
                    shared_gpu,
                    window,
                    &self.control_title,
                    self.primary_window_id,
                    self.runtime.context().theme,
                    bridge,
                    app,
                ) {
                    Ok(editor_surface) => {
                        self.theme_editor_window = Some(Box::new(editor_surface));
                        self.sync_theme_editor_lifecycle();
                        window.request_redraw();
                    }
                    Err(err) => {
                        eprintln!("[unbound-app] {err}");
                        self.release_theme_editor_force_active();
                    }
                }
            }
            return;
        }
        if self.surface.is_some() && self.devtools_window_pending {
            self.devtools_window_pending = false;
            if let Some(renderer) = &self.renderer {
                let shared_gpu = renderer.shared_gpu();
                match crate::devtools_window::DevToolsWindowSurface::create(
                    shared_gpu,
                    window,
                    &self.control_title,
                ) {
                    Ok(devtools_surface) => {
                        let dt_wid = devtools_surface.window_id().0;
                        self.devtools_window = Some(devtools_surface);
                        self.runtime.reset_undocked_devtools_accessibility();
                        #[cfg(feature = "control-plane")]
                        if let Some(gw) = self.control_gateway.as_ref() {
                            gw.bind_undocked_devtools_host(dt_wid, 1);
                        }
                        window.request_redraw();
                    }
                    Err(err) => {
                        eprintln!("[unbound-app] {err}");
                    }
                }
            }
            return;
        }
        if self.surface.is_some() && self.tray_menu_host.is_prewarm_pending() {
            let win_id = WindowId(window.id().0 as u64);
            self.tray_menu_host.bind_prewarmed_window(win_id);
            if let Some(renderer) = &self.renderer {
                let shared_gpu = renderer.shared_gpu();
                match TrayMenuWindowSurface::new(shared_gpu, window) {
                    Ok(tray_surface) => {
                        self.tray_menu_surface = Some(tray_surface);
                    }
                    Err(err) => {
                        eprintln!("[unbound-app] {err}");
                    }
                }
            }
            return;
        }
        if self.surface.is_some() {
            return;
        }
        self.resumed(state, window);
    }

    fn resumed(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        if self.resolve_popup_id(window).is_some() || self.surface.is_some() {
            return;
        }
        self.startup_trace
            .mark(crate::startup_trace::StartupMilestone::WindowCreated);
        if self.deferred_show_on_first_frame {
            let now = Instant::now();
            state.pacer.set_visible(true);
            state.pacer.request_immediate(now);
            window.request_redraw();
        }
        let resumed_now = Instant::now();
        self.sync_window_refresh_rate(state, window, resumed_now);
        self.runtime
            .context_mut()
            .sync_initial_frame_pacing_config(state.pacer.pacing_config());
        self.sync_frame_pacing_from_context(state, resumed_now);
        self.sync_live_window_geometry(window);
        let os_scale = self.sync_os_scale(window);
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        self.committed_request = (width, height);
        self.runtime
            .sync_physical_viewport(Vec2::new(width as f32, height as f32), os_scale);

        let preloaded = self
            .preloaded_gpu_ready
            .take()
            .and_then(Result::ok)
            .or_else(|| {
                self.preloaded_gpu
                    .take()
                    .and_then(|handle| handle.join().ok())
                    .and_then(Result::ok)
            });
        let gpu = if let Some(gpu) = preloaded {
            gpu
        } else {
            let instance_extensions = match window_instance_extensions(window) {
                Ok(extensions) => extensions,
                Err(error) => {
                    eprintln!("[unbound-app] Window display handle initialization failed: {error}");
                    window.request_close();
                    return;
                }
            };
            let mut config =
                crate::startup_warmup::default_windowed_gpu_config("Unbound App", None);
            config.instance_extensions = instance_extensions;
            match Gpu::new(config) {
                Ok(gpu) => gpu,
                Err(error) => {
                    eprintln!(
                        "[unbound-app] Vulkan device initialization failed:\n{}",
                        error.diagnostic_report()
                    );
                    window.request_close();
                    return;
                }
            }
        };
        crate::multi_window::record_gpu_runtime_metadata(
            gpu.device_name(),
            detect_rtss_vulkan_layer_loaded(),
        );
        self.startup_trace
            .set_pipeline_cache_hit(gpu.pipeline_cache_hit());
        self.startup_trace
            .mark(crate::startup_trace::StartupMilestone::GpuReady);

        let surface = match window.create_vulkan_surface(&gpu) {
            Ok(surface) => surface,
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not create Vulkan surface:\n{}",
                    error.diagnostic_report()
                );
                gpu.destroy();
                window.request_close();
                return;
            }
        };

        let is_software_rasterizer = gpu.is_software_rasterizer();
        if is_software_rasterizer {
            window.set_dwm_frame_extension_disabled(true);
        }
        let composite_alpha = resolve_composite_alpha(self.surface_alpha, &surface, &gpu);
        self.runtime
            .set_premultiplied_surface(composite_alpha == CompositeAlphaMode::PreMultiplied);
        let sync_mode = state.pacer.pacing_config().present_sync_mode;
        let present = crate::multi_window::build_present_config(
            &gpu.enabled_device_extensions,
            sync_mode,
            composite_alpha,
            window.resize_anchor(),
        );
        let (swapchain, dcomp_controller) =
            match crate::win32_dcomp_bridge::create_swapchain_with_dcomp_hook(
                &gpu,
                &surface,
                window,
                width,
                height,
                &present,
                self.win32_dcomp_window_enabled,
                self.dcomp_controller.clone(),
            ) {
                Ok(result) => result,
                Err(error) => {
                    eprintln!(
                        "[unbound-app] Could not create swapchain ({width}x{height}):\n{}",
                        error.diagnostic_report()
                    );
                    surface.destroy(&gpu);
                    gpu.destroy();
                    window.request_close();
                    return;
                }
            };

        state
            .pacer
            .set_actual_present_mode(Some(swapchain.present_mode()));
        let init_now = Instant::now();
        self.runtime
            .context_mut()
            .sync_frame_pacing_telemetry(state.pacer.telemetry(init_now));
        self.runtime
            .context_mut()
            .sync_frame_headroom(state.pacer.frame_headroom(init_now));
        let device_extensions = gpu.enabled_device_extensions.clone();
        let swapchain_format = swapchain.format();
        let mut renderer = match Renderer::new_shared_with_format(
            Arc::new(gpu),
            width,
            height,
            Some(swapchain_format),
        ) {
            Ok(renderer) => renderer,
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not create renderer ({width}x{height}):\n{}",
                    error.diagnostic_report()
                );
                window.request_close();
                return;
            }
        };
        let _ = renderer.set_lightweight_timing_enabled(true);
        state
            .pacer
            .set_gpu_timestamp_supported(renderer.timestamp_query_supported());

        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(atlases) => Arc::new(atlases),
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not create atlas set:\n{}",
                    error.diagnostic_report()
                );
                swapchain.destroy(&renderer.gpu);
                surface.destroy(&renderer.gpu);
                renderer.destroy();
                window.request_close();
                return;
            }
        };

        if let Ok(mut batch) = renderer.gpu.begin_startup_upload_batch() {
            atlases.record_init_first_pages(&renderer.gpu, &mut batch);
            let _ = batch.finish();
        }
        if let Err(error) = renderer.install_atlases(atlases.clone()) {
            eprintln!(
                "[unbound-app] Could not install atlases:\n{}",
                error.diagnostic_report()
            );
            drop(atlases);
            swapchain.destroy(&renderer.gpu);
            surface.destroy(&renderer.gpu);
            renderer.destroy();
            window.request_close();
            return;
        }

        let (chain_w, chain_h) = swapchain.extent();
        self.runtime.sync_physical_viewport(
            Vec2::new(chain_w.max(1) as f32, chain_h.max(1) as f32),
            os_scale,
        );

        let bc7_caps = renderer.compressed_texture_capabilities();
        self.runtime.asset_hub_mut().set_bc7_capabilities(bc7_caps);
        self.runtime.asset_hub_mut().set_bc7_gpu_backed(true);
        self.runtime.asset_hub_mut().set_tile_atlas_gpu_backed(true);
        self.runtime
            .asset_hub_mut()
            .set_gpu_device_luid(renderer.device_luid().map(|luid| luid.bytes));
        self.atlases = Some(atlases);
        self.swapchain = Some(swapchain);
        self.dcomp_controller = dcomp_controller;
        let video_tier = renderer.video_upload_capabilities().active_tier;
        self.runtime
            .asset_hub_mut()
            .set_video_upload_tier(video_tier);
        self.surface = Some(surface);
        self.renderer = Some(renderer);
        self.register_all_viewport_passes();
        #[cfg(windows)]
        if let (Some(cb), Some(hwnd)) = (&mut self.on_hwnd_created, window.win32_hwnd()) {
            cb(hwnd);
        }

        let metrics = Arc::new(FrameHitMetrics::new());
        metrics.set_scale_factor(os_scale);
        if let Some(material) = resolve_initial_backdrop_extension(
            self.runtime.backdrop(),
            None,
            self.runtime.premultiplied_surface(),
            is_software_rasterizer,
        ) {
            metrics
                .backdrop_extended
                .store(true, std::sync::atomic::Ordering::Release);
            metrics.backdrop_material_raw.store(
                material.dwm_backdrop_type_raw(),
                std::sync::atomic::Ordering::Release,
            );
        }
        window.install_custom_frame(metrics.clone());
        self.frame_metrics = Some(metrics);

        state.set_present_extensions(&device_extensions);
        self.sync_theme(window);
        self.sync_appearance(window);
        let now = Instant::now();
        self.last_frame = now;
        self.last_clock_sync = now;
    }

    fn window_closing(&mut self, window: &NativeWindow) {
        let win_id = WindowId(window.id().0 as u64);
        if self
            .theme_editor_window
            .as_ref()
            .is_some_and(|surf| surf.window_id() == win_id)
        {
            if let Some(surf) = self.theme_editor_window.take() {
                surf.destroy();
            }
            self.theme_editor_window_pending = false;
            self.release_theme_editor_force_active();
            return;
        }
        if self
            .devtools_window
            .as_ref()
            .is_some_and(|surf| surf.window_id() == win_id)
        {
            if let Some(mut surf) = self.devtools_window.take() {
                surf.wait_all_in_flight_and_unbind_preview();
                #[cfg(feature = "control-plane")]
                if let Some(gw) = self.control_gateway.as_ref() {
                    gw.unbind_undocked_devtools_host(win_id.0);
                }
                surf.destroy();
            }
            self.devtools_window_pending = false;
            self.runtime.reset_undocked_devtools_accessibility();
            if self.runtime.devtools_wants_undocked_window() {
                self.runtime.inspector_mut().close();
            }
            return;
        }
        if self.tray_menu_host.unbind_prewarmed_window(win_id) {
            if let Some(tray_surface) = self.tray_menu_surface.take() {
                tray_surface.destroy();
            }
            self.pending_tray_menu_sync = None;
            self.tray_menu_shown = false;
            self.tray_menu_last_rect = None;
            self.tray_menu_dirty = false;
            return;
        }
        if let Some(popup_id) = self
            .native_popup_windows
            .remove(&win_id)
            .or_else(|| self.resolve_popup_id(window))
        {
            let _ = self.popup_host.close_popup(popup_id);
            return;
        }
        if self.primary_window_id.is_some_and(|pid| pid != win_id) {
            return;
        }
        self.destroy_vulkan();
    }

    fn event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        drive_event(self, state, window, event)
    }

    fn frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        drive_frame(self, state, window)
    }
}

impl<A: Application> WindowedRunner<A> {
    fn handle_window_event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        if let Some(popup_id) = self.resolve_popup_id(window) {
            let popup_rect = {
                let live = window.client_rect_on_screen();
                if live.width > 0 && live.height > 0 {
                    live
                } else {
                    self.popup_host
                        .get(popup_id)
                        .map_or(live, |entry| entry.config.screen_rect)
                }
            };
            match event {
                PlatformEvent::CursorMoved { x, y } => {
                    self.pointer = self.map_popup_pointer_to_main_logical(popup_rect, x, y);
                    let dirty = self.runtime.pointer_move(self.pointer);
                    let _ = crate::apply_pointer_move_frame_pacing(
                        &mut state.pacer,
                        dirty,
                        Instant::now(),
                    );
                }
                PlatformEvent::MouseInput {
                    state: btn_state,
                    button,
                } => {
                    if let Some(btn) = translate_pointer_button(button) {
                        let now = Instant::now();
                        self.sync_wall_clock_at(now);
                        if btn_state == ButtonState::Pressed {
                            self.runtime.pointer_down(self.pointer, btn);
                        } else {
                            self.runtime.pointer_up(self.pointer, btn);
                        }
                        state.pacer.note_activity(now);
                    }
                }
                PlatformEvent::MouseWheel { delta_x, delta_y } => {
                    let now = Instant::now();
                    self.sync_wall_clock_at(now);
                    state.pacer.note_activity(now);
                    self.runtime
                        .wheel(self.pointer, Vec2::new(delta_x as f32, delta_y as f32));
                }
                PlatformEvent::CaptureLost => {
                    if !self.runtime.is_outbound_drag_active() {
                        let _ = self.runtime.cancel_pointer();
                    }
                    state.pacer.note_activity(Instant::now());
                }
                PlatformEvent::CloseRequested => {
                    let _ = self.popup_host.close_popup(popup_id);
                    let _ = self.runtime.notify_native_popup_dismissed(popup_id);
                    state.pacer.note_activity(Instant::now());
                }
                _ => {}
            }
            if self.drain_runtime_commands(state, window) == Flow::Exit {
                return Flow::Exit;
            }
            if self.runtime.dirty() != crate::DirtyFlags::NONE && !state.pacer.is_suspended() {
                state.pacer.request_immediate(Instant::now());
                window.request_redraw();
            }
            return Flow::Continue;
        }
        let win_id = WindowId(window.id().0 as u64);
        if self
            .theme_editor_window
            .as_ref()
            .is_some_and(|surf| surf.window_id() == win_id)
        {
            let outcome = if let Some(surf) = self.theme_editor_window.as_mut() {
                surf.handle_platform_event(window, &event)
            } else {
                crate::theme_editor_window::ThemeEditorEventOutcome::default()
            };
            if outcome.close_requested {
                if let Some(surf) = self.theme_editor_window.take() {
                    let wid = surf.window_id();
                    surf.destroy();
                    self.pending_theme_editor_close = Some(wid);
                }
                self.theme_editor_window_pending = false;
                self.release_theme_editor_force_active();
                return Flow::Continue;
            }
            self.sync_theme_editor_lifecycle();
            if outcome.needs_redraw {
                window.request_redraw();
            }
            return Flow::Continue;
        }
        if self
            .devtools_window
            .as_ref()
            .is_some_and(|surf| surf.window_id() == win_id)
        {
            let mut needs_redraw = false;
            let (dt_vp, dt_scale) = self
                .devtools_window
                .as_ref()
                .map_or((Vec2::new(960.0, 640.0), 1.0), |s| {
                    (s.viewport(), s.scale())
                });
            match &event {
                PlatformEvent::Resized(extent) | PlatformEvent::RecreateSwapchain(extent) => {
                    let next_scale = (window.scale_factor() as f32).clamp(0.5, 4.0);
                    if let Some(surf) = self.devtools_window.as_mut() {
                        surf.resize(extent.width, extent.height, next_scale);
                    }
                    needs_redraw = true;
                }
                PlatformEvent::ScaleFactorChanged(sf) => {
                    let size = window.inner_size();
                    if let Some(surf) = self.devtools_window.as_mut() {
                        surf.resize(size.width, size.height, (*sf as f32).clamp(0.5, 4.0));
                    }
                    needs_redraw = true;
                }
                PlatformEvent::Focused(focused) => {
                    if let Some(surf) = self.devtools_window.as_mut() {
                        surf.set_window_focused(*focused);
                    }
                    self.runtime.set_devtools_undocked_window_focused(*focused);
                    if let Some(surf) = self.devtools_window.as_mut() {
                        surf.sync_ime(window, self.runtime.is_devtools_undocked_ime_allowed());
                        let area = self.runtime.devtools_undocked_ime_cursor_area(surf.scale());
                        surf.sync_ime_cursor_area(window, area);
                    }
                    #[cfg(feature = "control-plane")]
                    if *focused && let Some(gw) = self.control_gateway.as_ref() {
                        gw.set_focused_window(win_id.0);
                    }
                    needs_redraw = true;
                }
                PlatformEvent::RedrawRequested => {
                    if let Some(surf) = self.devtools_window.as_mut() {
                        surf.mark_dirty();
                    }
                }
                PlatformEvent::CursorMoved { x, y } => {
                    let logical_event = PlatformEvent::CursorMoved {
                        x: *x / f64::from(dt_scale),
                        y: *y / f64::from(dt_scale),
                    };
                    if self
                        .runtime
                        .handle_undocked_devtools_window_event(&logical_event, dt_vp)
                    {
                        needs_redraw = true;
                    }
                }
                _ => {
                    if self
                        .runtime
                        .handle_undocked_devtools_window_event(&event, dt_vp)
                    {
                        needs_redraw = true;
                    }
                }
            }
            if self.runtime.take_pending_devtools_window_drag() {
                let _ = window.drag_window();
            }
            self.sync_devtools_window_lifecycle();
            if needs_redraw {
                if let Some(surf) = self.devtools_window.as_mut() {
                    surf.mark_dirty();
                    window.request_redraw();
                }
            }
            return Flow::Continue;
        }
        let tray_win_id = win_id;
        if self.tray_menu_host.is_prewarmed_window(tray_win_id) {
            let scale = self
                .tray_menu_host
                .active_scale_factor()
                .unwrap_or_else(|| (window.scale_factor() as f32).clamp(0.5, 4.0));
            match event {
                PlatformEvent::CursorMoved { x, y } => {
                    let logical = Vec2::new(x as f32 / scale, y as f32 / scale);
                    if let Some(surf) = self.tray_menu_surface.as_mut() {
                        surf.pointer = logical;
                    }
                    if self.tray_menu_host.handle_pointer_move(logical) {
                        self.tray_menu_dirty = true;
                        window.request_redraw();
                    }
                }
                PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Left,
                } => {
                    let logical = self
                        .tray_menu_surface
                        .as_ref()
                        .map_or(Vec2::ZERO, |s| s.pointer);
                    {
                        let host = self.runtime.tray_host();
                        let _ = self.tray_menu_host.handle_pointer_click(&host, logical);
                    }
                    if !self.tray_menu_host.is_open() {
                        self.hide_tray_menu_window(state, window);
                    } else {
                        self.tray_menu_dirty = true;
                        window.request_redraw();
                    }
                }
                PlatformEvent::KeyInput {
                    state: ButtonState::Pressed,
                    key,
                    ..
                } => {
                    if let Some(ck) = translate_tray_context_key(&key) {
                        {
                            let host = self.runtime.tray_host();
                            let _ = self.tray_menu_host.handle_key(&host, ck);
                        }
                        if !self.tray_menu_host.is_open() {
                            self.hide_tray_menu_window(state, window);
                        } else {
                            self.tray_menu_dirty = true;
                            window.request_redraw();
                        }
                    }
                }
                PlatformEvent::Focused(false) => {
                    if self.tray_menu_host.handle_focus_lost() {
                        self.hide_tray_menu_window(state, window);
                    }
                }
                PlatformEvent::CloseRequested => {
                    self.tray_menu_host.dismiss();
                    self.hide_tray_menu_window(state, window);
                }
                PlatformEvent::Resized(_) | PlatformEvent::RecreateSwapchain(_) => {
                    if let Some(surf) = self.tray_menu_surface.as_mut() {
                        surf.swapchain_dirty = true;
                    }
                    if self.tray_menu_host.is_open() {
                        self.tray_menu_dirty = true;
                    }
                }
                PlatformEvent::RedrawRequested if self.tray_menu_host.is_open() => {
                    self.tray_menu_dirty = true;
                }
                _ => {}
            }
            return Flow::Continue;
        }
        let os_scale = self.sync_os_scale(window);
        let mut from_close_requested_dispatch = false;
        let mut fallback_close_on_unhandled = false;
        match event {
            PlatformEvent::Resized(_) => {
                if window.is_minimized() {
                    return Flow::Continue;
                }
                let size = window.inner_size();
                if size.width > 0 && size.height > 0 {
                    self.runtime.sync_physical_viewport(
                        Vec2::new(size.width as f32, size.height as f32),
                        os_scale,
                    );
                    self.swapchain_dirty = true;
                    self.sync_live_window_geometry(window);
                }
            }
            PlatformEvent::RecreateSwapchain(_) => {
                self.swapchain_dirty = true;
            }
            PlatformEvent::CursorMoved { x, y } => {
                let now = Instant::now();
                self.sync_wall_clock_at(now);
                let effective_scale = self.runtime.context().effective_scale();
                self.pointer = Vec2::new(x as f32 / effective_scale, y as f32 / effective_scale);
                let mut caption_changed = false;
                let viewport_w = self.runtime.context().viewport.x;
                if let Some(regions) = self.title_bar_regions(viewport_w) {
                    let new_hover = hit_test_title_bar(regions, self.pointer.x, self.pointer.y)
                        .filter(|hit| hit.is_caption_button());
                    if new_hover != self.hovered_caption {
                        self.hovered_caption = new_hover;
                        caption_changed = true;
                    }
                }
                if !self.splash_is_showing() {
                    let dirty = self.runtime.pointer_move(self.pointer);
                    let _ = crate::apply_pointer_move_frame_pacing(&mut state.pacer, dirty, now);
                }
                if caption_changed {
                    state.pacer.note_dirty();
                }
            }
            PlatformEvent::MouseInput {
                state: input_state,
                button,
            } => {
                let viewport_w = self.runtime.context().viewport.x;
                if input_state == ButtonState::Pressed
                    && button == MouseButton::Right
                    && let Some(regions) = self.title_bar_regions(viewport_w)
                    && hit_test_title_bar(regions, self.pointer.x, self.pointer.y)
                        == Some(TitleBarHit::Drag)
                {
                    let scale = os_scale.max(1.0);
                    window.show_system_menu(Some((self.pointer.x / scale, self.pointer.y / scale)));
                    return Flow::Continue;
                }
                if input_state == ButtonState::Pressed
                    && button == MouseButton::Left
                    && let Some(cfg) = self.title_bar_config
                    && let Some(regions) = self.title_bar_regions(viewport_w)
                    && let Some(hit) = hit_test_title_bar(regions, self.pointer.x, self.pointer.y)
                {
                    match hit {
                        TitleBarHit::Close
                        | TitleBarHit::Minimize
                        | TitleBarHit::ToggleMaximize => {
                            self.pressed_caption = Some(hit);
                            state.pacer.note_dirty();
                            return Flow::Continue;
                        }
                        TitleBarHit::Drag => {
                            let now = Instant::now();
                            let is_double = cfg.show_maximize
                                && self.last_title_press.is_some_and(|(prev_t, prev_p)| {
                                    now.duration_since(prev_t) <= Duration::from_millis(400)
                                        && (self.pointer - prev_p).length() <= 6.0
                                });
                            if is_double {
                                self.last_title_press = None;
                                window.set_maximized(!window.is_maximized());
                                state.pacer.request_frame(now);
                            } else {
                                self.last_title_press = Some((now, self.pointer));
                                let _ = window.drag_window();
                            }
                            return Flow::Continue;
                        }
                    }
                }
                if input_state == ButtonState::Released
                    && button == MouseButton::Left
                    && let Some(pressed) = self.pressed_caption.take()
                {
                    let released_hit = self.title_bar_regions(viewport_w).and_then(|regions| {
                        hit_test_title_bar(regions, self.pointer.x, self.pointer.y)
                    });
                    if released_hit == Some(pressed) {
                        match pressed {
                            TitleBarHit::Close => return Flow::Exit,
                            TitleBarHit::Minimize => window.set_minimized(true),
                            TitleBarHit::ToggleMaximize => {
                                window.set_maximized(!window.is_maximized());
                            }
                            TitleBarHit::Drag => {}
                        }
                    }
                    state.pacer.note_dirty();
                    return Flow::Continue;
                }
                if !self.splash_is_showing()
                    && let Some(btn) = translate_pointer_button(button)
                {
                    let now = Instant::now();
                    self.sync_wall_clock_at(now);
                    if input_state == ButtonState::Pressed {
                        self.runtime.pointer_down(self.pointer, btn);
                    } else {
                        self.runtime.pointer_up(self.pointer, btn);
                    }
                    state.pacer.note_activity(now);
                }
            }
            PlatformEvent::MouseWheel { delta_x, delta_y } => {
                let now = Instant::now();
                self.sync_wall_clock_at(now);
                state.pacer.note_activity(now);
                let prev_scale = self.runtime.context().ui_scale;
                let was_osd_visible = self.runtime.context().is_scale_osd_visible();
                let _ = self
                    .runtime
                    .wheel(self.pointer, Vec2::new(delta_x as f32, delta_y as f32));
                let next_scale = self.runtime.context().ui_scale;
                let scale_changed = (next_scale - prev_scale).abs() > 1e-4;
                let osd_woke = !was_osd_visible && self.runtime.context().is_scale_osd_visible();
                if scale_changed || osd_woke {
                    if scale_changed {
                        let size = window.inner_size();
                        self.runtime.sync_physical_viewport(
                            Vec2::new(size.width.max(1) as f32, size.height.max(1) as f32),
                            os_scale,
                        );
                        let _ = self
                            .runtime
                            .dispatch(crate::AppEvent::UiScaleChanged { scale: next_scale });
                    }
                    window.request_redraw();
                }
            }
            PlatformEvent::KeyInput {
                state: input_state,
                key,
                repeat,
                ..
            } => {
                let pressed = input_state == ButtonState::Pressed;
                let modifiers = translate_modifiers(self.modifiers);
                state.pacer.note_activity(Instant::now());
                let _ = dispatch_platform_key_input(
                    &mut self.runtime,
                    &key,
                    pressed,
                    modifiers,
                    repeat,
                );
            }
            PlatformEvent::ModifiersChanged(modifiers) => {
                let prev = self.modifiers;
                self.modifiers = modifiers;
                let translated = translate_modifiers(modifiers);
                let dirty = self.runtime.notify_modifiers_changed(translated);
                if prev != modifiers && dirty != crate::DirtyFlags::NONE {
                    state.pacer.note_activity(Instant::now());
                }
            }
            PlatformEvent::Ime(ime) => match ime {
                ImeEvent::Preedit(text, selection) => {
                    self.runtime.ime(ImeUpdate {
                        enabled: true,
                        preedit: text,
                        cursor_range: selection,
                        commit: None,
                        cancelled: false,
                    });
                }
                ImeEvent::Commit(text) => {
                    self.runtime.ime(ImeUpdate {
                        enabled: false,
                        preedit: String::new(),
                        cursor_range: None,
                        commit: Some(text),
                        cancelled: false,
                    });
                }
                ImeEvent::Disabled => {
                    self.runtime.ime(ImeUpdate {
                        enabled: false,
                        preedit: String::new(),
                        cursor_range: None,
                        commit: None,
                        cancelled: true,
                    });
                }
                ImeEvent::Enabled => {}
            },
            PlatformEvent::ScaleFactorChanged(scale) => {
                let new_os_scale = (scale as f32).clamp(0.5, 4.0);
                self.os_scale = new_os_scale;
                if let Some(metrics) = &self.frame_metrics {
                    metrics.set_scale_factor(new_os_scale);
                }
                let size = window.inner_size();
                self.runtime.sync_physical_viewport(
                    Vec2::new(size.width.max(1) as f32, size.height.max(1) as f32),
                    new_os_scale,
                );
                self.swapchain_dirty = true;
                window.request_redraw();
            }
            PlatformEvent::ThemeChanged { dark } => {
                self.runtime.context_mut().update_os_dark_mode(dark);
                if self.runtime.follows_system_theme() {
                    self.runtime.set_theme(if dark {
                        ThemeKind::Dark
                    } else {
                        ThemeKind::Light
                    });
                }
                self.sync_appearance(window);
                self.sync_open_tray_menu_appearance(true);
            }
            PlatformEvent::SystemAccentChanged { color } => {
                let accent =
                    unbound_math::Color::from_srgb8(color[0], color[1], color[2], color[3]);
                let _ = self.runtime.notify_system_accent_changed(accent);
                self.sync_appearance(window);
                window.request_redraw();
                self.sync_open_tray_menu_appearance(true);
            }
            PlatformEvent::TransparencyChanged { enabled } => {
                let _ = self.runtime.notify_system_transparency_changed(enabled);
                self.sync_appearance(window);
                window.request_redraw();
            }
            PlatformEvent::WallpaperChanged => {
                let _ = self.runtime.notify_system_wallpaper_changed();
                window.request_redraw();
            }
            PlatformEvent::DisplayTopologyChanged => {
                let now = Instant::now();
                self.sync_window_refresh_rate(state, window, now);
                let _ = self.runtime.notify_display_topology_changed();
                state.pacer.request_frame(now);
            }
            PlatformEvent::MonitorChanged { monitor_id } => {
                let now = Instant::now();
                self.sync_window_refresh_rate(state, window, now);
                let _ = self.runtime.notify_monitor_changed(monitor_id);
                state.pacer.request_frame(now);
            }
            PlatformEvent::VirtualDesktopChanged => {
                let _ = self.runtime.notify_virtual_desktop_changed();
                window.request_redraw();
            }
            PlatformEvent::SystemSession(session) => {
                if self.apply_system_session_event_on_window(state, session, Some(window)) {
                    window.request_redraw();
                }
            }
            PlatformEvent::HighContrastChanged { enabled } => {
                let _ = self.runtime.notify_high_contrast_changed(enabled);
                self.sync_appearance(window);
                window.request_redraw();
                self.sync_open_tray_menu_appearance(true);
            }
            PlatformEvent::LocaleFormatChanged => {
                if self.runtime.notify_locale_format_changed() != DirtyFlags::NONE {
                    window.request_redraw();
                }
            }
            PlatformEvent::FileHover(ev) => {
                let pos = ev.pos.map(|(x, y)| Vec2::new(x, y));
                let mods = translate_modifiers(ev.modifiers);
                self.runtime.file_hover_with(ev.paths, pos, mods);
            }
            PlatformEvent::FileDrop(ev) => {
                let pos = ev.pos.map(|(x, y)| Vec2::new(x, y));
                let mods = translate_modifiers(ev.modifiers);
                self.runtime.file_drop_with(ev.paths, pos, mods);
            }
            PlatformEvent::FileHoverCancelled => {
                self.runtime.file_hover_cancelled();
            }
            PlatformEvent::Focused(focused) => {
                state.pacer.set_focused(focused);
                if focused {
                    state.pacer.note_activity(Instant::now());
                    #[cfg(feature = "control-plane")]
                    if let Some(gw) = self.control_gateway.as_ref() {
                        gw.set_focused_window(1);
                    }
                } else {
                    self.modifiers = Modifiers::default();
                }
                let _ = self.runtime.set_window_focused(focused);
            }
            PlatformEvent::ActiveChanged(active) => {
                let flags = self.runtime.set_window_active(active);
                if flags != DirtyFlags::NONE {
                    state.pacer.note_activity(Instant::now());
                    window.request_redraw();
                }
            }
            PlatformEvent::CaptureLost => {
                if !self.runtime.is_outbound_drag_active() {
                    let _ = self.runtime.cancel_pointer();
                }
                state.pacer.note_activity(Instant::now());
            }
            PlatformEvent::Minimized(minimized) => {
                if self.apply_minimized_event_on_window(state, minimized, Some(window)) {
                    window.request_redraw();
                }
                if minimized && self.deferred_hide.is_pending() {
                    let _ = self.finish_deferred_hide(state, window, true);
                }
            }
            PlatformEvent::MinimizeRequested => {
                if !self.arm_deferred_minimize(state, window) {
                    self.throttle_lifecycle().apply_deferred_exit_completion(
                        crate::DeferredHideTarget::Minimize,
                        Some(state),
                        None,
                        Some(window),
                    );
                }
            }
            PlatformEvent::VisibilityChanged(visible) => {
                if self.apply_visibility_changed_event_on_window(state, visible, Some(window)) {
                    window.request_redraw();
                }
            }
            PlatformEvent::Occluded(occluded) => {
                if self.apply_occluded_event_on_window(state, occluded, Some(window)) {
                    window.request_redraw();
                }
            }
            PlatformEvent::Moved { x, y } => {
                let (outer_x, outer_y) = window.outer_position().unwrap_or((x, y));
                let maximized = window.is_maximized();
                self.main_screen_origin = (x, y);
                self.outer_bounds.x = outer_x;
                self.outer_bounds.y = outer_y;
                if let Some(native_normal) = window.normal_bounds() {
                    self.normal_bounds = Some(native_normal);
                } else if !maximized {
                    self.normal_bounds = Some(self.outer_bounds);
                }
                let id = WindowId(window.id().0 as u64);
                self.primary_window_id = Some(id);
                self.runtime.context_mut().window_maximized = maximized;
                self.runtime.set_window_screen_origin((x, y), id);
                self.runtime.set_window_outer_bounds(self.outer_bounds);
                self.runtime.set_window_normal_bounds(self.normal_bounds);
                self.sync_geometry_snapshot_to_runtime();
                let _ = self.runtime.window_moved(outer_x, outer_y);
            }
            PlatformEvent::PopupDismissed { id } => {
                let _ = self.popup_host.close_popup(id);
                let _ = self.runtime.notify_native_popup_dismissed(id);
                state.pacer.note_activity(Instant::now());
            }
            PlatformEvent::CloseRequested => {
                let policy = self.runtime.window_close_policy();
                let visible_count = usize::from(self.residency.is_visible());
                let has_live_tray = self.runtime.has_live_tray();
                match self
                    .residency
                    .handle_close_request(policy, visible_count, has_live_tray)
                {
                    crate::CloseAction::HideToTray => {
                        let _ = self.deferred_reveal.cancel();
                        let _ = self.deferred_hide.cancel();
                        window.set_visible(false);
                        state.pacer.set_visible(false);
                        self.was_suspended = true;
                    }
                    crate::CloseAction::Exit => {
                        self.destroy_vulkan();
                        return Flow::Exit;
                    }
                    crate::CloseAction::DispatchToApp => {
                        from_close_requested_dispatch = true;
                        let outcome = self.runtime.request_close_outcome();
                        state.pacer.note_activity(Instant::now());
                        if policy == crate::WindowClosePolicy::ExitOnLastWindow
                            && outcome.propagation != crate::Propagation::Stop
                        {
                            fallback_close_on_unhandled = true;
                        }
                    }
                }
            }
            PlatformEvent::RedrawRequested => {
                window.request_redraw();
            }
            _ => {}
        }

        if from_close_requested_dispatch {
            let (cmd_flow, _, handled_close_or_hide) =
                self.drain_runtime_commands_inner(state, window, false);
            if cmd_flow == Flow::Exit {
                return Flow::Exit;
            }
            if fallback_close_on_unhandled && !handled_close_or_hide {
                self.destroy_vulkan();
                return Flow::Exit;
            }
            if self.drain_tray_and_sync_residency(state, window) == Flow::Exit {
                return Flow::Exit;
            }
        } else {
            if self.drain_tray_and_sync_residency(state, window) == Flow::Exit {
                return Flow::Exit;
            }
            let (cmd_flow, _, _) = self.drain_runtime_commands_inner(state, window, true);
            if cmd_flow == Flow::Exit {
                return Flow::Exit;
            }
        }

        let _ = self.poll_deferred_hide_timeout(state, window, Instant::now());

        if self.should_exit_zombie_now() {
            self.destroy_vulkan();
            return Flow::Exit;
        }

        if self.runtime.poll_console_updates() {
            if let Some(surf) = self.devtools_window.as_mut() {
                surf.mark_dirty();
            }
        }
        if let Some(renderer) = self.renderer.as_mut() {
            let _ = crate::render_capture_store::poll_gpu_capture_readback(
                self.runtime.render_captures_mut(),
                renderer,
                Instant::now(),
            );
        }
        self.sync_devtools_window_lifecycle();
        let capture_one_shot_redraw = !state.pacer.is_suspended()
            && self
                .runtime
                .render_captures_mut()
                .take_pending_redraw_request();
        let event_now = Instant::now();
        self.sync_frame_pacing_from_context(state, event_now);
        if self.deferred_reveal.is_pending()
            || self.deferred_hide.is_pending()
            || self.content_shield.requires_high_priority_redraw()
        {
            state.pacer.request_immediate(event_now);
            window.request_redraw();
        } else if (self.runtime.dirty() != crate::DirtyFlags::NONE && !state.pacer.is_suspended())
            || capture_one_shot_redraw
        {
            state.pacer.note_dirty();
        }

        Flow::Continue
    }

    fn handle_window_frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        let win_id = WindowId(window.id().0 as u64);
        if self
            .theme_editor_window
            .as_ref()
            .is_some_and(|surf| surf.window_id() == win_id)
        {
            state.pacer.set_animating(false);
            self.sync_theme_editor_lifecycle();
            if let Some(surf) = self.theme_editor_window.as_mut() {
                surf.set_title(window, &self.control_title);
                if surf.dirty {
                    if let Err(err) = surf.render() {
                        eprintln!("[unbound-app] {err}");
                    }
                }
            }
            return Flow::Continue;
        }
        if self
            .devtools_window
            .as_ref()
            .is_some_and(|surf| surf.window_id() == win_id)
        {
            state.pacer.set_animating(false);
            if !self.runtime.devtools_wants_undocked_window() {
                self.sync_devtools_window_lifecycle();
                return Flow::Continue;
            }
            let theme_lut = unbound_theme::ThemeLut::from_palette(&self.runtime.active_palette());
            if let Some(mut surf) = self.devtools_window.take() {
                surf.set_title(window, &self.control_title);
                if surf.dirty {
                    let vp = surf.viewport();
                    let scale = surf.scale();
                    let mut frame = {
                        let (text_engine, glyph_cache, icon_atlas) = surf.render_caches_mut();
                        crate::crash::GLOBAL_FLIGHT_RECORDER
                            .set_phase(crate::crash::FlightFramePhase::DevTools);
                        self.runtime.render_undocked_devtools_frame_with_icons(
                            vp,
                            scale,
                            text_engine,
                            glyph_cache,
                            icon_atlas,
                        )
                    };
                    let has_dual_slots =
                        frame.preview_slots[0].is_some() || frame.preview_slots[1].is_some();
                    if has_dual_slots {
                        let targets = self.renderer.as_mut().map_or([None, None], |r| {
                            self.runtime
                                .resolve_undocked_preview_slots(r, &frame.preview_slots)
                        });
                        let bound_slots = surf.sync_preview_slot_bindings(targets);
                        for slot_idx in 0..2 {
                            if let Some(prim_idx) = frame.preview_primitive_indices[slot_idx] {
                                if let Some(slot) = bound_slots[slot_idx] {
                                    if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                        prim.border_token_or_tex = slot;
                                    }
                                } else if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                    prim.size = [0.0; 2];
                                }
                            }
                        }
                    } else {
                        let target = self.renderer.as_ref().and_then(|r| {
                            self.runtime
                                .resolve_undocked_vram_preview(r, frame.vram_preview_binding)
                        });
                        let bound_slot = surf.sync_vram_preview_binding(target);
                        if let Some(prim_idx) = frame.vram_preview_primitive_index {
                            if let Some(slot) = bound_slot {
                                if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                    prim.border_token_or_tex = slot;
                                }
                            } else if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                prim.size = [0.0; 2];
                            }
                        }
                    }
                    if let Err(err) = surf.render(&frame, &theme_lut) {
                        eprintln!("[unbound-app] {err}");
                    }
                    surf.sync_ime(window, self.runtime.is_devtools_undocked_ime_allowed());
                    let area = self.runtime.devtools_undocked_ime_cursor_area(scale);
                    surf.sync_ime_cursor_area(window, area);
                }
                self.devtools_window = Some(surf);
            }
            return Flow::Continue;
        }
        let tray_win_id = win_id;
        if self.tray_menu_host.is_prewarmed_window(tray_win_id) {
            state.pacer.set_animating(false);
            if !self.tray_menu_host.is_open() {
                if self.tray_menu_shown {
                    self.hide_tray_menu_window(state, window);
                }
                return Flow::Continue;
            }
            if let Some(popup_rect) = self.tray_menu_host.active_popup_rect() {
                let needs_geometry_or_show =
                    !self.tray_menu_shown || self.tray_menu_last_rect != Some(popup_rect);
                if needs_geometry_or_show {
                    window.set_outer_position(popup_rect.x, popup_rect.y);
                    window.set_inner_size(popup_rect.width, popup_rect.height);
                }
                if self.tray_menu_dirty || needs_geometry_or_show {
                    self.tray_menu_dirty = false;
                    match self.render_active_tray_menu_surface() {
                        Ok(is_dark) => window.set_dark_mode(is_dark),
                        Err(_) => {
                            self.tray_menu_host.dismiss();
                            self.hide_tray_menu_window(state, window);
                            return Flow::Continue;
                        }
                    }
                }
                if needs_geometry_or_show {
                    window.set_visible(true);
                    window.activate_foreground();
                    state.visible = true;
                    state.occluded = false;
                    state.minimized = false;
                    state.pacer.set_visible(true);
                    state.pacer.set_occluded(false);
                    state.pacer.set_minimized(false);
                    self.tray_menu_shown = true;
                    self.tray_menu_last_rect = Some(popup_rect);
                }
            }
            return Flow::Continue;
        }
        if self.drain_tray_and_sync_residency(state, window) == Flow::Exit {
            return Flow::Exit;
        }
        if self.poll_deferred_hide_timeout(state, window, Instant::now()) {
            if self.should_exit_zombie_now() {
                self.destroy_vulkan();
                return Flow::Exit;
            }
            return Flow::Continue;
        }
        if state.pacer.is_suspended() || !self.residency.is_visible() || window.is_minimized() {
            let _ = self.runtime.poll_async();
            let (cmd_flow, _) = self.drain_runtime_commands_with_outcome(state, window);
            if cmd_flow == Flow::Exit {
                return Flow::Exit;
            }
            if self.should_exit_zombie_now() {
                self.destroy_vulkan();
                return Flow::Exit;
            }
        }
        let is_minimized = window.is_minimized();
        if self.should_skip_frame_for_throttle(state) || is_minimized {
            #[cfg(feature = "control-plane")]
            self.drain_control_plane();
            let shield_unpresentable = is_minimized
                && (self.content_shield.requires_cloak_before_reveal()
                    || self.deferred_reveal.is_cloak_before_reveal());
            if !shield_unpresentable {
                let _ = self.finish_deferred_reveal(state, window, true);
            }
            if self.finish_deferred_hide(state, window, true) && self.should_exit_zombie_now() {
                self.destroy_vulkan();
                return Flow::Exit;
            }
            return Flow::Continue;
        }
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            #[cfg(feature = "control-plane")]
            self.drain_control_plane();
            let shield_unpresentable = self.content_shield.requires_cloak_before_reveal()
                || self.deferred_reveal.is_cloak_before_reveal();
            if !shield_unpresentable {
                let _ = self.finish_deferred_reveal(state, window, true);
            }
            if self.finish_deferred_hide(state, window, true) && self.should_exit_zombie_now() {
                self.destroy_vulkan();
                return Flow::Exit;
            }
            return Flow::Continue;
        }
        self.sync_live_window_geometry(window);
        let (width, height) = (size.width.max(1), size.height.max(1));
        let os_scale = self.sync_os_scale(window);
        let now = Instant::now();
        let raw_dt = now.saturating_duration_since(self.last_frame).as_secs_f32();
        let dt = resolve_frame_anim_dt(raw_dt, state.pacer.animating());
        self.last_frame = now;
        self.last_clock_sync = now;

        self.sync_frame_pacing_from_context(state, now);
        let settled = state.poll_resize(now);
        let mut swapchain_recreated_this_frame = false;
        if self.swapchain_dirty || settled.is_some() || self.committed_request != (width, height) {
            if let (Some(renderer), Some(swapchain), Some(surface)) =
                (&mut self.renderer, &mut self.swapchain, &self.surface)
            {
                let composite_alpha =
                    resolve_composite_alpha(self.surface_alpha, surface, &renderer.gpu);
                let sync_mode = state.pacer.pacing_config().present_sync_mode;
                let present = crate::multi_window::build_present_config(
                    &renderer.gpu.enabled_device_extensions,
                    sync_mode,
                    composite_alpha,
                    window.resize_anchor(),
                );
                crate::crash::GLOBAL_FLIGHT_RECORDER
                    .set_phase(crate::crash::FlightFramePhase::Swapchain);
                if let Err(error) =
                    swapchain.recreate(&renderer.gpu, surface, width, height, &present)
                {
                    eprintln!("[unbound-app] Could not recreate swapchain: {error:?}");
                    self.swapchain_dirty = true;
                    let _ = self.finish_deferred_reveal(state, window, true);
                    if self.finish_deferred_hide(state, window, true)
                        && self.should_exit_zombie_now()
                    {
                        self.destroy_vulkan();
                        return Flow::Exit;
                    }
                    return Flow::Continue;
                }
                swapchain_recreated_this_frame = true;
                state
                    .pacer
                    .set_actual_present_mode(Some(swapchain.present_mode()));
                self.runtime.set_premultiplied_surface(
                    composite_alpha == CompositeAlphaMode::PreMultiplied,
                );
                let (actual_w, actual_h) = swapchain.extent();
                if crate::multi_window::should_retry_swapchain_after_recreate(
                    (width, height),
                    (actual_w, actual_h),
                ) {
                    self.swapchain_dirty = true;
                    state.pacer.request_immediate(now);
                    window.request_redraw();
                    if actual_w == 0 || actual_h == 0 {
                        let _ = self.finish_deferred_reveal(state, window, true);
                        if self.finish_deferred_hide(state, window, true)
                            && self.should_exit_zombie_now()
                        {
                            self.destroy_vulkan();
                            return Flow::Exit;
                        }
                        return Flow::Continue;
                    }
                } else {
                    self.committed_request = (width, height);
                    self.swapchain_dirty = false;
                }
                let _ = self.runtime.render_captures_mut().on_surface_resized();
                renderer.set_capture_epoch(self.runtime.render_captures().epoch());
                if let Err(error) = renderer.ensure_depth_size(actual_w, actual_h) {
                    eprintln!("[unbound-app] Could not resize depth buffer: {error:?}");
                }
            }
        }

        let (chain_w, chain_h) = self
            .swapchain
            .as_ref()
            .map_or((width, height), Swapchain::extent);
        self.runtime.sync_physical_viewport(
            Vec2::new(chain_w.max(1) as f32, chain_h.max(1) as f32),
            os_scale,
        );
        self.runtime.context_mut().window_maximized = window.is_maximized();
        self.runtime.context_mut().window_always_on_top = window.is_always_on_top();
        self.runtime.context_mut().window_fullscreen = window.is_fullscreen();
        self.runtime
            .sync_supports_global_window_positioning(window.supports_global_window_positioning());

        #[cfg(feature = "control-plane")]
        self.drain_control_plane();
        if let Some(callback) = self.on_frame.as_mut() {
            callback(&mut self.runtime);
        }
        if let Some(callback) = self.on_before_render_context.as_mut() {
            let has_gpu = self.renderer.is_some();
            let mut render_ctx = crate::BeforeRenderContext::new(&mut self.runtime, has_gpu);
            let dirty = callback(&mut render_ctx);
            if dirty != crate::DirtyFlags::NONE {
                self.runtime.mark(dirty);
            }
        }
        let _ = self.runtime.sync_snapshot_cache_pool();

        let mut should_exit_after_first_present = false;
        if !self.first_frame_presented {
            if let Some(handle) = self.preloaded_font_db.take() {
                let _ = handle.join();
            }
            self.startup_trace
                .mark(crate::startup_trace::StartupMilestone::TextReady);
        }
        let _ = self.runtime.tick_with_clock(dt, raw_dt);
        let mut report = self.runtime.frame(0.0);
        if !self.first_frame_presented {
            self.startup_trace
                .mark(crate::startup_trace::StartupMilestone::FirstFrameCpu);
        }
        if self.drain_runtime_commands(state, window) == Flow::Exit {
            return Flow::Exit;
        }
        if self.should_exit_zombie_now() {
            self.destroy_vulkan();
            return Flow::Exit;
        }

        self.sync_frame_pacing_from_context(state, Instant::now());
        let theme_changed = self.sync_theme(window);
        self.sync_appearance(window);

        let mut wait_device_lost = false;
        let mut wait_failed = false;
        if let Some(renderer) = &mut self.renderer {
            if let Err(error) = renderer.wait_for_previous_frame() {
                eprintln!("[unbound-app] Waiting for the previous frame failed: {error:?}");
                self.frame_dropped = true;
                wait_failed = true;
                if is_device_lost(&error) {
                    wait_device_lost = true;
                }
            }
        }
        if wait_device_lost {
            let _ = self.finish_deferred_reveal_with_context(state, window, true, false, true);
            let _ = self.finish_deferred_hide(state, window, true);
            return self.recover_gpu_or_trip_breaker(window, "wait_for_previous_frame: DeviceLost");
        }
        if wait_failed {
            if !report.atlas_uploads.is_empty() {
                self.runtime.clear_icon_atlas();
                self.runtime.request_full_rebuild();
                window.request_redraw();
            }
            let _ = self.finish_deferred_reveal(state, window, true);
            if self.finish_deferred_hide(state, window, true) && self.should_exit_zombie_now() {
                self.destroy_vulkan();
                return Flow::Exit;
            }
            return Flow::Continue;
        }

        let has_gpu_resource_ops = !report.external_texture_ops.is_empty()
            || !report.video_surface_ops.is_empty()
            || !report.bc7_ops.is_empty()
            || !report.tile_atlas_ops.is_empty()
            || !report.custom_viewports.is_empty()
            || self
                .renderer
                .as_ref()
                .is_some_and(unbound_gpu::Renderer::has_retired_vram_resources);
        if has_gpu_resource_ops
            && let Some(surf) = self.devtools_window.as_mut()
            && surf.bound_preview_target().is_some()
        {
            surf.wait_all_in_flight_and_unbind_preview();
            surf.mark_dirty();
        }
        self.process_external_texture_ops(report.external_texture_ops, window);
        self.process_managed_external_texture_ops(report.managed_external_texture_ops, window);
        self.process_video_surface_ops(report.video_surface_ops, &mut report.texture_blurs, window);
        let blur_backfilled = self.process_texture_blurs(&report.texture_blurs, window);
        if self.sync_custom_viewports(&report.custom_viewports, window) {
            self.frame_dropped = true;
            let _ = self.finish_deferred_reveal_with_context(state, window, true, false, true);
            let _ = self.finish_deferred_hide(state, window, true);
            return self.recover_gpu_or_trip_breaker(window, "sync_custom_viewports: DeviceLost");
        }
        self.process_bc7_ops(report.bc7_ops, window);
        self.process_tile_atlas_ops(report.tile_atlas_ops, window);

        let mut frame_presented = false;
        if !report.atlas_uploads.is_empty() {
            let upload_result = match (&self.renderer, &self.atlases) {
                (Some(renderer), Some(atlases)) => {
                    Some(atlases.upload_batch(&renderer.gpu, &report.atlas_uploads))
                }
                _ => None,
            };
            match upload_result {
                Some(Ok(())) => {}
                Some(Err(error)) => {
                    eprintln!("[unbound-app] Could not upload atlas glyphs: {error:?}");
                    self.frame_dropped = true;
                    if is_device_lost(&error) {
                        let _ = self
                            .finish_deferred_reveal_with_context(state, window, true, false, true);
                        let _ = self.finish_deferred_hide(state, window, true);
                        return self
                            .recover_gpu_or_trip_breaker(window, "atlas_upload_batch: DeviceLost");
                    }
                    self.runtime.clear_icon_atlas();
                    self.runtime.request_full_rebuild();
                    window.request_redraw();
                }
                None => {
                    self.frame_dropped = true;
                    self.runtime.clear_icon_atlas();
                    self.runtime.request_full_rebuild();
                    window.request_redraw();
                }
            }
        }
        if let Some(renderer) = &mut self.renderer {
            self.runtime
                .maintain_snapshot_cache_pool_before_present(renderer);
        }
        if state.take_surface_exposed() {
            self.frame_dropped = true;
        }
        let lm_policy_pre = self.runtime.ctx.motion_policy();
        let has_active_live_motion = crate::core_types::is_live_motion_actively_rendering(
            self.runtime.ctx.background_settings().mode,
            lm_policy_pre.reduced_motion,
            lm_policy_pre.effective_enabled(unbound_anim::MotionCategory::Decorative),
            state.minimized,
            self.residency.is_visible() && !self.was_suspended,
        );
        let short_circuit_present =
            crate::should_short_circuit_identical_present(crate::PresentShortCircuitInput {
                diff_identical: matches!(report.diff, unbound_widgets::diff::SceneDiff::Identical),
                first_frame_presented: self.first_frame_presented,
                swapchain_recreated_or_dirty: swapchain_recreated_this_frame
                    || self.swapchain_dirty,
                frame_dropped: self.frame_dropped,
                aux_changed: report.aux_changed,
                theme_changed,
                blur_backfilled,
                has_gpu_resource_or_atlas_ops: has_gpu_resource_ops
                    || !report.atlas_uploads.is_empty(),
                has_pending_window_transition_or_splash: self.deferred_reveal.is_pending()
                    || self.deferred_hide.is_pending()
                    || self.content_shield.requires_high_priority_redraw()
                    || self.splash_is_showing(),
                has_pending_render_capture: self.runtime.render_captures().is_armed()
                    || self.runtime.has_pending_post_frame_roi_capture_work(),
                has_active_live_motion,
            });
        if !short_circuit_present && let Some(renderer) = &mut self.renderer {
            if let Some(swapchain) = &mut self.swapchain {
                match swapchain.acquire_outcome(1_000_000_000) {
                    Ok(AcquireOutcome::Ready { image, suboptimal }) => {
                        if suboptimal {
                            self.swapchain_dirty = true;
                            window.request_redraw();
                        }
                        if self.scene_generation == 0
                            || report.diff.bumps_generation()
                            || self.frame_dropped
                            || blur_backfilled
                        {
                            self.scene_generation = self.scene_generation.wrapping_add(1).max(1);
                        }
                        let dirty_ranges = if self.frame_dropped || blur_backfilled {
                            &[][..]
                        } else {
                            report.diff.ranges()
                        };
                        let (actual_w, actual_h) = swapchain.extent();
                        let effective_scale = self.runtime.context().effective_scale();
                        let camera =
                            Camera::ui((actual_w as f32, actual_h as f32), effective_scale);
                        let active_theme = self.runtime.context().theme;
                        let active_palette = self.runtime.active_palette();
                        let backdrops = crate::collect_backdrops_for_theme(
                            &report.backdrops,
                            effective_scale,
                            active_theme,
                            &active_palette,
                            self.runtime.context().transparency_enabled,
                        );
                        if renderer.has_retired_vram_resources() {
                            if self.runtime.has_active_vram_readback() {
                                self.runtime
                                    .flush_active_vram_readback_before_reclaim(renderer);
                            }
                            if let Some(surf) = self.devtools_window.as_mut()
                                && surf.has_any_bound_preview()
                            {
                                surf.wait_all_in_flight_and_unbind_preview();
                                surf.mark_dirty();
                            }
                        }
                        if self.runtime.render_captures().has_pending_gpu_destroy() {
                            let _ = renderer.wait_all_in_flight_and_unbind_preview();
                            self.runtime.clear_bound_frame_preview_slots();
                            if let Some(surf) = self.devtools_window.as_mut() {
                                surf.wait_all_in_flight_and_unbind_preview();
                                surf.mark_dirty();
                            }
                            let gpu = renderer.shared_gpu();
                            let _ = self
                                .runtime
                                .render_captures_mut()
                                .flush_pending_gpu_destroy(&gpu);
                        }
                        self.runtime.prepare_docked_vram_preview(renderer);
                        let _ = self.runtime.prepare_docked_preview_slots(renderer);
                        let _ = self.runtime.poll_pending_frame_pixel_history(renderer);
                        let _ = self.runtime.poll_pending_frame_export(renderer);
                        let _ = self.runtime.poll_pending_clipboard_screenshot(renderer);
                        renderer
                            .set_live_diagnostic_mode(self.runtime.desired_live_diagnostic_mode());
                        let canvas_camera = self.runtime.resolved_canvas_gpu_camera();
                        let perf_active = self.runtime.is_performance_monitor_active();
                        let host_primitive_count = self.runtime.host_primitive_count();
                        let host_backdrop_count = self.runtime.host_backdrop_count();
                        let host_offset = self.runtime.last_host_offset();
                        let content_vp = self.runtime.devtools_content_viewport();
                        let host_extent = crate::render_capture_store::compute_host_capture_extent(
                            swapchain.extent(),
                            (content_vp.size.x, content_vp.size.y),
                            self.runtime.ctx.effective_scale(),
                        );
                        let capture_armed = self.runtime.render_captures().is_armed();
                        let capture_custom_viewports = if capture_armed {
                            crate::render_capture_store::snapshot_custom_viewports(
                                self.runtime.last_custom_viewports(),
                            )
                        } else {
                            Vec::new()
                        };
                        self.runtime.sync_renderer_exploded_view(renderer);
                        self.runtime.sync_renderer_compare_diff_params(renderer);
                        let pending_roi_ticket =
                            self.runtime.prepare_post_frame_roi_capture(renderer);
                        let (lm_w, lm_h) = swapchain.extent();
                        let lm_visible = self.residency.is_visible() && !self.was_suspended;
                        let lm_elapsed = self.live_motion_epoch.elapsed().as_secs_f64();
                        let lm_policy = self.runtime.ctx.motion_policy();
                        let lm_anim_decorative =
                            lm_policy.effective_enabled(unbound_anim::MotionCategory::Decorative);
                        let lm_accent = self
                            .runtime
                            .ctx
                            .system_accent
                            .or(self
                                .runtime
                                .ctx
                                .follow_system_accent
                                .then_some(self.runtime.ctx.os_system_accent)
                                .flatten())
                            .unwrap_or_else(|| {
                                if self.runtime.ctx.theme == unbound_theme::ThemeKind::Light {
                                    self.runtime.ctx.accent.light_ramp().0
                                } else {
                                    self.runtime.ctx.accent.dark_ramp().0
                                }
                            });
                        let lm_pc = compute_live_motion_push_constants(
                            &mut self.live_motion_clock,
                            self.runtime.ctx.background_settings(),
                            self.runtime.ctx.theme,
                            lm_accent,
                            [lm_w as f32, lm_h as f32],
                            lm_elapsed,
                            lm_visible,
                            self.runtime.effective_window_active(),
                            lm_policy.reduced_motion,
                            lm_anim_decorative,
                        );
                        if lm_pc.is_some()
                            && unbound_widgets::LiveMotionFrameSchedule::next_step_delay(
                                lm_policy.reduced_motion,
                                lm_anim_decorative,
                                !lm_visible,
                            )
                            .is_some()
                        {
                            self.runtime.ctx.request_animation_frame();
                            self.runtime
                                .request_animation_demand(crate::AnimationDemand::Continuous);
                        }
                        let (scene_data, render_captures) =
                            self.runtime.scene_and_render_captures_mut();
                        let capture_node_spans = if capture_armed {
                            crate::render_capture_store::snapshot_node_spans(
                                &scene_data.node_spans,
                                host_primitive_count.min(scene_data.primitives.len()),
                            )
                        } else {
                            Vec::new()
                        };
                        let scene = crate::scene_upload_with_canvas_camera(
                            scene_data,
                            &backdrops,
                            camera,
                            canvas_camera,
                            self.scene_generation,
                            dirty_ranges,
                            report.aux_changed,
                        );

                        let _ = renderer.set_timing_enabled(perf_active);
                        crate::sync_scene_inspector_params(renderer, scene_data);
                        let clear_alpha = self.appearance.applied_clear_alpha();
                        renderer.set_clear_alpha(clear_alpha);
                        renderer.set_live_motion(lm_pc);
                        let frame_damage =
                            if self.frame_dropped || blur_backfilled || lm_pc.is_some() {
                                None
                            } else {
                                report.damage_rect
                            };
                        let render_started = Instant::now();
                        let mut present_damage = None;
                        let render_ok =
                            match crate::render_capture_store::render_frame_with_capture_isolation(
                                render_captures,
                                renderer,
                                &scene,
                                swapchain,
                                &image,
                                frame_damage,
                                host_primitive_count,
                                host_backdrop_count,
                                [host_offset.x, host_offset.y],
                                host_extent,
                                capture_node_spans,
                                capture_custom_viewports,
                                render_started,
                            ) {
                                Err(ref err) => {
                                    self.frame_dropped = true;
                                    if is_device_lost(err) {
                                        eprintln!(
                                            "[unbound-app] GPU device lost during render. Triggering recovery..."
                                        );
                                        let _ = self.finish_deferred_reveal_with_context(
                                            state, window, true, false, true,
                                        );
                                        let _ = self.finish_deferred_hide(state, window, true);
                                        return self.recover_gpu_or_trip_breaker(
                                            window,
                                            "render_into_swapchain: DeviceLost",
                                        );
                                    }
                                    eprintln!("[unbound-app] render failed: {err:?}");
                                    self.swapchain_dirty = true;
                                    false
                                }
                                Ok((_, dmg)) => {
                                    if let Some(ticket) = pending_roi_ticket
                                        && let Some(roi_result) =
                                            renderer.take_post_frame_roi_capture()
                                        && matches!(
                                            self.runtime.finish_post_frame_roi_capture(
                                                ticket, roi_result, renderer,
                                            ),
                                            Some(
                                                crate::SnapshotInsertOutcome::Inserted { .. }
                                                    | crate::SnapshotInsertOutcome::OverwrittenInPlace { .. }
                                            )
                                        )
                                        && self
                                            .runtime
                                            .should_request_redraw_after_snapshot_commit(ticket.key)
                                    {
                                        state.pacer.request_frame(Instant::now());
                                        window.request_redraw();
                                    }
                                    present_damage = dmg;
                                    self.frame_dropped = false;
                                    let render_ms = render_started.elapsed().as_secs_f32() * 1000.0;
                                    let incremental_upload = !matches!(
                                        report.diff,
                                        unbound_widgets::diff::SceneDiff::Whole
                                    );
                                    self.runtime.finish_gpu_frame_telemetry(
                                        renderer,
                                        swapchain.estimated_vram_bytes(),
                                        render_ms,
                                        incremental_upload,
                                    );
                                    state.pacer.record_active_frame_timing(
                                        render_ms,
                                        renderer.last_lightweight_gpu_timing(),
                                        renderer.timestamp_query_supported(),
                                    );
                                    if self
                                        .runtime
                                        .sync_vram_inspector(renderer, swapchain.vram_meta())
                                    {
                                        window.request_redraw();
                                        if let Some(surf) = self.devtools_window.as_mut() {
                                            surf.mark_dirty();
                                        }
                                    }
                                    if self.runtime.has_active_vram_export() {
                                        window.request_redraw();
                                    }
                                    if let Some(atlases) = &self.atlases {
                                        self.runtime.sync_icon_atlas_page_sizes(atlases);
                                    }
                                    true
                                }
                            };

                        if !render_ok {
                            let _ = self.finish_deferred_reveal(state, window, true);
                            if self.finish_deferred_hide(state, window, true)
                                && self.should_exit_zombie_now()
                            {
                                self.destroy_vulkan();
                                return Flow::Exit;
                            }
                            return Flow::Continue;
                        }

                        crate::crash::GLOBAL_FLIGHT_RECORDER
                            .set_phase(crate::crash::FlightFramePhase::Present);
                        let present_ok = match swapchain.present_outcome_with_damage(
                            &renderer.gpu,
                            image.index,
                            image.render_finished,
                            present_damage,
                        ) {
                            Ok(unbound_gpu::surface::PresentOutcome::Optimal) => true,
                            Ok(unbound_gpu::surface::PresentOutcome::Recreate) => {
                                self.swapchain_dirty = true;
                                state.resize.mark_out_of_date(unbound_platform::Extent::new(
                                    actual_w, actual_h,
                                ));
                                state.pacer.request_immediate(Instant::now());
                                window.request_redraw();
                                true
                            }
                            Err(ref err) => {
                                if is_device_lost(err) {
                                    eprintln!(
                                        "[unbound-app] GPU device lost during present. Triggering recovery..."
                                    );
                                    let _ = self.finish_deferred_reveal_with_context(
                                        state, window, true, false, true,
                                    );
                                    let _ = self.finish_deferred_hide(state, window, true);
                                    return self.recover_gpu_or_trip_breaker(
                                        window,
                                        "present_outcome: DeviceLost",
                                    );
                                }
                                self.swapchain_dirty = true;
                                false
                            }
                        };
                        if present_ok {
                            frame_presented = true;
                            if !self.first_frame_presented {
                                self.first_frame_presented = true;
                                self.spawn_splash_wake_timer();
                                if self.deferred_show_on_first_frame {
                                    self.deferred_show_on_first_frame = false;
                                    window.set_visible(true);
                                    state.visible = true;
                                    state.pacer.set_visible(true);
                                    self.residency.set_visible(true);
                                    if cfg!(not(windows))
                                        || self
                                            .renderer
                                            .as_ref()
                                            .is_some_and(|r| r.gpu.is_software_rasterizer())
                                    {
                                        state.mark_surface_exposed();
                                        state.pacer.request_immediate(Instant::now());
                                        window.request_redraw();
                                    }
                                }
                                self.startup_trace
                                    .mark(crate::startup_trace::StartupMilestone::FirstPresent);
                                if !self.post_present_warmup_triggered
                                    && self.runtime.host_capabilities().desktop_startup_warmup
                                    && !self.startup_trace.exit_after_first_present()
                                {
                                    self.post_present_warmup_triggered = true;
                                    let _ = unbound_text::trigger_background_font_scan();
                                    if let Some(r) = self.renderer.as_ref() {
                                        let _ = r.spawn_tier1_warmup();
                                    }
                                }
                                self.startup_trace
                                    .mark(crate::startup_trace::StartupMilestone::InteractiveReady);
                                let _ = self.startup_trace.emit_to(&mut std::io::stderr());
                                if self.startup_trace.exit_after_first_present() {
                                    should_exit_after_first_present = true;
                                }
                            }
                            if !self.software_surface_committed
                                && self
                                    .renderer
                                    .as_ref()
                                    .is_some_and(|r| r.gpu.is_software_rasterizer())
                                && window.is_visible() == Some(true)
                            {
                                let _ = window.commit_software_present_surface();
                                self.software_surface_committed = true;
                            }
                        }
                        let presented_at = Instant::now();
                        state.pacer.on_present(presented_at);
                        self.runtime
                            .context_mut()
                            .sync_frame_pacing_telemetry(state.pacer.telemetry(presented_at));
                        self.runtime
                            .context_mut()
                            .sync_frame_headroom(state.pacer.frame_headroom(presented_at));
                        self.gpu_recovery_breaker.record_healthy_frame();
                    }
                    Ok(AcquireOutcome::OutOfDate) => {
                        self.swapchain_dirty = true;
                        self.frame_dropped = true;
                        state
                            .resize
                            .mark_out_of_date(unbound_platform::Extent::new(width, height));
                        state.pacer.request_immediate(Instant::now());
                        window.request_redraw();
                    }
                    Err(ref err) if is_device_lost(err) => {
                        self.frame_dropped = true;
                        eprintln!(
                            "[unbound-app] GPU device lost during acquire. Triggering recovery..."
                        );
                        let _ = self
                            .finish_deferred_reveal_with_context(state, window, true, false, true);
                        let _ = self.finish_deferred_hide(state, window, true);
                        return self
                            .recover_gpu_or_trip_breaker(window, "acquire_outcome: DeviceLost");
                    }
                    _ => {
                        self.frame_dropped = true;
                    }
                }
            }
        } else if short_circuit_present {
            self.runtime
                .clear_snapshot_pool_suppress_auto_capture_this_frame();
            let skipped_at = Instant::now();
            state.pacer.on_skipped_present(skipped_at);
            self.runtime
                .context_mut()
                .sync_frame_pacing_telemetry(state.pacer.telemetry(skipped_at));
            self.runtime
                .context_mut()
                .sync_frame_headroom(state.pacer.frame_headroom(skipped_at));
        }

        if self.deferred_reveal.is_pending() {
            let _ = self.finish_deferred_reveal_with_context(
                state,
                window,
                !frame_presented,
                swapchain_recreated_this_frame,
                false,
            );
        }

        let hid_deferred_window = self.deferred_hide.is_pending()
            && self.finish_deferred_hide(state, window, !frame_presented);
        if hid_deferred_window && self.should_exit_zombie_now() {
            self.destroy_vulkan();
            return Flow::Exit;
        }

        if let Some(metrics) = &self.frame_metrics {
            if let Some(cfg) = self.title_bar_config {
                let eff = self.runtime.context().effective_scale();
                let max_rect = if cfg.enabled && cfg.show_maximize {
                    let regions = TitleBarRegions::compute_for_config(
                        self.runtime.context().viewport.x,
                        &cfg,
                        self.splash_is_showing(),
                    );
                    (regions.max_btn.size.x > 0.0)
                        .then_some(regions.max_btn)
                        .filter(|rect| !overlay_occludes_caption_rect(&self.runtime, *rect))
                } else {
                    None
                };
                metrics.apply_caption_hit_contract(max_rect, eff, os_scale);
            } else {
                sync_caption_hit_contract(&self.runtime, metrics, os_scale);
            }
        }

        self.sync_devtools_window_lifecycle();
        if let Some(surf) = self.devtools_window.as_mut() {
            let is_perf_panel = self.runtime.inspector().devtools().active_panel
                == unbound_devtools::DevToolsPanel::Performance;
            let host_changed = !matches!(report.diff, unbound_widgets::diff::SceneDiff::Identical)
                || report.aux_changed;
            if is_perf_panel || host_changed {
                surf.mark_dirty_throttled(Instant::now());
            }
        }
        let keep_animating = !hid_deferred_window
            && (self.runtime.has_active_animations() || self.runtime.has_pending_dirty());
        state.pacer.set_animating(keep_animating);

        let ime_needed = self.runtime.context().is_ime_allowed();
        if self.ime_allowed != Some(ime_needed) {
            self.ime_allowed = Some(ime_needed);
            window.set_ime_allowed(ime_needed);
        }
        let computed_area = focused_ime_cursor_area(&self.runtime);
        let explicit_override = std::mem::take(&mut self.explicit_ime_area_set);
        if let Some((x, y, width, height)) = self
            .ime_cursor_sync
            .resolve_auto_update(computed_area, explicit_override)
        {
            window.set_ime_cursor_area(
                unbound_platform::PhysicalPosition::new(x, y),
                unbound_platform::PhysicalSize::new(width, height),
            );
        }

        if should_exit_after_first_present {
            self.destroy_vulkan();
            return Flow::Exit;
        }
        Flow::Continue
    }
}

impl<A: Application> Drop for WindowedRunner<A> {
    fn drop(&mut self) {
        self.destroy_vulkan();
    }
}

pub struct WindowedRunOptions<A: Application> {
    pub host_capabilities: crate::host_capabilities::HostCapabilities,
    pub config: WindowConfig,
    pub app: A,
    pub app_icon: Option<crate::icon::AppIcon>,
    pub on_hwnd: Option<Box<dyn FnMut(isize) + Send + 'static>>,
    #[allow(clippy::type_complexity)]
    pub on_frame: Option<Box<dyn FnMut(&mut AppRuntime<A>) + Send + 'static>>,
    pub on_before_render_context: Option<SingleWindowBeforeRenderContextHook<A>>,
    #[cfg(feature = "control-plane")]
    pub control_plane_config: crate::control_plane::ControlPlaneConfig,
}

impl<A: Application> WindowedRunOptions<A> {
    #[must_use]
    pub fn new(
        profile: crate::host_capabilities::HostProfile,
        config: WindowConfig,
        app: A,
    ) -> Self {
        Self::with_capabilities(profile.capabilities(), config, app)
    }

    #[must_use]
    pub fn with_capabilities(
        host_capabilities: crate::host_capabilities::HostCapabilities,
        config: WindowConfig,
        app: A,
    ) -> Self {
        Self {
            host_capabilities,
            config,
            app,
            app_icon: None,
            on_hwnd: None,
            on_frame: None,
            on_before_render_context: None,
            #[cfg(feature = "control-plane")]
            control_plane_config: crate::control_plane::ControlPlaneConfig::default()
                .with_policy(host_capabilities.control_plane_policy),
        }
    }

    #[must_use]
    pub fn with_app_icon(mut self, icon: crate::icon::AppIcon) -> Self {
        self.app_icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_hwnd_callback(mut self, on_hwnd: impl FnMut(isize) + Send + 'static) -> Self {
        self.on_hwnd = Some(Box::new(on_hwnd));
        self
    }

    #[must_use]
    pub fn with_frame_callback(
        mut self,
        on_frame: impl FnMut(&mut AppRuntime<A>) + Send + 'static,
    ) -> Self {
        self.on_frame = Some(Box::new(on_frame));
        self
    }

    #[must_use]
    pub fn with_before_render_context(
        mut self,
        hook: impl FnMut(&mut crate::BeforeRenderContext<'_, A>) -> crate::DirtyFlags + Send + 'static,
    ) -> Self {
        self.on_before_render_context = Some(Box::new(hook));
        self
    }

    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_control_plane_config(
        mut self,
        config: crate::control_plane::ControlPlaneConfig,
    ) -> Self {
        self.control_plane_config = config;
        self
    }

    #[must_use]
    pub fn resolve_window_config(&self) -> WindowConfig {
        self.host_capabilities
            .apply_to_window_config(self.config.clone())
    }

    #[must_use]
    pub const fn should_run_desktop_startup_warmup(&self) -> bool {
        self.host_capabilities.desktop_startup_warmup
    }

    #[must_use]
    pub const fn should_route_headless(&self, launch: crate::launch::LaunchOptions) -> bool {
        self.host_capabilities.effective_headless_routing(launch)
    }

    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn resolve_control_plane_config(
        &self,
        launch: crate::launch::LaunchOptions,
    ) -> crate::control_plane::ControlPlaneConfig {
        self.control_plane_config
            .clone()
            .apply_launch_options_for_host(launch, &self.host_capabilities)
    }
}

pub fn run_windowed_with_host<A: Application + 'static>(
    profile: crate::host_capabilities::HostProfile,
    app: A,
    config: WindowConfig,
) -> Result<(), PlatformError> {
    run_windowed_with_options(WindowedRunOptions::new(profile, config, app))
}

pub fn run_windowed_with_options<A: Application + 'static>(
    options: WindowedRunOptions<A>,
) -> Result<(), PlatformError> {
    let launch = crate::launch::launch_options();
    run_windowed_with_options_and_launch(options, launch)
}

pub fn run_windowed_with_options_and_launch<A: Application + 'static>(
    options: WindowedRunOptions<A>,
    launch: crate::launch::LaunchOptions,
) -> Result<(), PlatformError> {
    let host_capabilities = options.host_capabilities;
    let mut config = host_capabilities.apply_to_window_config(options.config);
    if host_capabilities.effective_headless_routing(launch) {
        let on_frame: Option<WindowedHeadlessFrameCallback<A>> =
            match (options.on_frame, options.on_before_render_context) {
                (Some(mut f), Some(mut brc)) => {
                    Some(Box::new(move |runtime: &mut AppRuntime<A>| {
                        f(runtime);
                        let mut render_ctx = crate::BeforeRenderContext::new(runtime, false);
                        let dirty = brc(&mut render_ctx);
                        if dirty != crate::DirtyFlags::NONE {
                            runtime.mark(dirty);
                        }
                    }))
                }
                (Some(f), None) => Some(f),
                (None, Some(mut brc)) => Some(Box::new(move |runtime: &mut AppRuntime<A>| {
                    let mut render_ctx = crate::BeforeRenderContext::new(runtime, false);
                    let dirty = brc(&mut render_ctx);
                    if dirty != crate::DirtyFlags::NONE {
                        runtime.mark(dirty);
                    }
                })),
                (None, None) => None,
            };
        #[cfg(feature = "control-plane")]
        let ctl_cfg = Some(options.control_plane_config);
        return run_windowed_headless(
            options.app,
            &config,
            host_capabilities,
            on_frame,
            launch,
            #[cfg(feature = "control-plane")]
            ctl_cfg,
        );
    }

    let resolved_icon = options.app_icon.or_else(|| {
        host_capabilities
            .default_window_icon
            .then(crate::icon::AppIcon::framework_default)
    });
    if let Some(ref icon) = resolved_icon {
        let initial_dark = unbound_platform::system_prefers_dark_mode().unwrap_or(false);
        config = icon.apply_to_window_config_for_theme(config, initial_dark);
    }

    let warmup = host_capabilities
        .desktop_startup_warmup
        .then(|| crate::startup_warmup::prepare_startup_warmup(&mut config, "Unbound App", None));

    let mut runner =
        WindowedRunner::with_host_capabilities(options.app, &config, host_capabilities);
    runner.app_icon = resolved_icon;
    #[cfg(feature = "control-plane")]
    {
        runner.control_config = options
            .control_plane_config
            .apply_launch_options_for_host(launch, &host_capabilities);
    }
    if let Some(on_hwnd) = options.on_hwnd {
        runner.on_hwnd_created = Some(on_hwnd);
    }
    if let Some(on_frame) = options.on_frame {
        runner.on_frame = Some(on_frame);
    }
    if let Some(on_brc) = options.on_before_render_context {
        runner.on_before_render_context = Some(on_brc);
    }
    if let Some(warmup) = warmup {
        runner = runner.with_startup_warmup(warmup);
    }
    PlatformWindow::new(&config)?.run(runner)
}

type WindowedHeadlessFrameCallback<A> = Box<dyn FnMut(&mut AppRuntime<A>)>;

pub type SingleWindowBeforeRenderContextHook<A> =
    Box<dyn FnMut(&mut crate::BeforeRenderContext<'_, A>) -> crate::DirtyFlags + Send + 'static>;

fn run_windowed_headless<A: Application + 'static>(
    app: A,
    config: &WindowConfig,
    host_capabilities: crate::host_capabilities::HostCapabilities,
    on_frame: Option<WindowedHeadlessFrameCallback<A>>,
    launch: crate::launch::LaunchOptions,
    #[cfg(feature = "control-plane")] control_plane_config: Option<
        crate::control_plane::ControlPlaneConfig,
    >,
) -> Result<(), PlatformError> {
    #[cfg(feature = "control-plane")]
    {
        let ctl_cfg = control_plane_config
            .unwrap_or_else(|| {
                crate::control_plane::ControlPlaneConfig::default()
                    .with_policy(host_capabilities.control_plane_policy)
            })
            .apply_launch_options_for_host(launch, &host_capabilities);
        match launch.mode {
            crate::launch::LaunchMode::HeadlessService => {
                crate::control_plane::run_headless_service_host(ctl_cfg, Vec::new(), None, None)
                    .map_err(|err| PlatformError::EventLoop(err.to_string()))
            }
            crate::launch::LaunchMode::HeadlessUi | crate::launch::LaunchMode::HeadlessSmoke => {
                let (w, h) = launch.resolve_viewport(config.width, config.height);
                let hooks = crate::control_plane::HeadlessSingleWindowHooks {
                    host_capabilities,
                    on_frame,
                    smoke_frames: launch.is_smoke().then_some(2),
                    ..crate::control_plane::HeadlessSingleWindowHooks::default()
                };
                crate::control_plane::run_headless_control_host_with_hooks(
                    app, ctl_cfg, w, h, hooks, None,
                )
                .map_err(|err| PlatformError::EventLoop(err.to_string()))
            }
            crate::launch::LaunchMode::Windowed => Ok(()),
        }
    }

    #[cfg(not(feature = "control-plane"))]
    {
        if launch.offscreen {
            let _ = (app, config, on_frame, host_capabilities);
            return Err(PlatformError::EventLoop(
                "offscreen headless rendering requires the `control-plane` and `offscreen` features"
                    .to_owned(),
            ));
        }
        if launch.is_smoke() {
            let (w, h) = launch.resolve_viewport(config.width, config.height);
            let mut runtime = AppRuntime::with_host_capabilities(
                app,
                Vec2::new(w as f32, h as f32),
                host_capabilities,
            );
            let mut on_frame = on_frame;
            for _ in 0..2 {
                if let Some(ref mut cb) = on_frame {
                    cb(&mut runtime);
                }
                let _ = runtime.tick(1.0 / 60.0);
                let _ = runtime.frame(0.0);
            }
            return Ok(());
        }
        let _ = (app, config, on_frame, host_capabilities);
        Err(PlatformError::EventLoop(
            "headless host requires the `control-plane` feature".to_owned(),
        ))
    }
}

fn overlay_occludes_caption_rect<A: crate::Application>(
    runtime: &crate::AppRuntime<A>,
    caption_rect: unbound_math::Rect,
) -> bool {
    runtime.overlays().stack().entries().iter().any(|entry| {
        !entry.anchor_clipped
            && !matches!(entry.kind, unbound_widgets::OverlayKind::Tooltip)
            && entry.bounds.size.x > 0.0
            && entry.bounds.size.y > 0.0
            && entry.bounds.origin.x < caption_rect.max().x
            && entry.bounds.max().x > caption_rect.origin.x
            && entry.bounds.origin.y < caption_rect.max().y
            && entry.bounds.max().y > caption_rect.origin.y
    })
}

pub(crate) fn sync_caption_hit_contract<A: crate::Application>(
    runtime: &crate::AppRuntime<A>,
    metrics: &unbound_platform::FrameHitMetrics,
    os_scale: f32,
) {
    let effective_scale = runtime.context().effective_scale();
    let (_, max_id, _) = runtime.primary_title_bar_buttons().unwrap_or((
        unbound_widgets::TITLE_BAR_MINIMIZE_ID,
        unbound_widgets::TITLE_BAR_MAXIMIZE_ID,
        unbound_widgets::TITLE_BAR_CLOSE_ID,
    ));
    let max_rect = runtime
        .widget_rect(max_id)
        .filter(|rect| !overlay_occludes_caption_rect(runtime, *rect));
    metrics.apply_caption_hit_contract(max_rect, effective_scale, os_scale);
}

#[expect(clippy::too_many_arguments)]
pub(crate) fn compute_live_motion_push_constants(
    clock: &mut unbound_widgets::LiveMotionClock,
    bg: &unbound_theme::BackgroundSettings,
    theme_kind: unbound_theme::ThemeKind,
    accent: unbound_math::Color,
    resolution: [f32; 2],
    elapsed_secs: f64,
    visible: bool,
    window_active: bool,
    reduced_motion: bool,
    anim_decorative: bool,
) -> Option<unbound_gpu::LiveMotionPushConstants> {
    if bg.mode != unbound_theme::BackgroundMode::LiveMotion || !visible || bg.opacity <= 0.001 {
        return None;
    }
    let phase = clock.advance(
        elapsed_secs,
        bg.live_motion.clamped_speed(),
        bg.live_motion.slow_when_unfocused,
        window_active,
        reduced_motion,
        anim_decorative,
    ) as f32;
    let to_u8 =
        |v: f32| (unbound_math::color::linear_to_srgb(v).clamp(0.0, 1.0) * 255.0).round() as u8;
    let accent_rgba = [to_u8(accent.r), to_u8(accent.g), to_u8(accent.b), 255];
    Some(unbound_widgets::build_live_motion_push_constants(
        resolution,
        phase,
        bg.opacity,
        bg.scrim_strength,
        theme_kind,
        accent_rgba,
        &bg.live_motion,
        reduced_motion || !anim_decorative,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppContext, AppEvent, DirtyFlags, EventOutcome, ViewBuilder};
    use unbound_input::PointerButton;
    use unbound_platform::{Extent, PresentWaitPolicy, RenderThrottlePolicy};

    struct DummyApp;
    impl Application for DummyApp {
        type State = ();
        fn init(&mut self, _: &mut AppContext) {}
        fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
    }

    #[test]
    fn throttle_suspends_on_minimized_or_occluded_and_recovers_dirty_frame() {
        let config = WindowConfig::default();
        let mut runner = WindowedRunner::new(DummyApp, &config);
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state
            .pacer
            .set_throttle_policy(RenderThrottlePolicy::default());

        assert!(!runner.should_skip_frame_for_throttle(&state));

        state.pacer.set_minimized(true);
        assert!(runner.should_skip_frame_for_throttle(&state));
        assert!(runner.was_suspended);

        state.pacer.set_minimized(false);
        assert!(!runner.should_skip_frame_for_throttle(&state));
        assert!(!runner.was_suspended);
        assert!(runner.frame_dropped);
        assert_ne!(runner.runtime().dirty(), DirtyFlags::NONE);
        assert!(runner.runtime().needs_full_rebuild());

        runner.frame_dropped = false;
        let _ = runner.runtime_mut().frame(0.0);
        assert!(!runner.runtime().needs_full_rebuild());
        state.pacer.set_occluded(true);
        assert!(runner.should_skip_frame_for_throttle(&state));
        state.pacer.set_occluded(false);
        assert!(!runner.should_skip_frame_for_throttle(&state));
        assert!(runner.frame_dropped);
        assert!(runner.runtime().needs_full_rebuild());
    }

    #[test]
    fn single_window_runner_dispatches_system_session_and_minimized_events() {
        struct SessionRecorderApp {
            seen: Vec<AppEvent>,
        }

        impl Application for SessionRecorderApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut (),
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::SystemSession(_) | AppEvent::WindowMinimized(_) => {
                        self.seen.push(event);
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }
            fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
        }

        let config = WindowConfig::default();
        let mut runner = WindowedRunner::new(SessionRecorderApp { seen: Vec::new() }, &config);
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );

        assert!(runner.apply_system_session_event(&mut state, SystemSessionEvent::SessionLocked));
        assert!(runner.apply_system_session_event(&mut state, SystemSessionEvent::PowerSuspending));
        assert!(runner.apply_system_session_event(&mut state, SystemSessionEvent::PowerResumed));
        assert!(runner.apply_system_session_event(&mut state, SystemSessionEvent::SessionUnlocked));
        assert!(!runner.apply_minimized_event(&mut state, true));
        assert!(runner.apply_minimized_event(&mut state, false));

        assert_eq!(
            runner.runtime().app().seen,
            vec![
                AppEvent::SystemSession(SystemSessionEvent::SessionLocked),
                AppEvent::SystemSession(SystemSessionEvent::PowerSuspending),
                AppEvent::SystemSession(SystemSessionEvent::PowerResumed),
                AppEvent::SystemSession(SystemSessionEvent::SessionUnlocked),
                AppEvent::WindowMinimized(true),
                AppEvent::WindowMinimized(false),
            ]
        );
    }

    #[test]
    fn minimized_occluded_and_visibility_restore_force_full_rebuild_even_without_throttled_tick() {
        let config = WindowConfig::default();
        let mut runner = WindowedRunner::new(DummyApp, &config);
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state
            .pacer
            .set_throttle_policy(RenderThrottlePolicy::default());

        let _ = runner.runtime_mut().frame(0.0);
        runner.frame_dropped = false;
        runner.swapchain_dirty = false;
        assert!(!runner.runtime().needs_full_rebuild());

        assert!(!runner.apply_minimized_event(&mut state, true));
        assert!(runner.was_suspended);
        assert!(runner.apply_minimized_event(&mut state, false));
        assert!(!runner.was_suspended);
        assert!(runner.frame_dropped);
        assert!(runner.swapchain_dirty);
        assert_eq!(runner.runtime().dirty(), DirtyFlags::ALL);
        assert!(runner.runtime().needs_full_rebuild());

        let _ = runner.runtime_mut().frame(0.0);
        runner.frame_dropped = false;
        runner.swapchain_dirty = false;
        assert!(!runner.apply_occluded_event(&mut state, true));
        assert!(runner.was_suspended);
        assert!(runner.apply_occluded_event(&mut state, false));
        assert!(!runner.was_suspended);
        assert!(runner.frame_dropped);
        assert_eq!(runner.runtime().dirty(), DirtyFlags::ALL);
        assert!(runner.runtime().needs_full_rebuild());

        let _ = runner.runtime_mut().frame(0.0);
        runner.frame_dropped = false;
        runner.swapchain_dirty = false;
        assert!(!runner.apply_visibility_changed_event(&mut state, false));
        assert!(runner.was_suspended);
        assert!(runner.apply_visibility_changed_event(&mut state, true));
        assert!(!runner.was_suspended);
        assert!(runner.frame_dropped);
        assert!(runner.swapchain_dirty);
        assert_eq!(runner.runtime().dirty(), DirtyFlags::ALL);
        assert!(runner.runtime().needs_full_rebuild());
    }

    #[test]
    fn popup_pointer_maps_with_screen_origin_offset_and_effective_scale() {
        let config = WindowConfig::default();
        let mut runner = WindowedRunner::new(DummyApp, &config);
        runner.main_screen_origin = (100, 200);
        runner
            .runtime_mut()
            .sync_physical_viewport(Vec2::new(1600.0, 1200.0), 2.0);
        let popup_rect = unbound_platform::ScreenRect::new(900, 300, 200, 160);
        let logical = runner.map_popup_pointer_to_main_logical(popup_rect, 40.0, 20.0);
        assert!((logical.x - 420.0).abs() < 1e-4);
        assert!((logical.y - 60.0).abs() < 1e-4);
    }

    #[test]
    fn pointer_activity_wakes_pacer_from_idle_state() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state
            .pacer
            .set_throttle_policy(RenderThrottlePolicy::default());
        let now = Instant::now();
        state.pacer.note_activity(now);
        assert_eq!(
            state.pacer.throttle_state(now),
            unbound_platform::RenderThrottleState::Active
        );
    }

    #[test]
    fn default_throttle_policy_keeps_unfocused_visible_window_active_in_runner() {
        let config = WindowConfig::default();
        let mut runner = WindowedRunner::new(DummyApp, &config);
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state
            .pacer
            .set_throttle_policy(RenderThrottlePolicy::default());

        let now = Instant::now();
        state.pacer.note_activity(now);
        state.pacer.set_focused(false);
        let after_grace = now + std::time::Duration::from_secs(5);
        assert_eq!(
            state.pacer.throttle_state(after_grace),
            unbound_platform::RenderThrottleState::Active
        );
        assert!(!runner.should_skip_frame_for_throttle(&state));
    }

    #[test]
    fn translate_pointer_button_preserves_side_buttons() {
        assert_eq!(
            translate_pointer_button(MouseButton::Back),
            Some(PointerButton::Back)
        );
        assert_eq!(
            translate_pointer_button(MouseButton::Forward),
            Some(PointerButton::Forward)
        );
        assert_eq!(
            translate_pointer_button(MouseButton::Other(1)),
            Some(PointerButton::Back)
        );
        assert_eq!(
            translate_pointer_button(MouseButton::Other(2)),
            Some(PointerButton::Forward)
        );
        assert_eq!(translate_pointer_button(MouseButton::Other(3)), None);
    }

    #[test]
    fn window_runner_exposes_outer_geometry_and_screen_hit_testing() {
        let config = WindowConfig {
            width: 960,
            height: 640,
            position: WindowPosition::Physical { x: 120, y: 80 },
            ..WindowConfig::default()
        };
        let mut runner = WindowedRunner::new(DummyApp, &config);
        assert_eq!(runner.outer_position(), (120, 80));
        assert_eq!(runner.outer_bounds(), ScreenRect::new(120, 80, 960, 640));

        runner.primary_window_id = Some(WindowId(11));
        runner.set_outer_bounds(ScreenRect::new(300, 200, 800, 500));

        assert_eq!(runner.outer_position(), (300, 200));
        assert_eq!(runner.outer_bounds(), ScreenRect::new(300, 200, 800, 500));
        assert_eq!(runner.runtime().outer_position(), (300, 200));
        assert_eq!(
            runner.runtime().outer_bounds(),
            ScreenRect::new(300, 200, 800, 500)
        );
        assert_eq!(runner.window_at_screen_pos(450, 350), Some(WindowId(11)));
        assert_eq!(runner.window_at_screen_pos(299, 350), None);
        assert_eq!(
            runner.runtime().window_at_screen_pos(450, 350),
            Some(WindowId(11))
        );
        assert_eq!(runner.all_window_geometries().len(), 1);
        assert_eq!(runner.runtime().all_window_geometries().len(), 1);
    }

    #[test]
    fn is_ime_allowed_tracks_focus_node_and_key_context() {
        let mut runner = WindowedRunner::new(DummyApp, &WindowConfig::default());
        assert!(!runner.runtime().context().is_ime_allowed());

        runner.runtime.set_key_context(Some("TextInput"));
        assert!(runner.runtime().context().is_ime_allowed());

        runner.runtime.set_key_context(Some("FileList"));
        assert!(!runner.runtime().context().is_ime_allowed());

        runner.runtime.collector.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(101))
                .with_text_input(unbound_input::TextInputMode::active(true)),
        );
        runner.runtime.focus_node(Some(101));
        assert!(runner.runtime().context().is_ime_allowed());

        let _ = runner.runtime.set_window_focused(false);
        assert!(!runner.runtime().context().is_ime_allowed());
        let _ = runner.runtime.set_window_focused(true);
        assert!(runner.runtime().context().is_ime_allowed());

        runner.runtime.focus_node(None);
        assert!(!runner.runtime().context().is_ime_allowed());
    }

    #[test]
    fn focused_ime_cursor_area_scales_text_widgets_and_rejects_non_text() {
        let mut runner = WindowedRunner::new(DummyApp, &WindowConfig::default());
        runner
            .runtime_mut()
            .sync_physical_viewport(Vec2::new(1200.0, 900.0), 1.5);

        assert_eq!(focused_ime_cursor_area(runner.runtime()), None);

        let input_rect = unbound_math::Rect::new(10.0, 20.0, 200.0, 32.0);
        runner.runtime.mounted_widgets.insert(
            201,
            (
                input_rect,
                Arc::new(unbound_widgets::TextInputDesc::new(input_rect)),
            ),
        );
        runner.runtime.collector.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(201))
                .with_text_input(unbound_input::TextInputMode::active(true)),
        );
        runner.runtime.focus_node(Some(201));
        assert_eq!(
            focused_ime_cursor_area(runner.runtime()),
            Some((15, 30, 300, 48))
        );

        let area_rect = unbound_math::Rect::new(30.0, 50.0, 300.0, 120.0);
        runner
            .runtime
            .widget_state
            .borrow_mut()
            .insert_state(202, unbound_widgets::TextAreaState::new());
        let rev = runner.runtime.layout_revision;
        runner
            .runtime
            .sub_widget_rects
            .insert(202, (area_rect, rev));
        runner.runtime.collector.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(202))
                .with_text_input(unbound_input::TextInputMode::active(true)),
        );
        runner.runtime.focus_node(Some(202));
        assert_eq!(
            focused_ime_cursor_area(runner.runtime()),
            Some((45, 75, 450, 180))
        );

        let pwd_rect = unbound_math::Rect::new(40.0, 80.0, 180.0, 36.0);
        runner.runtime.mounted_widgets.insert(
            203,
            (
                pwd_rect,
                Arc::new(unbound_widgets::PasswordBoxDesc::new(pwd_rect)),
            ),
        );
        runner.runtime.collector.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(203))
                .with_text_input(unbound_input::TextInputMode::active(false)),
        );
        runner.runtime.focus_node(Some(203));
        assert!(runner.runtime().context().is_text_input_active());
        assert!(!runner.runtime().context().is_ime_allowed());
        assert_eq!(focused_ime_cursor_area(runner.runtime()), None);

        let btn_rect = unbound_math::Rect::new(10.0, 10.0, 120.0, 32.0);
        runner.runtime.mounted_widgets.insert(
            204,
            (
                btn_rect,
                Arc::new(unbound_widgets::ButtonDesc::new(btn_rect, "Submit")),
            ),
        );
        runner
            .runtime
            .collector
            .push_focus_node(unbound_input::FocusNode::new(unbound_input::FocusId::new(
                204,
            )));
        runner.runtime.focus_node(Some(204));
        assert_eq!(focused_ime_cursor_area(runner.runtime()), None);

        assert_eq!(
            scale_logical_rect_to_physical_ime_area(
                unbound_math::Rect::new(12.4, -4.6, -10.0, 0.0),
                2.0,
            ),
            Some((25, -9, 1, 1))
        );
        assert_eq!(
            scale_logical_rect_to_physical_ime_area(
                unbound_math::Rect::new(f32::NAN, 10.0, 100.0, 20.0),
                1.0,
            ),
            None
        );
        assert_eq!(
            scale_logical_rect_to_physical_ime_area(input_rect, 0.0),
            None
        );
    }

    #[test]
    fn ime_cursor_sync_state_dedups_tracks_changes_and_respects_explicit_override() {
        let mut sync = ImeCursorSyncState::new();
        let area_a = (20, 40, 200, 32);
        let area_moved = (30, 60, 200, 32);
        let area_dpi_scaled = (60, 120, 400, 64);

        assert_eq!(sync.resolve_auto_update(Some(area_a), false), Some(area_a));
        assert_eq!(sync.resolve_auto_update(Some(area_a), false), None);

        assert_eq!(
            sync.resolve_auto_update(Some(area_moved), false),
            Some(area_moved)
        );
        assert_eq!(
            sync.resolve_auto_update(Some(area_dpi_scaled), false),
            Some(area_dpi_scaled)
        );

        assert_eq!(sync.resolve_auto_update(None, false), None);
        assert_eq!(
            sync.resolve_auto_update(Some(area_dpi_scaled), false),
            Some(area_dpi_scaled)
        );

        let explicit_area = (128, 256, 2, 24);
        sync.record_explicit(explicit_area);
        assert_eq!(sync.resolve_auto_update(Some(area_a), true), None);
        assert_eq!(sync.resolve_auto_update(Some(area_a), false), None);

        assert_eq!(
            sync.resolve_auto_update(Some(area_moved), false),
            Some(area_moved)
        );
    }

    #[test]
    fn window_runner_deferred_reveal_protects_zombie_exit_and_schedules_immediate_wake() {
        let mut runner = WindowedRunner::new(DummyApp, &WindowConfig::default());
        runner.residency.set_visible(false);
        assert!(runner.should_exit_zombie_now());
        assert!(runner.next_wake().is_none());

        assert!(runner.deferred_reveal.request_show(false, false));
        assert!(runner.deferred_reveal.note_activate_foreground());
        assert!(!runner.should_exit_zombie_now());
        assert!(runner.next_wake().is_some());

        assert!(runner.deferred_reveal.cancel());
        assert!(runner.should_exit_zombie_now());
        assert!(runner.next_wake().is_none());

        assert!(runner.deferred_reveal.request_show(false, true));
        assert_eq!(
            runner.deferred_reveal.on_frame_presented(),
            Some(crate::DeferredRevealAction {
                activate_foreground: true,
            })
        );
        assert!(!runner.deferred_reveal.is_pending());
    }

    #[test]
    fn window_runner_deferred_hide_waits_for_clean_present_cancels_and_falls_back() {
        use std::time::Duration;

        let config = WindowConfig::default();
        let mut runner = WindowedRunner::new(DummyApp, &config);
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        assert!(runner.residency.is_visible());

        runner.runtime.context_mut().hide_window_after_present();
        let (should_exit, explicit_visible) = runner.drain_runtime_commands_headless(&mut state);
        assert!(!should_exit);
        assert_eq!(explicit_visible, Some(false));
        assert!(runner.deferred_hide.is_pending());
        assert!(runner.residency.is_visible());
        assert!(state.pacer.is_visible());
        assert!(!runner.should_exit_zombie_now());
        assert!(runner.next_wake().is_some());

        runner.runtime.context_mut().activate_window_foreground();
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(!runner.deferred_hide.is_pending());
        assert!(!runner.deferred_hide.on_frame_presented());

        runner.runtime.context_mut().hide_window_after_present();
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(runner.deferred_hide.is_pending());
        runner.runtime.context_mut().set_window_visible(true);
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(!runner.deferred_hide.is_pending());

        runner.runtime.context_mut().hide_window_after_present();
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(runner.deferred_hide.is_pending());
        assert!(runner.deferred_hide.on_frame_presented());
        runner
            .throttle_lifecycle()
            .apply_deferred_hide_completion(Some(&mut state), None, None);
        assert!(!runner.deferred_hide.is_pending());
        assert!(!runner.residency.is_visible());
        assert!(!state.visible);
        assert!(!state.pacer.is_visible());
        assert!(runner.was_suspended);

        runner.runtime.context_mut().hide_window_after_present();
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(!runner.deferred_hide.is_pending());
        assert!(runner.next_wake().is_none());

        runner.residency.set_visible(true);
        let t0 = Instant::now();
        assert!(runner.deferred_hide.request_hide_with_timeout(
            true,
            t0,
            Duration::from_millis(crate::DEFAULT_DEFERRED_HIDE_TIMEOUT_MS),
        ));
        assert!(
            !runner.deferred_hide.poll_timeout(
                t0 + Duration::from_millis(crate::DEFAULT_DEFERRED_HIDE_TIMEOUT_MS - 1)
            )
        );
        assert!(
            runner
                .deferred_hide
                .poll_timeout(t0 + Duration::from_millis(crate::DEFAULT_DEFERRED_HIDE_TIMEOUT_MS))
        );
        assert!(!runner.deferred_hide.is_pending());
    }

    #[test]
    fn invalidate_gpu_state_for_device_lost_resets_queues_atlases_and_theme_snapshot() {
        struct RecoveryRunnerApp;
        impl Application for RecoveryRunnerApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.text_primary(0x8101, "Single Window Recovery", 16.0, 400);
                ui.shell_icon(
                    0x8102,
                    unbound_widgets::ShellIconDesc::new(unbound_icons::FluentIcon::Folder)
                        .size(20.0),
                );
            }
        }

        let mut runner = WindowedRunner::new(RecoveryRunnerApp, &WindowConfig::default());
        let first = runner.runtime_mut().frame(0.0);
        assert!(!first.atlas_uploads.is_empty());

        let (key, sys_accent, cfg) = {
            let ctx = runner.runtime().context();
            let sys_accent = ctx.resolved_system_accent();
            (
                crate::theme_driver::make_theme_snapshot_key(
                    ctx.theme, ctx.preset, ctx.accent, sys_accent,
                ),
                sys_accent,
                ctx.theme_transition,
            )
        };
        assert!(
            runner
                .theme_driver
                .sync_preset_at(
                    key,
                    sys_accent,
                    cfg,
                    0.0,
                    0.0,
                    unbound_anim::MotionPolicy::normal()
                )
                .lut_updated
        );
        assert!(
            !runner
                .theme_driver
                .sync_preset_at(
                    key,
                    sys_accent,
                    cfg,
                    0.2,
                    0.2,
                    unbound_anim::MotionPolicy::normal()
                )
                .lut_updated
        );

        let _ext = runner.runtime_mut().asset_hub_mut().upload_external_rgba8(
            2,
            2,
            true,
            vec![0xFFu8; 16],
        );
        let _ = runner.runtime_mut().step_logic_frame(0.0);

        runner.invalidate_gpu_state_for_device_lost();

        assert!(runner.external_gpu_slots.is_empty());
        assert!(runner.runtime().needs_full_rebuild());
        assert_eq!(runner.runtime().dirty(), DirtyFlags::ALL);
        assert_eq!(runner.runtime().icon_atlas_stats().r8_entries, 0);
        assert_eq!(runner.runtime().icon_atlas_stats().rgba8_entries, 0);

        let resync = runner.theme_driver.sync_preset_at(
            key,
            sys_accent,
            cfg,
            0.5,
            0.5,
            unbound_anim::MotionPolicy::normal(),
        );
        assert!(resync.lut_updated);
        assert!(!resync.animating);

        let recovered = runner.runtime_mut().frame(0.0);
        assert!(!recovered.atlas_uploads.is_empty());
        assert!(recovered.external_texture_ops.is_empty());
    }

    #[test]
    fn window_runner_is_internal_drag_active_excludes_external_data_drag() {
        assert!(!is_internal_drag_kind(
            unbound_workspace::ActiveDragKind::None
        ));
        assert!(!is_internal_drag_kind(
            unbound_workspace::ActiveDragKind::DataDrag {
                source_window: None,
                is_external: true,
            }
        ));
        assert!(is_internal_drag_kind(
            unbound_workspace::ActiveDragKind::DataDrag {
                source_window: Some(unbound_workspace::WindowId(1)),
                is_external: false,
            }
        ));
        assert!(is_internal_drag_kind(
            unbound_workspace::ActiveDragKind::TabDrag {
                source_window: unbound_workspace::WindowId(1),
                slot_id: unbound_workspace::SlotId(1),
                duplicate: false,
            }
        ));

        let mut runner = WindowedRunner::new(DummyApp, &WindowConfig::default());
        assert!(!runner.is_internal_drag_active());
        assert!(runner.runtime_mut().begin_marquee_select(1).is_ok());
        assert!(runner.is_internal_drag_active());
        assert!(runner.runtime_mut().finish_marquee_select(1));
        assert!(!runner.is_internal_drag_active());
    }

    #[test]
    fn open_tray_menu_appearance_sync_sets_request_redraw_and_preserves_queued_fields() {
        use std::sync::Arc;
        use unbound_platform::{
            MockTrayBackend, ScreenRect, TrayConfig, TrayMenuAnchor, TrayMenuModel, TrayMenuNode,
        };

        let backend = MockTrayBackend::new();
        let mut runner = WindowedRunner::new(DummyApp, &WindowConfig::default());
        runner
            .runtime_mut()
            .set_tray_backend(Arc::new(backend.clone()));

        let tray_id = {
            let host_rc = runner.runtime().tray_host_handle();
            let mut host = host_rc.borrow_mut();
            host.mount(
                TrayConfig::new("Tray Sync Test")
                    .with_menu(TrayMenuModel::new(vec![TrayMenuNode::action(1, "Open")])),
            )
            .expect("mount tray")
        };
        let prewarmed_id = WindowId(777);
        runner.tray_menu_host.bind_prewarmed_window(prewarmed_id);
        assert!(
            backend
                .simulate_context_menu(tray_id, TrayMenuAnchor::new((200, 200)))
                .is_some()
        );
        let reqs = runner.runtime().drain_custom_menu_requests();
        {
            let host_rc = runner.runtime().tray_host_handle();
            let host = host_rc.borrow();
            assert!(matches!(
                runner
                    .tray_menu_host
                    .present_request(&host, reqs[0].clone(), |_, _, _| Ok(())),
                crate::tray_menu_host::TrayCustomMenuPresentResult::PresentedCustom { .. }
            ));
        }

        let rect = ScreenRect::new(100, 120, 220, 160);
        runner.queue_tray_menu_sync(Some(true), Some(rect), false);
        runner.sync_open_tray_menu_appearance(true);

        let syncs = PlatformApp::take_pending_floating_syncs(&mut runner);
        assert_eq!(syncs.len(), 1);
        assert_eq!(syncs[0].0, prewarmed_id);
        assert_eq!(syncs[0].1.visible, Some(true));
        assert_eq!(syncs[0].1.outer_rect, Some(rect));
        assert!(
            syncs[0].1.request_redraw,
            "appearance sync must set request_redraw without clobbering queued visible/outer_rect"
        );
    }

    #[test]
    fn hidden_main_window_theme_and_accent_events_refresh_theme_driver_and_tray_lut() {
        use std::sync::Arc;
        use unbound_platform::{
            MockTrayBackend, TrayConfig, TrayMenuAnchor, TrayMenuModel, TrayMenuNode, TrayThemeMode,
        };
        use unbound_theme::{AccentBrand, ProductPreset};

        let backend = MockTrayBackend::new();
        let mut runner = WindowedRunner::new(DummyApp, &WindowConfig::default());
        runner
            .runtime_mut()
            .set_tray_backend(Arc::new(backend.clone()));
        runner.runtime_mut().set_theme(ThemeKind::Light);
        runner.runtime_mut().context_mut().preset = ProductPreset::Win11;
        runner.runtime_mut().context_mut().accent = AccentBrand::Blue;
        runner.runtime_mut().context_mut().follow_system_accent = true;
        let _ = runner
            .runtime_mut()
            .notify_system_accent_changed(unbound_math::Color::from_srgb8(0, 120, 212, 255));
        let _ = runner.refresh_theme_driver_for_tray();
        let (initial_lut, initial_dark) = runner
            .theme_driver
            .lut_for_tray_theme(TrayThemeMode::System);
        assert!(!initial_dark);

        let tray_id = {
            let host_rc = runner.runtime().tray_host_handle();
            let mut host = host_rc.borrow_mut();
            host.mount(
                TrayConfig::new("Hidden Accent Test")
                    .with_menu(TrayMenuModel::new(vec![TrayMenuNode::action(1, "Show")])),
            )
            .expect("mount tray")
        };
        let prewarmed_id = WindowId(888);
        runner.tray_menu_host.bind_prewarmed_window(prewarmed_id);
        assert!(
            backend
                .simulate_context_menu(tray_id, TrayMenuAnchor::new((240, 240)))
                .is_some()
        );
        let reqs = runner.runtime().drain_custom_menu_requests();
        {
            let host_rc = runner.runtime().tray_host_handle();
            let host = host_rc.borrow();
            assert!(matches!(
                runner
                    .tray_menu_host
                    .present_request(&host, reqs[0].clone(), |_, _, _| Ok(())),
                crate::tray_menu_host::TrayCustomMenuPresentResult::PresentedCustom { .. }
            ));
        }
        runner.tray_menu_last_surface_ctx = Some(runner.runtime().context().surface_context());
        let _ = PlatformApp::take_pending_floating_syncs(&mut runner);

        assert!(runner.renderer.is_none());
        let red_accent = unbound_math::Color::from_srgb8(232, 17, 35, 255);
        let _ = runner
            .runtime_mut()
            .notify_system_accent_changed(red_accent);
        runner.sync_open_tray_menu_appearance(true);

        let (accent_lut, accent_dark) = runner
            .theme_driver
            .lut_for_tray_theme(TrayThemeMode::System);
        assert!(!accent_dark);
        assert_ne!(
            accent_lut, initial_lut,
            "system accent update while main window is hidden must refresh tray LUT"
        );
        let syncs = PlatformApp::take_pending_floating_syncs(&mut runner);
        assert_eq!(syncs.len(), 1);
        assert!(syncs[0].1.request_redraw);

        runner.runtime_mut().set_theme(ThemeKind::Dark);
        runner.sync_open_tray_menu_appearance(true);
        let (dark_lut, is_dark) = runner
            .theme_driver
            .lut_for_tray_theme(TrayThemeMode::System);
        assert!(is_dark);
        assert_ne!(dark_lut, accent_lut);
        let syncs_dark = PlatformApp::take_pending_floating_syncs(&mut runner);
        assert_eq!(syncs_dark.len(), 1);
        assert!(syncs_dark[0].1.request_redraw);
    }

    #[test]
    fn content_shield_commands_minimize_requested_and_cloak_reveal_headless() {
        let config = WindowConfig {
            title: "ShieldRunner".into(),
            width: 800,
            height: 600,
            visible: true,
            ..WindowConfig::default()
        };
        let mut runner = WindowedRunner::new(DummyApp, &config);
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );

        let policy = unbound_platform::WindowContentShieldPolicy {
            cloak_on_minimize: true,
            cloak_on_session_lock: true,
            cloak_on_power_suspend: true,
            intercept_nc_minimize_button: true,
            enable_iconic_placeholder_on_trigger: true,
        };
        let spec = unbound_platform::IconicPlaceholderSpec::new(
            [0x12, 0x16, 0x1C, 0xFF],
            [0xEC, 0xF0, 0xF5, 0xFF],
            unbound_platform::IconicPlaceholderEmblem::ShieldOutline,
        );
        runner
            .runtime
            .context_mut()
            .set_content_shield_policy(policy);
        runner
            .runtime
            .context_mut()
            .set_content_shield_iconic_spec(spec);
        runner
            .runtime
            .context_mut()
            .set_content_shield_active(true, None);
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert_eq!(runner.content_shield().policy(), policy);
        assert_eq!(runner.content_shield().iconic_spec(), spec);
        assert!(runner.content_shield().is_active());

        assert!(runner.handle_minimize_requested_headless(&mut state));
        assert!(runner.deferred_hide.is_pending_minimize());
        assert!(runner.next_wake().is_some());

        runner.runtime.context_mut().activate_window_foreground();
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(!runner.deferred_hide.is_pending());

        runner.runtime.context_mut().minimize_window_after_present();
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(runner.deferred_hide.is_pending_minimize());
        assert_eq!(
            runner.deferred_hide.on_frame_presented_target(),
            Some(crate::DeferredHideTarget::Minimize)
        );

        runner
            .runtime
            .context_mut()
            .hide_window_after_immediate_cloak();
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(!runner.residency.is_visible());
        assert!(runner.content_shield().is_cloaked());
        assert!(runner.content_shield().needs_clean_present_before_uncloak());

        runner.runtime.context_mut().set_window_visible(true);
        let _ = runner.drain_runtime_commands_headless(&mut state);
        assert!(runner.deferred_reveal.is_pending());
        assert!(runner.deferred_reveal.is_cloak_before_reveal());
        assert!(runner.deferred_reveal.is_shield_protected());
        assert!(runner.next_wake().is_some());
    }

    #[test]
    fn title_bar_config_and_hit_test_seam_respect_splash_and_buttons() {
        let cfg = WindowConfig::default();
        let mut runner =
            WindowedRunner::new(DummyApp, &cfg).with_title_bar_config(TitleBarConfig {
                enabled: true,
                height: 40.0,
                show_icon: true,
                show_minimize: false,
                show_maximize: true,
                show_close: true,
            });

        let regions_opt = runner.title_bar_regions(1000.0);
        assert!(regions_opt.is_some());
        if let Some(regions) = regions_opt {
            assert!(regions.icon.is_some());
            assert_eq!(regions.min_btn.size.x, 0.0);
            assert_eq!(regions.max_btn.size.x, 46.0);
            assert_eq!(regions.close_btn.size.x, 46.0);
        }
        assert_eq!(
            runner.hit_test_title_bar_at(980.0, 20.0, 1000.0),
            Some(TitleBarHit::Close)
        );
        assert_eq!(
            runner.hit_test_title_bar_at(930.0, 20.0, 1000.0),
            Some(TitleBarHit::ToggleMaximize)
        );
        assert_eq!(
            runner.hit_test_title_bar_at(200.0, 20.0, 1000.0),
            Some(TitleBarHit::Drag)
        );
        assert_eq!(runner.hit_test_title_bar_at(200.0, 60.0, 1000.0), None);

        let now = Instant::now();
        let splash = crate::splash::SplashController::new(
            crate::splash::SplashConfig::enabled(),
            now,
            crate::MotionPolicy::normal(),
        );
        let handle = crate::splash::StartupHandle::default();
        runner = runner.with_splash_controller(splash, handle);
        assert!(runner.splash_is_showing());
        let splash_regions_opt = runner.title_bar_regions(1000.0);
        assert!(splash_regions_opt.is_some());
        if let Some(splash_regions) = splash_regions_opt {
            assert!(splash_regions.icon.is_none());
        }
        assert_eq!(
            runner.hit_test_title_bar_at(980.0, 20.0, 1000.0),
            Some(TitleBarHit::Close)
        );

        runner = runner.with_title_bar_config(TitleBarConfig {
            enabled: false,
            ..TitleBarConfig::default()
        });
        assert!(runner.title_bar_regions(1000.0).is_none());
        assert_eq!(runner.hit_test_title_bar_at(980.0, 20.0, 1000.0), None);
    }

    #[test]
    fn splash_controller_hook_toggles_showing_and_preserves_startup_flags() {
        let now = Instant::now();
        let splash = crate::splash::SplashController::new(
            crate::splash::SplashConfig::disabled(),
            now,
            crate::MotionPolicy::normal(),
        );
        let handle = crate::splash::StartupHandle::default();
        let runner = WindowedRunner::new(DummyApp, &WindowConfig::default())
            .with_splash_controller(splash, handle)
            .with_deferred_show_on_first_frame(true);

        assert!(runner.splash_controller().is_some());
        assert!(!runner.splash_is_showing());
        assert!(runner.deferred_show_on_first_frame);
        assert!(runner.preloaded_gpu.is_none());
        assert!(runner.preloaded_font_db.is_none());
    }

    #[test]
    fn compute_live_motion_skips_when_inactive_hidden_or_transparent() {
        let mut clock = unbound_widgets::LiveMotionClock::default();
        let accent = unbound_math::Color::from_srgb8(64, 128, 255, 255);
        let bg_none = unbound_theme::BackgroundSettings::default();
        assert!(
            compute_live_motion_push_constants(
                &mut clock,
                &bg_none,
                unbound_theme::ThemeKind::Dark,
                accent,
                [1280.0, 720.0],
                1.0,
                true,
                true,
                false,
                true,
            )
            .is_none()
        );

        let bg_live = unbound_theme::BackgroundSettings {
            mode: unbound_theme::BackgroundMode::LiveMotion,
            opacity: 0.85,
            scrim_strength: 0.35,
            ..Default::default()
        };
        assert!(
            compute_live_motion_push_constants(
                &mut clock,
                &bg_live,
                unbound_theme::ThemeKind::Dark,
                accent,
                [1280.0, 720.0],
                1.0,
                false,
                true,
                false,
                true,
            )
            .is_none()
        );

        let bg_zero = unbound_theme::BackgroundSettings {
            opacity: 0.0,
            ..bg_live
        };
        assert!(
            compute_live_motion_push_constants(
                &mut clock,
                &bg_zero,
                unbound_theme::ThemeKind::Dark,
                accent,
                [1280.0, 720.0],
                1.0,
                true,
                true,
                false,
                true,
            )
            .is_none()
        );
    }

    #[test]
    fn compute_live_motion_respects_reduced_motion_and_unfocused_slowdown() {
        let accent = unbound_math::Color::from_srgb8(80, 160, 240, 255);
        let mut bg = unbound_theme::BackgroundSettings {
            mode: unbound_theme::BackgroundMode::LiveMotion,
            opacity: 0.9,
            scrim_strength: 0.25,
            ..Default::default()
        };
        bg.live_motion.preset_id = "topo_contours".to_owned();
        bg.live_motion.slow_when_unfocused = true;

        let mut frozen_clock = unbound_widgets::LiveMotionClock::default();
        let pc_frozen = compute_live_motion_push_constants(
            &mut frozen_clock,
            &bg,
            unbound_theme::ThemeKind::Dark,
            accent,
            [1920.0, 1080.0],
            2.5,
            true,
            true,
            true,
            true,
        )
        .expect("LiveMotion should emit push constants");
        assert_eq!(pc_frozen.phase, 0.0);
        assert_eq!(pc_frozen.preset_id, 5);
        assert_eq!(pc_frozen.resolution, [1920.0, 1080.0]);
        assert!((pc_frozen.opacity - 0.9).abs() < 1e-4);
        assert!((pc_frozen.scrim - 0.25).abs() < 1e-4);

        let mut active_clock = unbound_widgets::LiveMotionClock::default();
        let mut unfocused_clock = unbound_widgets::LiveMotionClock::default();
        let mut t = 0.0;
        let mut active_phase = 0.0;
        let mut unfocused_phase = 0.0;
        for _ in 0..20 {
            active_phase = compute_live_motion_push_constants(
                &mut active_clock,
                &bg,
                unbound_theme::ThemeKind::Dark,
                accent,
                [1280.0, 720.0],
                t,
                true,
                true,
                false,
                true,
            )
            .unwrap()
            .phase;
            unfocused_phase = compute_live_motion_push_constants(
                &mut unfocused_clock,
                &bg,
                unbound_theme::ThemeKind::Dark,
                accent,
                [1280.0, 720.0],
                t,
                true,
                false,
                false,
                true,
            )
            .unwrap()
            .phase;
            t += 0.05;
        }
        assert!(active_phase > 0.0);
        assert!(unfocused_phase > 0.0);
        assert!(unfocused_phase < active_phase);
    }

    #[test]
    fn idle_memory_reclaim_hook_invokes_when_registered_and_noops_when_cleared() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static CALL_COUNT: AtomicUsize = AtomicUsize::new(0);
        fn count_reclaim() {
            CALL_COUNT.fetch_add(1, Ordering::SeqCst);
        }

        set_idle_memory_reclaim_hook(None);
        CALL_COUNT.store(0, Ordering::SeqCst);
        trigger_idle_memory_reclaim();
        assert_eq!(CALL_COUNT.load(Ordering::SeqCst), 0);

        set_idle_memory_reclaim_hook(Some(count_reclaim));
        trigger_idle_memory_reclaim();
        assert_eq!(CALL_COUNT.load(Ordering::SeqCst), 1);

        set_idle_memory_reclaim_hook(None);
        trigger_idle_memory_reclaim();
        assert_eq!(CALL_COUNT.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn windowed_runner_with_startup_warmup_syncs_dcomp_and_residency_visibility() {
        struct WarmupRunnerApp;
        impl crate::Application for WarmupRunnerApp {
            type State = ();
            fn init(&mut self, _: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut crate::AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let config = WindowConfig {
            visible: true,
            win32_no_redirection_bitmap: false,
            ..Default::default()
        };
        let runner = WindowedRunner::with_host_capabilities(
            WarmupRunnerApp,
            &config,
            crate::host_capabilities::HostCapabilities::desktop_app(),
        )
        .with_startup_warmup(crate::startup_warmup::WindowedStartupWarmup {
            startup_trace: crate::startup_trace::StartupTrace::disabled(),
            preloaded_font_db: None,
            preloaded_gpu: None,
            preloaded_gpu_ready: None,
            deferred_show: true,
            win32_dcomp_window_enabled: true,
        });

        assert!(runner.win32_dcomp_window_enabled);
        assert!(runner.deferred_show_on_first_frame);
        assert!(!runner.residency.is_visible());
    }

    #[test]
    fn window_runner_deferred_show_on_first_frame_guards_zombie_exit_until_present() {
        let config = WindowConfig {
            visible: true,
            win32_no_redirection_bitmap: false,
            ..Default::default()
        };
        let mut runner = WindowedRunner::with_host_capabilities(
            DummyApp,
            &config,
            crate::host_capabilities::HostCapabilities::desktop_app(),
        )
        .with_startup_warmup(crate::startup_warmup::WindowedStartupWarmup {
            startup_trace: crate::startup_trace::StartupTrace::disabled(),
            preloaded_font_db: None,
            preloaded_gpu: None,
            preloaded_gpu_ready: None,
            deferred_show: true,
            win32_dcomp_window_enabled: false,
        });
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );

        assert!(!runner.runtime.has_live_tray());
        assert!(runner.deferred_show_on_first_frame);
        assert!(!runner.first_frame_presented);
        assert!(!runner.residency.is_visible());
        assert!(!runner.should_exit_zombie_now());
        assert!(!runner.step_tray_residency_headless(&mut state));

        runner.first_frame_presented = true;
        runner.deferred_show_on_first_frame = false;
        runner.residency.set_visible(true);
        assert!(!runner.should_exit_zombie_now());

        runner.residency.set_visible(false);
        assert!(runner.should_exit_zombie_now());
        assert!(runner.step_tray_residency_headless(&mut state));
    }

    #[test]
    fn force_active_appearance_lock_on_runner_and_window_context_preserves_live_motion_and_real_focus()
     {
        let config = WindowConfig {
            width: 800,
            height: 600,
            ..Default::default()
        };
        let mut runner = WindowedRunner::new(DummyApp, &config);
        let mut state = PlatformState::new(
            &config,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );

        assert!(!runner.force_active_appearance());
        assert!(runner.effective_window_active());
        assert!(!runner.runtime.context().force_active_appearance());
        assert!(runner.runtime.context().effective_window_active());

        let lock_flags = runner.set_force_active_appearance(true);
        assert_eq!(lock_flags, DirtyFlags::CHROME_PAINT);
        assert!(!lock_flags.needs_layout());
        assert!(!lock_flags.needs_rebuild());
        assert!(runner.force_active_appearance());
        assert_eq!(runner.set_force_active_appearance(true), DirtyFlags::NONE);

        state.pacer.set_focused(false);
        let _ = runner.runtime.set_window_focused(false);
        let _ = runner.runtime.set_window_active(false);

        assert!(!state.pacer.is_focused());
        assert!(!runner.runtime.context().window_focused);
        assert!(!runner.runtime.window_active());
        assert!(!runner.runtime.focus.window_active());
        assert!(runner.effective_window_active());

        let accent = unbound_math::Color::from_srgb8(80, 160, 240, 255);
        let mut bg = unbound_theme::BackgroundSettings {
            mode: unbound_theme::BackgroundMode::LiveMotion,
            opacity: 0.9,
            scrim_strength: 0.25,
            ..Default::default()
        };
        bg.live_motion.slow_when_unfocused = true;

        let mut active_clock = unbound_widgets::LiveMotionClock::default();
        let mut locked_clock = unbound_widgets::LiveMotionClock::default();
        let mut unlocked_clock = unbound_widgets::LiveMotionClock::default();
        let mut active_phase = 0.0;
        let mut locked_phase = 0.0;
        let mut unlocked_phase = 0.0;
        let mut t = 0.0;
        for _ in 0..10 {
            active_phase = compute_live_motion_push_constants(
                &mut active_clock,
                &bg,
                unbound_theme::ThemeKind::Dark,
                accent,
                [800.0, 600.0],
                t,
                true,
                true,
                false,
                true,
            )
            .unwrap()
            .phase;
            locked_phase = compute_live_motion_push_constants(
                &mut locked_clock,
                &bg,
                unbound_theme::ThemeKind::Dark,
                accent,
                [800.0, 600.0],
                t,
                true,
                runner.effective_window_active(),
                false,
                true,
            )
            .unwrap()
            .phase;
            t += 0.05;
        }
        assert!((locked_phase - active_phase).abs() < 1e-6);

        let unlock_flags = runner.set_force_active_appearance(false);
        assert_eq!(unlock_flags, DirtyFlags::CHROME_PAINT);
        assert!(!runner.force_active_appearance());
        assert!(!runner.effective_window_active());

        t = 0.0;
        for _ in 0..10 {
            unlocked_phase = compute_live_motion_push_constants(
                &mut unlocked_clock,
                &bg,
                unbound_theme::ThemeKind::Dark,
                accent,
                [800.0, 600.0],
                t,
                true,
                runner.effective_window_active(),
                false,
                true,
            )
            .unwrap()
            .phase;
            t += 0.05;
        }
        assert!(unlocked_phase < active_phase);

        let mut window_ctx = crate::WindowContext::new(DummyApp, &config);
        assert!(!window_ctx.force_active_appearance());
        assert!(window_ctx.effective_window_active());
        assert_eq!(
            window_ctx.set_force_active_appearance(true),
            DirtyFlags::CHROME_PAINT
        );
        let _ = window_ctx.runtime.set_window_active(false);
        assert!(!window_ctx.runtime.window_active());
        assert!(window_ctx.effective_window_active());
        assert_eq!(
            window_ctx.set_force_active_appearance(false),
            DirtyFlags::CHROME_PAINT
        );
        assert!(!window_ctx.effective_window_active());

        let mut app_ctx = AppContext::new(unbound_math::Vec2::new(800.0, 600.0));
        assert!(!app_ctx.force_active_appearance());
        assert!(app_ctx.effective_window_active());
        app_ctx.window_active = false;
        assert!(!app_ctx.effective_window_active());
        app_ctx.set_force_active_appearance(true);
        assert!(app_ctx.effective_window_active());
        assert_eq!(app_ctx.take_pending_dirty_flags(), DirtyFlags::CHROME_PAINT);
        app_ctx.set_force_active_appearance(false);
        assert!(!app_ctx.effective_window_active());
        assert_eq!(app_ctx.take_pending_dirty_flags(), DirtyFlags::CHROME_PAINT);
    }
}
