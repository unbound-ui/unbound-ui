//! Chrome 风格独立原生 DevTools 窗口表面（`DevToolsWindowSurface`）。
//!
//! 复用宿主窗口同一份 `Arc<Gpu>`（同 `VkDevice`），但独立持有该原生窗口的
//! `Surface`、`Swapchain`、`Renderer`、`AtlasSet`、`TextEngine` 与 `GlyphCache`，
//! 与宿主的字形图集、场景缓冲及呈现节流彻底隔离，确保独立 DevTools 窗口
//! 具备原生窗口装饰、可拖拽缩放、跨显示器移动与独立渲染闭环。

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

/// 独立 DevTools 窗口默认逻辑宽度。
pub const DEVTOOLS_WINDOW_DEFAULT_WIDTH: u32 = 960;
/// 独立 DevTools 窗口默认逻辑高度。
pub const DEVTOOLS_WINDOW_DEFAULT_HEIGHT: u32 = 640;
/// 独立 DevTools 窗口最小逻辑宽度。
pub const DEVTOOLS_WINDOW_MIN_WIDTH: u32 = 480;
/// 独立 DevTools 窗口最小逻辑高度。
pub const DEVTOOLS_WINDOW_MIN_HEIGHT: u32 = 360;
/// 独立 DevTools 辅助窗口的 `TextEngine` 缓存字节预算上限（512 KiB）。
pub const DEVTOOLS_TEXT_CACHE_BUDGET_BYTES: usize = 512 * 1024;
/// 独立 DevTools 窗口宿主帧同步最小节流间隔（约 30Hz，避免宿主每帧强迫同主线程双交换链渲染）。
const DEVTOOLS_HOST_SYNC_THROTTLE: std::time::Duration = std::time::Duration::from_millis(33);

/// 构造独立 DevTools 辅助窗口专用的 `TextEngine`（直接按 `512 KiB` 预算构造）。
#[must_use]
pub fn create_devtools_text_engine() -> TextEngine {
    TextEngine::with_cache_budget(DEVTOOLS_TEXT_CACHE_BUDGET_BYTES)
}

/// 返回独立 DevTools 原生窗口绑定的宿主能力（固定为 [`crate::host_capabilities::HostCapabilities::desktop_app`]）。
///
/// 即使宿主主窗口处于 `BareSurface` 裸表面模式，独立 DevTools 辅助窗口仍按单窗粒度享有完整的桌面应用能力。
#[must_use]
pub const fn devtools_window_host_capabilities() -> crate::host_capabilities::HostCapabilities {
    crate::host_capabilities::HostCapabilities::desktop_app()
}

/// 构造 Chrome 风格独立 DevTools 原生窗口的标准配置（启用系统原生标题栏装饰与自由缩放）。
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

/// 格式化独立 DevTools 窗口标题（`"DevTools - <target_title>"`）。
#[must_use]
pub fn format_devtools_window_title(target_title: &str) -> String {
    let trimmed = target_title.trim();
    if trimmed.is_empty() {
        "DevTools".to_owned()
    } else {
        format!("DevTools - {trimmed}")
    }
}

/// 独立 DevTools 原生窗口的 Vulkan 呈现表面与文本光栅上下文。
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
    /// 当前独立窗口双预览槽位所绑定的宿主纹理目标与代次（用于防 UAF 同步解绑）。
    bound_preview_slots: [Option<PreviewSlotTargetKey>; 2],
    /// 最近一次同步至独立 DevTools 窗口的平台 IME 开关状态。
    ime_allowed: Option<bool>,
    /// 最近一次同步至独立 DevTools 窗口的平台 IME 光标物理像素区域。
    ime_cursor_area: Option<(i32, i32, u32, u32)>,
    /// 最近一次被动宿主帧同步标脏或呈现完成的时间戳（用于 30Hz 节流）。
    last_host_sync_at: Option<std::time::Instant>,
    /// 是否需要重绘独立 DevTools 窗口。
    pub dirty: bool,
}

/// 独立 DevTools 窗口零拷贝预览当前绑定的宿主纹理标识与代次快照。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VramPreviewTargetKey {
    /// 物理资源细分类别。
    pub kind: unbound_gpu::VramResourceKind,
    /// 快照资源 ID。
    pub resource_id: u64,
    /// 外部 Bindless 槽位或内部图集页层号。
    pub slot_or_layer: u32,
    /// 宿主侧资源代次。
    pub generation: u64,
}

/// 独立 DevTools 窗口双预览槽位通用目标键（统一覆盖 VRAM 资源、截存锚点 RT 与离屏重放缓存）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PreviewSlotTargetKey {
    /// 来自 VRAM 检查器的宿主外部纹理或图集页。
    Vram(VramPreviewTargetKey),
    /// 来自 `RenderCaptureStore` 截存的锚点 RT 快照。
    CapturedRt {
        /// 抓帧 ID。
        capture_id: u64,
        /// 快照下标。
        snapshot_index: usize,
        /// 图像视图原始句柄（防回收复用碰撞）。
        view_raw: u64,
    },
    /// 来自冻结帧离屏重放缓存的输出纹理。
    ReplayedTarget {
        /// 抓帧 ID。
        capture_id: u64,
        /// 事件 ID。
        event_id: u32,
        /// 图像视图原始句柄。
        view_raw: u64,
    },
}

impl DevToolsWindowSurface {
    /// 基于共享 `Arc<Gpu>` 与已创建的平台原生窗口初始化独立 DevTools 呈现表面。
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

    /// 返回绑定的平台原生窗口唯一标识符。
    #[must_use]
    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    /// 返回当前独立窗口零拷贝预览槽位 0 绑定的 VRAM 宿主纹理目标（兼容旧调用方）。
    #[must_use]
    pub const fn bound_preview_target(&self) -> Option<VramPreviewTargetKey> {
        match self.bound_preview_slots[0] {
            Some(PreviewSlotTargetKey::Vram(key)) => Some(key),
            _ => None,
        }
    }

    /// 返回当前独立窗口双预览槽位绑定的宿主纹理目标快照。
    #[must_use]
    pub const fn bound_preview_slots(&self) -> [Option<PreviewSlotTargetKey>; 2] {
        self.bound_preview_slots
    }

    /// 判断独立窗口是否存在任一已绑定的零拷贝预览槽位。
    #[must_use]
    pub const fn has_any_bound_preview(&self) -> bool {
        self.bound_preview_slots[0].is_some() || self.bound_preview_slots[1].is_some()
    }

    /// 等待独立窗口自身全部在飞帧围栏完成后，将全部瞬态预览槽位重绑为 `dummy_rgba`（严禁调用 `vkDeviceWaitIdle`）。
    pub fn wait_all_in_flight_and_unbind_preview(&mut self) {
        let _ = self.renderer.wait_all_in_flight_and_unbind_preview();
        self.bound_preview_slots = [None, None];
    }

    /// 同步独立窗口双预览槽位 `[0..2]` 的外部纹理绑定：
    /// 任一旧槽位失活或目标变更时先经 `wait_all_in_flight_and_unbind_preview` 安全解绑（严禁 `vkDeviceWaitIdle`），
    /// 再绑定全部新目标，确保双槽卷帘对比与 VRAM 预览零 UAF。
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

    /// 同步独立窗口瞬态 `u_atlas_rgba` 外部槽位 0 绑定（委托双槽实现保持向后兼容）。
    pub fn sync_vram_preview_binding(
        &mut self,
        target: Option<(VramPreviewTargetKey, unbound_gpu::vk::ImageView)>,
    ) -> Option<u32> {
        self.sync_preview_slot_bindings([
            target.map(|(k, v)| (PreviewSlotTargetKey::Vram(k), v)),
            None,
        ])[0]
    }

    /// 返回独立 DevTools 窗口当前逻辑视口尺寸。
    #[must_use]
    pub const fn viewport(&self) -> Vec2 {
        self.viewport
    }

    /// 返回独立 DevTools 窗口当前 DPI 缩放比。
    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    /// 标记独立 DevTools 窗口需要重绘。
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// 按最小节流间隔（`33ms` / ~30Hz）标记独立 DevTools 窗口需要重绘。
    ///
    /// 用于宿主窗口每帧渲染后的被动同步，避免宿主高刷每帧强迫同主线程双交换链渲染；
    /// 独立窗口自身交互仍直接调用无节流的 [`Self::mark_dirty`]。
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

    /// 标记独立 DevTools 窗口激活态变化需要重绘（逻辑焦点由 `AppRuntime` 唯一无头真源维护）。
    pub fn set_window_focused(&mut self, _focused: bool) {
        self.dirty = true;
    }

    /// 同步独立 DevTools 窗口的平台 IME 开关状态（仅在变化时调用平台层）。
    pub fn sync_ime(&mut self, window: &NativeWindow, ime_needed: bool) {
        if self.ime_allowed != Some(ime_needed) {
            self.ime_allowed = Some(ime_needed);
            window.set_ime_allowed(ime_needed);
        }
    }

    /// 同步独立 DevTools 窗口的平台 IME 候选框光标物理像素区域（仅在变化时调用平台层）。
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

    /// 标记交换链需要重建并触发重绘。
    pub fn mark_swapchain_dirty(&mut self) {
        self.swapchain_dirty = true;
        self.dirty = true;
    }

    /// 同步独立 DevTools 窗口物理尺寸与 DPI 缩放比。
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

    /// 更新独立 DevTools 窗口标题（仅在目标标题变化时下发原生标题同步）。
    pub fn set_title(&mut self, window: &NativeWindow, target_title: &str) {
        let next = format_devtools_window_title(target_title);
        if self.title != next {
            self.title = next;
            window.set_title(&self.title);
        }
    }

    /// 可变借用独立 DevTools 窗口专属的文本引擎与字形缓存（零共享污染）。
    pub fn text_and_glyph_cache_mut(&mut self) -> (&mut TextEngine, &mut GlyphCache) {
        self.glyph_cache
            .begin_frame(self.scene_generation.wrapping_add(1));
        (&mut self.text_engine, &mut self.glyph_cache)
    }

    /// 可变借用独立 DevTools 窗口专属的文本引擎、字形缓存与矢量图标图集（零共享污染）。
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

    /// 将单帧独立 DevTools 渲染数据包提交至独立 Vulkan 交换链并呈现。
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
                // 渲染提交已完成待上传批次录制与阶梯扩容，同步实际页尺寸回独立 IconAtlas。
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

    /// 显式销毁独立 DevTools 窗口占用的全部 Vulkan 表面、交换链、图集与渲染器资源。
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
