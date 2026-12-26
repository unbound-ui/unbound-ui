use std::sync::Arc;

use unbound_gpu::atlas::AtlasSet;
use unbound_gpu::data::PassLayer;
use unbound_gpu::device::Gpu;
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_gpu::surface::{AcquireOutcome, Surface, Swapchain};
use unbound_gpu::swapchain::{CompositeAlphaMode, PresentConfig};
use unbound_math::Vec2;
use unbound_platform::{NativeWindow, WindowConfig, WindowId, WindowRole};
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::ThemeLut;

use crate::DevToolsUndockedFrame;

pub const DEVTOOLS_WINDOW_DEFAULT_WIDTH: u32 = 960;
pub const DEVTOOLS_WINDOW_DEFAULT_HEIGHT: u32 = 640;
pub const DEVTOOLS_WINDOW_MIN_WIDTH: u32 = 480;
pub const DEVTOOLS_WINDOW_MIN_HEIGHT: u32 = 360;
pub const DEVTOOLS_TEXT_CACHE_BUDGET_BYTES: usize = 512 * 1024;
const DEVTOOLS_HOST_SYNC_THROTTLE: std::time::Duration = std::time::Duration::from_millis(33);

#[must_use]
pub fn create_devtools_text_engine() -> TextEngine {
    TextEngine::with_cache_budget(DEVTOOLS_TEXT_CACHE_BUDGET_BYTES)
}

#[must_use]
pub const fn devtools_window_host_capabilities() -> crate::host_capabilities::HostCapabilities {
    crate::host_capabilities::HostCapabilities::desktop_app()
}

#[must_use]
pub fn devtools_window_config(target_title: &str) -> WindowConfig {
    let title = format_devtools_window_title(target_title);
    let config = WindowConfig {
        title,
        width: DEVTOOLS_WINDOW_DEFAULT_WIDTH,
        height: DEVTOOLS_WINDOW_DEFAULT_HEIGHT,
        resizable: true,
        decorations: true,
        min_width: DEVTOOLS_WINDOW_MIN_WIDTH,
        min_height: DEVTOOLS_WINDOW_MIN_HEIGHT,
        visible: true,
        role: WindowRole::Standard,
        ..WindowConfig::default()
    };
    devtools_window_host_capabilities().apply_to_window_config(config)
}

#[must_use]
pub fn format_devtools_window_title(target_title: &str) -> String {
    let trimmed = target_title.trim();
    if trimmed.is_empty() {
        "DevTools".to_owned()
    } else {
        format!("DevTools - {trimmed}")
    }
}

pub struct DevToolsWindowSurface {
    window_id: WindowId,
    surface: Surface,
    swapchain: Swapchain,
    renderer: Renderer,
    atlases: Arc<AtlasSet>,
    text_engine: TextEngine,
    glyph_cache: GlyphCache,
    icon_atlas: unbound_icons::IconAtlas,
    viewport: Vec2,
    physical_size: (u32, u32),
    scale: f32,
    title: String,
    scene_generation: u64,
    swapchain_dirty: bool,
    bound_preview_slots: [Option<PreviewSlotTargetKey>; 2],
    ime_allowed: Option<bool>,
    ime_cursor_area: Option<(i32, i32, u32, u32)>,
    last_host_sync_at: Option<std::time::Instant>,
    pub dirty: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VramPreviewTargetKey {
    pub kind: unbound_gpu::VramResourceKind,
    pub resource_id: u64,
    pub slot_or_layer: u32,
    pub generation: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PreviewSlotTargetKey {
    Vram(VramPreviewTargetKey),
    CapturedRt {
        capture_id: u64,
        snapshot_index: usize,
        view_raw: u64,
    },
    ReplayedTarget {
        capture_id: u64,
        event_id: u32,
        view_raw: u64,
    },
}

impl DevToolsWindowSurface {
    pub fn create(
        gpu: Arc<Gpu>,
        window: &NativeWindow,
        target_title: &str,
    ) -> Result<Self, String> {
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        let scale = (window.scale_factor() as f32).clamp(0.5, 4.0);
        let window_id = WindowId(window.id().0 as u64);

        let surface = window
            .create_vulkan_surface(&gpu)
            .map_err(|err| format!("devtools window surface creation failed: {err:?}"))?;
        let present = PresentConfig::from_sync_mode(
            &gpu.enabled_device_extensions,
            unbound_gpu::PresentSyncMode::Auto,
        )
        .with_composite_alpha(CompositeAlphaMode::Opaque);
        let swapchain = match Swapchain::new(&gpu, &surface, width, height, &present) {
            Ok(sc) => sc,
            Err(err) => {
                surface.destroy(&gpu);
                return Err(format!(
                    "devtools window swapchain creation failed: {err:?}"
                ));
            }
        };
        let mut renderer = match Renderer::new_shared(Arc::clone(&gpu), width, height) {
            Ok(r) => r,
            Err(err) => {
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                return Err(format!("devtools window renderer creation failed: {err:?}"));
            }
        };
        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(err) => {
                swapchain.destroy(&renderer.gpu);
                surface.destroy(&renderer.gpu);
                renderer.destroy();
                return Err(format!("devtools window atlas creation failed: {err:?}"));
            }
        };
        if let Err(err) = renderer.install_atlases(Arc::clone(&atlases)) {
            atlases.free();
            swapchain.destroy(&renderer.gpu);
            surface.destroy(&renderer.gpu);
            renderer.destroy();
            return Err(format!("devtools window atlas install failed: {err:?}"));
        }

        let title = format_devtools_window_title(target_title);
        window.set_title(&title);

        let viewport = Vec2::new(
            (width as f32 / scale).max(1.0),
            (height as f32 / scale).max(1.0),
        );
        Ok(Self {
            window_id,
            surface,
            swapchain,
            renderer,
            atlases,
            text_engine: create_devtools_text_engine(),
            glyph_cache: GlyphCache::new(),
            icon_atlas: unbound_icons::IconAtlas::new(),
            viewport,
            physical_size: (width, height),
            scale,
            title,
            scene_generation: 0,
            swapchain_dirty: false,
            bound_preview_slots: [None, None],
            ime_allowed: None,
            ime_cursor_area: None,
            last_host_sync_at: None,
            dirty: true,
        })
    }

    #[must_use]
    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    #[must_use]
    pub const fn bound_preview_target(&self) -> Option<VramPreviewTargetKey> {
        match self.bound_preview_slots[0] {
            Some(PreviewSlotTargetKey::Vram(key)) => Some(key),
            _ => None,
        }
    }

    #[must_use]
    pub const fn bound_preview_slots(&self) -> [Option<PreviewSlotTargetKey>; 2] {
        self.bound_preview_slots
    }

    #[must_use]
    pub const fn has_any_bound_preview(&self) -> bool {
        self.bound_preview_slots[0].is_some() || self.bound_preview_slots[1].is_some()
    }

    pub fn wait_all_in_flight_and_unbind_preview(&mut self) {
        let _ = self.renderer.wait_all_in_flight_and_unbind_preview();
        self.bound_preview_slots = [None, None];
    }

    pub fn sync_preview_slot_bindings(
        &mut self,
        targets: [Option<(PreviewSlotTargetKey, unbound_gpu::vk::ImageView)>; 2],
    ) -> [Option<u32>; 2] {
        let desired_keys = [targets[0].map(|(k, _)| k), targets[1].map(|(k, _)| k)];
        if desired_keys == self.bound_preview_slots {
            return [self.renderer.preview_slot(0), self.renderer.preview_slot(1)];
        }
        let needs_unbind = self
            .bound_preview_slots
            .iter()
            .zip(desired_keys.iter())
            .any(|(cur, next)| cur.is_some() && cur != next);
        if needs_unbind {
            self.wait_all_in_flight_and_unbind_preview();
        }
        let mut bound = [None; 2];
        for (idx, target) in targets.into_iter().enumerate() {
            if let Some((key, view)) = target {
                if self.bound_preview_slots[idx] != Some(key) {
                    if let Ok(slot) = self.renderer.bind_preview_slot(idx, view) {
                        self.bound_preview_slots[idx] = Some(key);
                        bound[idx] = Some(slot);
                    }
                } else {
                    bound[idx] = self.renderer.preview_slot(idx);
                }
            }
        }
        bound
    }

    pub fn sync_vram_preview_binding(
        &mut self,
        target: Option<(VramPreviewTargetKey, unbound_gpu::vk::ImageView)>,
    ) -> Option<u32> {
        self.sync_preview_slot_bindings([
            target.map(|(k, v)| (PreviewSlotTargetKey::Vram(k), v)),
            None,
        ])[0]
    }

    #[must_use]
    pub const fn viewport(&self) -> Vec2 {
        self.viewport
    }

    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn mark_dirty_throttled(&mut self, now: std::time::Instant) -> bool {
        if self.dirty {
            return false;
        }
        if self
            .last_host_sync_at
            .is_some_and(|last| now.duration_since(last) < DEVTOOLS_HOST_SYNC_THROTTLE)
        {
            return false;
        }
        self.last_host_sync_at = Some(now);
        self.dirty = true;
        true
    }

    pub fn set_window_focused(&mut self, _focused: bool) {
        self.dirty = true;
    }

    pub fn sync_ime(&mut self, window: &NativeWindow, ime_needed: bool) {
        if self.ime_allowed != Some(ime_needed) {
            self.ime_allowed = Some(ime_needed);
            window.set_ime_allowed(ime_needed);
        }
    }

    pub fn sync_ime_cursor_area(
        &mut self,
        window: &NativeWindow,
        area: Option<(i32, i32, u32, u32)>,
    ) {
        if let Some((x, y, w, h)) = area
            && self.ime_cursor_area != Some((x, y, w, h))
        {
            self.ime_cursor_area = Some((x, y, w, h));
            window.set_ime_cursor_area(
                unbound_platform::PhysicalPosition::new(x, y),
                unbound_platform::PhysicalSize::new(w, h),
            );
        } else if area.is_none() {
            self.ime_cursor_area = None;
        }
    }

    pub fn mark_swapchain_dirty(&mut self) {
        self.swapchain_dirty = true;
        self.dirty = true;
    }

    pub fn resize(&mut self, physical_width: u32, physical_height: u32, scale: f32) {
        let w = physical_width.max(1);
        let h = physical_height.max(1);
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale.clamp(0.5, 4.0)
        } else {
            self.scale
        };
        if self.physical_size != (w, h) {
            self.physical_size = (w, h);
            self.swapchain_dirty = true;
        }
        self.scale = safe_scale;
        self.viewport = Vec2::new(
            (w as f32 / safe_scale).max(1.0),
            (h as f32 / safe_scale).max(1.0),
        );
        self.dirty = true;
    }

    pub fn set_title(&mut self, window: &NativeWindow, target_title: &str) {
        let next = format_devtools_window_title(target_title);
        if self.title != next {
            self.title = next;
            window.set_title(&self.title);
        }
    }

    pub fn text_and_glyph_cache_mut(&mut self) -> (&mut TextEngine, &mut GlyphCache) {
        self.glyph_cache
            .begin_frame(self.scene_generation.wrapping_add(1));
        (&mut self.text_engine, &mut self.glyph_cache)
    }

    pub fn render_caches_mut(
        &mut self,
    ) -> (
        &mut TextEngine,
        &mut GlyphCache,
        &mut unbound_icons::IconAtlas,
    ) {
        let next_gen = self.scene_generation.wrapping_add(1);
        self.glyph_cache.begin_frame(next_gen);
        self.icon_atlas.begin_frame(next_gen);
        (
            &mut self.text_engine,
            &mut self.glyph_cache,
            &mut self.icon_atlas,
        )
    }

    pub fn render(
        &mut self,
        frame: &DevToolsUndockedFrame,
        theme_lut: &ThemeLut,
    ) -> Result<(), String> {
        let (target_w, target_h) = (self.physical_size.0.max(1), self.physical_size.1.max(1));
        if self.swapchain_dirty || self.swapchain.extent() != (target_w, target_h) {
            let present = PresentConfig::from_sync_mode(
                &self.renderer.gpu.enabled_device_extensions,
                unbound_gpu::PresentSyncMode::Auto,
            )
            .with_composite_alpha(CompositeAlphaMode::Opaque);
            self.swapchain
                .recreate(
                    &self.renderer.gpu,
                    &self.surface,
                    target_w,
                    target_h,
                    &present,
                )
                .map_err(|err| format!("devtools window swapchain recreate failed: {err:?}"))?;
            let (actual_w, actual_h) = self.swapchain.extent();
            let _ = self.renderer.ensure_depth_size(actual_w, actual_h);
            self.swapchain_dirty = false;
        }

        let _ = self.renderer.write_theme_lut(theme_lut);
        if frame.inspector_params.is_empty() {
            self.renderer.clear_inspector_params();
        } else {
            self.renderer
                .write_inspector_params(&frame.inspector_params);
        }
        self.renderer.clear_compare_diff_params();
        if !frame.atlas_uploads.is_empty() {
            self.atlases
                .upload_batch(&self.renderer.gpu, &frame.atlas_uploads)
                .map_err(|err| format!("devtools window atlas upload failed: {err:?}"))?;
        }
        self.renderer
            .wait_for_previous_frame()
            .map_err(|err| format!("devtools window wait_for_previous_frame failed: {err:?}"))?;

        match self.swapchain.acquire_outcome(500_000_000) {
            Ok(AcquireOutcome::Ready { image, suboptimal }) => {
                if suboptimal {
                    self.swapchain_dirty = true;
                }
                self.scene_generation = self.scene_generation.wrapping_add(1).max(1);
                let (actual_w, actual_h) = self.swapchain.extent();
                let camera = Camera::ui((actual_w as f32, actual_h as f32), self.scale);
                let scene = SceneUpload {
                    primitives: &frame.primitives,
                    transforms: &[],
                    clips: &frame.clips,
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
                self.renderer.set_clear_alpha(1.0);
                let present_damage = match self.renderer.render_into_swapchain_ring(
                    &scene,
                    &mut self.swapchain,
                    &image,
                    None,
                ) {
                    Ok((_, dmg)) => dmg,
                    Err(err) => {
                        self.swapchain_dirty = true;
                        return Err(format!("devtools window render failed: {err:?}"));
                    }
                };
                crate::runtime::sync_icon_atlas_page_sizes_from(
                    &mut self.icon_atlas,
                    &self.atlases,
                );
                match self.swapchain.present_outcome_with_damage(
                    &self.renderer.gpu,
                    image.index,
                    image.render_finished,
                    present_damage,
                ) {
                    Ok(unbound_gpu::surface::PresentOutcome::Optimal) => {
                        self.dirty = false;
                        self.last_host_sync_at = Some(std::time::Instant::now());
                        Ok(())
                    }
                    Ok(unbound_gpu::surface::PresentOutcome::Recreate) => {
                        self.swapchain_dirty = true;
                        self.dirty = false;
                        self.last_host_sync_at = Some(std::time::Instant::now());
                        Ok(())
                    }
                    Err(err) => {
                        self.swapchain_dirty = true;
                        Err(format!("devtools window present failed: {err:?}"))
                    }
                }
            }
            Ok(AcquireOutcome::OutOfDate) => {
                self.swapchain_dirty = true;
                Err("devtools window swapchain out of date".to_owned())
            }
            Err(err) => Err(format!("devtools window acquire failed: {err:?}")),
        }
    }

    pub fn destroy(self) {
        self.renderer.gpu.wait_idle();
        self.swapchain.destroy(&self.renderer.gpu);
        self.surface.destroy(&self.renderer.gpu);
        self.atlases.free();
        self.renderer.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devtools_text_engine_budget_capped_at_512_kib() {
        const MAX_BUDGET_BYTES: usize = 512 * 1024;
        const {
            assert!(
                DEVTOOLS_TEXT_CACHE_BUDGET_BYTES <= MAX_BUDGET_BYTES,
                "DEVTOOLS_TEXT_CACHE_BUDGET_BYTES must be <= 512 KiB"
            );
        };
        let engine = create_devtools_text_engine();
        assert_eq!(
            engine.cache_budget_bytes(),
            DEVTOOLS_TEXT_CACHE_BUDGET_BYTES
        );
        assert!(engine.cache_budget_bytes() <= MAX_BUDGET_BYTES);
    }
}
