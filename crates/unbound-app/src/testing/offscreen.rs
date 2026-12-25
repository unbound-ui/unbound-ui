//! L3 离屏渲染测试宿主（`offscreen-test` feature）：无窗口、无交换链驱动完整渲染管线。

use std::fmt;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_asset::{
    AssetId, AtlasPageId, BC7_ATLAS_PAGE_SIZE, CompressedTexturePayload,
    decode_bc7_to_rgba8_fallback,
};
use unbound_gpu::atlas::AtlasSet;
use unbound_gpu::device::{Gpu, create_headless_gpu, is_l3_required_from_env};
use unbound_gpu::{Camera, CustomViewportPass, ManagedExternalTextureDesc, Renderer};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_theme::ThemeSet;

use crate::theme_driver::{ThemeTransitionDriver, make_theme_snapshot_key};
use crate::{
    AppKey, AppRuntime, Application, Bc7GpuOp, CustomViewportFrameEntry, DirtyFlags,
    ExternalTextureHandle, ExternalTextureOp, FrameReport, ManagedExternalTextureOp, Modifiers,
    TileAtlasOp, VideoSurfaceOp,
};

use super::{BeforeRenderHookFn, InteractionDriver};

/// 进程级共享无头 Vulkan 设备（优先硬件 GPU，回退 Lavapipe / SwiftShader 等软光栅）。
static SHARED_OFFSCREEN_GPU: OnceLock<Result<Arc<Gpu>, String>> = OnceLock::new();

/// 串行化多线程测试中的 GPU 提交与回读，避免并发驱动/队列竞争。
static GPU_SUBMIT_MUTEX: Mutex<()> = Mutex::new(());

/// L3 离屏测试宿主初始化错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OffscreenInitError {
    /// 环境中既无可用硬件 Vulkan GPU，也无可用软光栅实现。
    NoVulkanDevice(String),
    /// 离屏渲染器或图集分配失败。
    RendererInit(String),
}

impl fmt::Display for OffscreenInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVulkanDevice(msg) => write!(f, "no headless Vulkan device available: {msg}"),
            Self::RendererInit(msg) => write!(f, "failed to initialize offscreen renderer: {msg}"),
        }
    }
}

impl std::error::Error for OffscreenInitError {}

/// 获取进程内共享的单实例无头 Vulkan 设备（复用 `unbound-gpu` 统一工厂）。
pub fn shared_offscreen_gpu() -> Result<Arc<Gpu>, OffscreenInitError> {
    let result = SHARED_OFFSCREEN_GPU.get_or_init(|| {
        create_headless_gpu(8 << 20, 1 << 20)
            .map(Arc::new)
            .map_err(|err| err.to_string())
    });
    match result {
        Ok(gpu) => Ok(gpu.clone()),
        Err(msg) => {
            if is_l3_required_from_env() {
                panic!(
                    "UNBOUND_L3_REQUIRED=1 is set, but L3 shared headless Vulkan device failed: {msg}"
                );
            }
            Err(OffscreenInitError::NoVulkanDevice(msg.clone()))
        }
    }
}

/// 离屏渲染回读得到的直通 RGBA8 图像。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    /// 图像像素宽度。
    pub width: u32,
    /// 图像像素高度。
    pub height: u32,
    /// 行优先 RGBA8 字节数组（长度 = `width * height * 4`）。
    pub rgba: Vec<u8>,
}

impl RgbaImage {
    /// 从渲染器回读的 BGRA8 字节数组构造 RGBA8 图像（原地交换 R/B 通道）。
    #[must_use]
    pub fn from_bgra8(width: u32, height: u32, mut bgra: Vec<u8>) -> Self {
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Self {
            width,
            height,
            rgba: bgra,
        }
    }

    /// 读取坐标 `(x, y)` 的 RGBA8 像素；越界时返回 `[0, 0, 0, 0]`。
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let idx = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[idx],
            self.rgba[idx + 1],
            self.rgba[idx + 2],
            self.rgba[idx + 3],
        ]
    }

    /// 将逻辑矩形裁剪到当前图像整数像素边界 `(x0, y0, x1, y1)`。
    fn clamp_rect(&self, rect: Rect) -> Option<(u32, u32, u32, u32)> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let x0 = (rect.origin.x.floor().max(0.0) as u32).min(self.width);
        let y0 = (rect.origin.y.floor().max(0.0) as u32).min(self.height);
        let x1 = ((rect.origin.x + rect.size.x).ceil().max(0.0) as u32).min(self.width);
        let y1 = ((rect.origin.y + rect.size.y).ceil().max(0.0) as u32).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            None
        } else {
            Some((x0, y0, x1, y1))
        }
    }

    /// 判断指定矩形区域内所有像素是否完全一致（纯色/空白检测）。
    #[must_use]
    pub fn region_is_uniform(&self, rect: Rect) -> bool {
        let Some((x0, y0, x1, y1)) = self.clamp_rect(rect) else {
            return true;
        };
        let first = self.pixel(x0, y0);
        for y in y0..y1 {
            for x in x0..x1 {
                if self.pixel(x, y) != first {
                    return false;
                }
            }
        }
        true
    }

    /// 计算指定矩形区域内 RGB 通道的总方差（用于检测非纯色渲染内容）。
    #[must_use]
    pub fn region_variance(&self, rect: Rect) -> f64 {
        let Some((x0, y0, x1, y1)) = self.clamp_rect(rect) else {
            return 0.0;
        };
        let count = f64::from((x1 - x0) * (y1 - y0));
        if count <= 1.0 {
            return 0.0;
        }
        let mut sum = [0.0f64; 3];
        for y in y0..y1 {
            for x in x0..x1 {
                let p = self.pixel(x, y);
                sum[0] += f64::from(p[0]);
                sum[1] += f64::from(p[1]);
                sum[2] += f64::from(p[2]);
            }
        }
        let mean = [sum[0] / count, sum[1] / count, sum[2] / count];
        let mut sq = 0.0f64;
        for y in y0..y1 {
            for x in x0..x1 {
                let p = self.pixel(x, y);
                for c in 0..3 {
                    let d = f64::from(p[c]) - mean[c];
                    sq += d * d;
                }
            }
        }
        sq / (count * 3.0)
    }

    /// 计算两帧在指定矩形区域内发生变化的像素占比（单通道差值 > `channel_tolerance` 计为变化）。
    #[must_use]
    pub fn diff_region_ratio(&self, other: &Self, rect: Rect, channel_tolerance: u8) -> f64 {
        if self.width != other.width || self.height != other.height {
            return 1.0;
        }
        let Some((x0, y0, x1, y1)) = self.clamp_rect(rect) else {
            return 0.0;
        };
        let total = (x1 - x0) * (y1 - y0);
        if total == 0 {
            return 0.0;
        }
        let mut changed = 0u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let a = self.pixel(x, y);
                let b = other.pixel(x, y);
                let max_d = a[0]
                    .abs_diff(b[0])
                    .max(a[1].abs_diff(b[1]))
                    .max(a[2].abs_diff(b[2]))
                    .max(a[3].abs_diff(b[3]));
                if max_d > channel_tolerance {
                    changed += 1;
                }
            }
        }
        f64::from(changed) / f64::from(total)
    }

    /// 计算两帧在指定矩形区域内的最大单通道像素差。
    #[must_use]
    pub fn diff_region_max_delta(&self, other: &Self, rect: Rect) -> u8 {
        if self.width != other.width || self.height != other.height {
            return u8::MAX;
        }
        let Some((x0, y0, x1, y1)) = self.clamp_rect(rect) else {
            return 0;
        };
        let mut max_delta = 0u8;
        for y in y0..y1 {
            for x in x0..x1 {
                let a = self.pixel(x, y);
                let b = other.pixel(x, y);
                let d = a[0]
                    .abs_diff(b[0])
                    .max(a[1].abs_diff(b[1]))
                    .max(a[2].abs_diff(b[2]))
                    .max(a[3].abs_diff(b[3]));
                max_delta = max_delta.max(d);
            }
        }
        max_delta
    }

    /// 将当前 RGBA8 图像写入 PNG 文件（自动创建父目录）。
    pub fn save_png(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let file = File::create(path).map_err(|e| e.to_string())?;
        let writer = BufWriter::new(file);
        let mut encoder = png::Encoder::new(writer, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png_writer = encoder.write_header().map_err(|e| e.to_string())?;
        png_writer
            .write_image_data(&self.rgba)
            .map_err(|e| e.to_string())
    }
}

/// L3 离屏渲染测试宿主：在无 OS 窗口与交换链的条件下驱动完整应用渲染并回读 RGBA8 像素。
pub struct OffscreenTestHarness<A: Application> {
    runtime: AppRuntime<A>,
    renderer: Option<Renderer>,
    atlases: Arc<AtlasSet>,
    theme_driver: ThemeTransitionDriver,
    on_before_render: Option<BeforeRenderHookFn<A>>,
    on_before_render_context: Option<crate::window_runner::SingleWindowBeforeRenderContextHook<A>>,
    viewport_pass_factories: Vec<crate::window_host_core::RegisteredViewportPassFactory>,
    external_gpu_slots: FxHashMap<
        ExternalTextureHandle,
        (
            u32,
            u32,
            u32,
            bool,
            unbound_gpu::ExternalTextureFilter,
            unbound_gpu::TextureAddressMode,
        ),
    >,
    bound_snapshots:
        FxHashMap<ExternalTextureHandle, std::sync::Arc<unbound_gpu::SharedSnapshotTexture>>,
    blur_tracker: unbound_gpu::TextureBlurSlotTracker,
    bc7_fallback_pages: FxHashMap<AtlasPageId, (u32, Vec<u8>)>,
    bc7_fallback_standalone: FxHashMap<AssetId, u32>,
    scene_generation: u64,
    /// 最近一次已上传至 GPU 渲染器的 `AppRuntime::scene_revision` 修订号。
    uploaded_scene_revision: Option<u64>,
    /// 是否启用 GPU 局部重绘（`Renderer::render_with_damage`）以供 L3 像素一致性回归测试验证。
    partial_redraw_enabled: bool,
    /// 最近一帧 GPU 实际执行的物理像素局部重绘脏区（全帧回退时为 `None`）。
    last_gpu_render_damage: Option<unbound_gpu::damage::DamageRect>,
    /// 最近一帧触发 GPU 全帧回退的原因（局部重绘成功时为 `None`）。
    last_gpu_full_redraw_reason: Option<unbound_gpu::damage::FullRedrawReason>,
    last_frame: Option<RgbaImage>,
    last_report: Option<FrameReport>,
    failure_dump_dir: Option<PathBuf>,
}

impl<A: Application> OffscreenTestHarness<A> {
    /// 尝试构造 L3 离屏测试宿主；当环境中无可用 Vulkan/软光栅设备时返回 `Err` 供测试显式跳过。
    pub fn try_new(app: A, width: u32, height: u32) -> Result<Self, OffscreenInitError> {
        Self::try_new_with_host_capabilities(
            app,
            width,
            height,
            crate::host_capabilities::HostCapabilities::desktop_app(),
        )
    }

    /// 按显式 [`crate::host_capabilities::HostCapabilities`] 尝试构造 L3 离屏测试宿主。
    pub fn try_new_with_host_capabilities(
        app: A,
        width: u32,
        height: u32,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Result<Self, OffscreenInitError> {
        let w = width.max(1);
        let h = height.max(1);
        let gpu = shared_offscreen_gpu()?;
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

        let mut renderer = Renderer::new_shared(Arc::clone(&gpu), w, h)
            .map_err(|e| OffscreenInitError::RendererInit(e.to_string()))?;
        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(e) => {
                let msg = e.to_string();
                renderer.destroy();
                return Err(OffscreenInitError::RendererInit(msg));
            }
        };
        if let Err(err) = renderer.install_atlases(Arc::clone(&atlases)) {
            renderer.destroy();
            return Err(OffscreenInitError::RendererInit(err.to_string()));
        }

        let mut runtime = AppRuntime::with_host_capabilities(
            app,
            Vec2::new(w as f32, h as f32),
            host_capabilities,
        );
        let video_tier = renderer.video_upload_capabilities().active_tier;
        runtime.asset_hub_mut().set_video_upload_tier(video_tier);
        let bc7_caps = renderer.compressed_texture_capabilities();
        runtime.asset_hub_mut().set_bc7_capabilities(bc7_caps);
        runtime.asset_hub_mut().set_bc7_gpu_backed(true);
        runtime.asset_hub_mut().set_tile_atlas_gpu_backed(true);
        runtime
            .asset_hub_mut()
            .set_gpu_device_luid(renderer.device_luid().map(|luid| luid.bytes));

        let ctx = runtime.context();
        let theme_driver = ThemeTransitionDriver::new(
            ThemeSet::for_product_with_system_accent(
                ctx.preset,
                ctx.accent,
                ctx.resolved_system_accent(),
            ),
            ctx.theme,
        );

        Ok(Self {
            runtime,
            renderer: Some(renderer),
            atlases,
            theme_driver,
            on_before_render: None,
            on_before_render_context: None,
            viewport_pass_factories: Vec::new(),
            external_gpu_slots: FxHashMap::default(),
            bound_snapshots: FxHashMap::default(),
            blur_tracker: unbound_gpu::TextureBlurSlotTracker::new(),
            bc7_fallback_pages: FxHashMap::default(),
            bc7_fallback_standalone: FxHashMap::default(),
            scene_generation: 0,
            uploaded_scene_revision: None,
            partial_redraw_enabled: false,
            last_gpu_render_damage: None,
            last_gpu_full_redraw_reason: None,
            last_frame: None,
            last_report: None,
            failure_dump_dir: None,
        })
    }

    /// 构造 L3 离屏测试宿主，初始化失败时直接 panic。
    #[must_use]
    pub fn new(app: A, width: u32, height: u32) -> Self {
        Self::try_new(app, width, height)
            .unwrap_or_else(|err| panic!("OffscreenTestHarness::new failed: {err}"))
    }

    /// 返回当前共享无头 Vulkan 设备名称（用于诊断输出）。
    #[must_use]
    pub fn device_name(&self) -> String {
        self.renderer
            .as_ref()
            .map(|r| r.gpu.device_name())
            .unwrap_or_default()
    }

    /// 配置像素断言失败时自动导出 PNG 截图的目录（链式构造）。
    #[must_use]
    pub fn with_failure_dump_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.failure_dump_dir = Some(dir.into());
        self
    }

    /// 注册每帧构建前执行的 `on_before_render` 钩子（链式构造）。
    #[must_use]
    pub fn with_on_before_render(
        mut self,
        hook: impl FnMut(&mut AppRuntime<A>) + Send + 'static,
    ) -> Self {
        self.on_before_render = Some(Box::new(hook));
        self
    }

    /// 设置或替换 `on_before_render` 钩子。
    pub fn set_on_before_render(&mut self, hook: impl FnMut(&mut AppRuntime<A>) + Send + 'static) {
        self.on_before_render = Some(Box::new(hook));
        self.runtime.invalidate();
    }

    /// 注册携带受管离屏快照宿主的 `on_before_render_context` 钩子（链式构造，ADR-0117）。
    #[must_use]
    pub fn with_on_before_render_context(
        mut self,
        hook: impl FnMut(&mut crate::BeforeRenderContext<'_, A>) -> crate::DirtyFlags + Send + 'static,
    ) -> Self {
        self.on_before_render_context = Some(Box::new(hook));
        self
    }

    /// 设置或替换 `on_before_render_context` 钩子（ADR-0117）。
    pub fn set_on_before_render_context(
        &mut self,
        hook: impl FnMut(&mut crate::BeforeRenderContext<'_, A>) -> crate::DirtyFlags + Send + 'static,
    ) {
        self.on_before_render_context = Some(Box::new(hook));
        self.runtime.invalidate();
    }

    /// 注册自定义 3D 视口离屏渲染通道（链式构造）。
    pub fn with_viewport_pass(mut self, pass: Box<dyn CustomViewportPass>) -> Result<Self, String> {
        self.register_viewport_pass(pass)?;
        Ok(self)
    }

    /// 向离屏渲染器注册自定义 3D 视口渲染通道。
    pub fn register_viewport_pass(
        &mut self,
        pass: Box<dyn CustomViewportPass>,
    ) -> Result<(), String> {
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| "offscreen renderer already destroyed".to_string())?;
        renderer
            .register_viewport_pass(pass)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// 注册自定义 3D 视口渲染通道工厂（链式构造，支持 `DeviceLost` 重建自动重放）。
    pub fn with_viewport_pass_factory(
        mut self,
        factory: impl Fn() -> Box<dyn CustomViewportPass> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        self.register_viewport_pass_factory(factory)?;
        Ok(self)
    }

    /// 登记自定义 3D 视口渲染通道工厂并立即向当前离屏渲染器注册一个实例。
    pub fn register_viewport_pass_factory(
        &mut self,
        factory: impl Fn() -> Box<dyn CustomViewportPass> + Send + Sync + 'static,
    ) -> Result<(), String> {
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        if self.renderer.is_none() {
            return Err("offscreen renderer already destroyed".to_string());
        }
        crate::window_host_core::register_viewport_pass_factory(
            &mut self.runtime,
            self.renderer.as_mut(),
            &mut self.viewport_pass_factories,
            factory,
        );
        Ok(())
    }

    /// 批量登记已装箱的自定义 3D 视口渲染通道工厂（供门面适配器透传）。
    pub fn register_boxed_viewport_pass_factories(
        &mut self,
        factories: Vec<crate::window_runner::ViewportPassFactory>,
    ) -> Result<(), String> {
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        if self.renderer.is_none() {
            return Err("offscreen renderer already destroyed".to_string());
        }
        let start = self.viewport_pass_factories.len();
        self.viewport_pass_factories
            .extend(factories.into_iter().map(|factory| {
                crate::window_host_core::RegisteredViewportPassFactory { id: None, factory }
            }));
        crate::window_host_core::register_all_viewport_passes(
            &mut self.runtime,
            self.renderer.as_mut(),
            &self.viewport_pass_factories[start..],
        );
        Ok(())
    }

    /// 模拟 `DeviceLost` 完整 GPU 恢复闭环（先 `on_detach` 拆旧设备，再重建渲染器并重放工厂触发 `on_attach`）。
    pub fn simulate_device_lost_recovery(&mut self) -> Result<(), String> {
        let gpu = shared_offscreen_gpu().map_err(|e| e.to_string())?;
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

        self.external_gpu_slots.clear();
        self.bound_snapshots.clear();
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
        self.runtime.clear_icon_atlas();
        self.runtime.request_full_rebuild();
        self.uploaded_scene_revision = None;

        let (width, height) = match self.renderer.take() {
            Some(mut old_renderer) => {
                let size = old_renderer.size();
                let _ = old_renderer.wait_all_in_flight_and_unbind_preview();
                self.runtime.clear_bound_frame_preview_slots();
                self.runtime.on_snapshot_pool_device_lost();
                let _ = self
                    .runtime
                    .render_captures_mut()
                    .on_device_lost(Some(&old_renderer.gpu));
                old_renderer.gpu.wait_idle();
                old_renderer.destroy();
                size
            }
            None => return Err("offscreen renderer already destroyed".to_string()),
        };

        let mut renderer = Renderer::new_shared(Arc::clone(&gpu), width.max(1), height.max(1))
            .map_err(|e| e.to_string())?;
        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(e) => {
                let msg = e.to_string();
                renderer.destroy();
                return Err(msg);
            }
        };
        if let Err(err) = renderer.install_atlases(Arc::clone(&atlases)) {
            renderer.destroy();
            return Err(err.to_string());
        }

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
        self.atlases = atlases;
        crate::window_host_core::register_all_viewport_passes(
            &mut self.runtime,
            self.renderer.as_mut(),
            &self.viewport_pass_factories,
        );
        self.runtime.on_snapshot_pool_device_recovered();
        Ok(())
    }

    /// 只读借用内部 [`AppRuntime`]。
    #[must_use]
    pub const fn runtime(&self) -> &AppRuntime<A> {
        &self.runtime
    }

    /// 返回当前离屏渲染器持有的独立 [`Arc<AtlasSet>`] 句柄。
    #[must_use]
    pub const fn atlases(&self) -> &Arc<AtlasSet> {
        &self.atlases
    }

    /// 可变借用内部 [`AppRuntime`]。
    pub fn runtime_mut(&mut self) -> &mut AppRuntime<A> {
        &mut self.runtime
    }

    /// 同时可变借用内部 [`AppRuntime`] 与离屏 [`Renderer`]（供测试校验 GPU 槽位绑定与异步导出）。
    pub fn runtime_and_renderer_mut(&mut self) -> (&mut AppRuntime<A>, Option<&mut Renderer>) {
        (&mut self.runtime, self.renderer.as_mut())
    }

    /// 设置当前离屏测试宿主活跃的 2D 画布世界相机。
    pub fn set_canvas_camera(&mut self, camera: Option<crate::CanvasCamera2D>) {
        self.runtime.set_canvas_camera(camera);
    }

    /// 读取当前离屏测试宿主活跃的 2D 画布世界相机配置。
    #[must_use]
    pub const fn canvas_camera(&self) -> Option<crate::CanvasCamera2D> {
        self.runtime.canvas_camera()
    }

    /// 获取最近一次渲染回读的 RGBA8 图像。
    #[must_use]
    pub const fn last_frame(&self) -> Option<&RgbaImage> {
        self.last_frame.as_ref()
    }

    /// 获取最近一次 [`FrameReport`]。
    #[must_use]
    pub const fn last_report(&self) -> Option<&FrameReport> {
        self.last_report.as_ref()
    }

    /// 调整离屏渲染目标与运行时逻辑视口尺寸（像素）。
    pub fn resize_target(&mut self, width: u32, height: u32) -> Result<(), String> {
        let w = width.max(1);
        let h = height.max(1);
        self.runtime.resize(Vec2::new(w as f32, h as f32));
        let _ = self.runtime.render_captures_mut().on_surface_resized();
        self.uploaded_scene_revision = None;
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| "offscreen renderer already destroyed".to_string())?;
        renderer.resize(w, h).map_err(|e| e.to_string())
    }

    /// 仅调整离屏 Vulkan 渲染目标物理像素尺寸，保留运行时既有逻辑视口与 `os_scale`。
    pub fn resize_renderer_only(&mut self, width: u32, height: u32) -> Result<(), String> {
        let w = width.max(1);
        let h = height.max(1);
        self.uploaded_scene_revision = None;
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| "offscreen renderer already destroyed".to_string())?;
        renderer.resize(w, h).map_err(|e| e.to_string())
    }

    /// 开启或关闭离屏 GPU 局部重绘路径（`Renderer::render_with_damage`），供 L3 逐像素一致性回归对比。
    pub fn set_partial_redraw_enabled(&mut self, enabled: bool) {
        self.partial_redraw_enabled = enabled;
    }

    /// 返回最近一帧 GPU 实际执行的物理像素局部重绘脏区（全帧回退时为 `None`）。
    #[must_use]
    pub const fn last_gpu_render_damage(&self) -> Option<unbound_gpu::damage::DamageRect> {
        self.last_gpu_render_damage
    }

    /// 返回最近一帧触发 GPU 全帧回退的原因（局部重绘成功时为 `None`）。
    #[must_use]
    pub const fn last_gpu_full_redraw_reason(
        &self,
    ) -> Option<unbound_gpu::damage::FullRedrawReason> {
        self.last_gpu_full_redraw_reason
    }

    /// 推进并离屏渲染单帧，同步全部纹理/3D 视口资源并回读 RGBA8 像素。
    pub fn render_frame(&mut self, dt: f32) -> Result<RgbaImage, String> {
        if let Some(hook) = self.on_before_render.as_mut() {
            hook(&mut self.runtime);
        }
        if let Some(hook) = self.on_before_render_context.as_mut() {
            let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
            let has_gpu = self.renderer.is_some();
            let mut render_ctx = crate::BeforeRenderContext::new(&mut self.runtime, has_gpu);
            let dirty = hook(&mut render_ctx);
            if dirty != crate::DirtyFlags::NONE {
                self.runtime.mark(dirty);
            }
        }
        let _ = self.runtime.sync_snapshot_cache_pool();

        let prev_revision = self.runtime.scene_revision();
        let _ = self.runtime.tick_with_clock(dt, dt);
        let mut report = self.runtime.frame(0.0);

        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut renderer) = self.renderer.take() else {
            return Err("offscreen renderer already destroyed".to_string());
        };

        let result = (|| -> Result<(RgbaImage, FrameReport), String> {
            self.sync_theme(&mut renderer);

            let mut needs_rebuild = false;
            needs_rebuild |= self.process_external_texture_ops(
                &mut renderer,
                std::mem::take(&mut report.external_texture_ops),
            );
            needs_rebuild |= self.process_managed_external_texture_ops(
                &mut renderer,
                std::mem::take(&mut report.managed_external_texture_ops),
            );
            needs_rebuild |= self.process_video_surface_ops(
                &mut renderer,
                std::mem::take(&mut report.video_surface_ops),
            );
            needs_rebuild |= crate::process_texture_blurs(
                &mut renderer,
                &mut self.blur_tracker,
                self.runtime.asset_hub_mut(),
                &report.texture_blurs,
            );
            needs_rebuild |= self.sync_custom_viewports(&mut renderer, &report.custom_viewports);
            needs_rebuild |=
                self.process_bc7_ops(&mut renderer, std::mem::take(&mut report.bc7_ops));
            needs_rebuild |= self
                .process_tile_atlas_ops(&mut renderer, std::mem::take(&mut report.tile_atlas_ops));

            if !report.atlas_uploads.is_empty() {
                self.atlases
                    .upload_batch(&renderer.gpu, &report.atlas_uploads)
                    .map_err(|e| e.to_string())?;
            }

            // 若本帧首次为外部纹理/BC7/3D 视口分配了 Bindless 槽位，立即重建一次场景以带上新槽位。
            if needs_rebuild {
                self.runtime.invalidate();
                let follow = self.runtime.frame(0.0);
                if !follow.atlas_uploads.is_empty() {
                    self.atlases
                        .upload_batch(&renderer.gpu, &follow.atlas_uploads)
                        .map_err(|e| e.to_string())?;
                }
                let _ = self.process_external_texture_ops(
                    &mut renderer,
                    follow.external_texture_ops.clone(),
                );
                let _ = self.process_managed_external_texture_ops(
                    &mut renderer,
                    follow.managed_external_texture_ops.clone(),
                );
                let _ =
                    self.process_video_surface_ops(&mut renderer, follow.video_surface_ops.clone());
                let _ = crate::process_texture_blurs(
                    &mut renderer,
                    &mut self.blur_tracker,
                    self.runtime.asset_hub_mut(),
                    &follow.texture_blurs,
                );
                let _ = self.sync_custom_viewports(&mut renderer, &follow.custom_viewports);
                let _ = self.process_bc7_ops(&mut renderer, follow.bc7_ops.clone());
                let _ = self.process_tile_atlas_ops(&mut renderer, follow.tile_atlas_ops.clone());
                report = follow;
            }

            let current_revision = self.runtime.scene_revision();
            let scene_stale = self.uploaded_scene_revision != Some(prev_revision) || needs_rebuild;
            let bumps_gen =
                self.scene_generation == 0 || report.diff.bumps_generation() || scene_stale;
            if bumps_gen {
                self.scene_generation = self.scene_generation.wrapping_add(1).max(1);
            }
            let (actual_w, actual_h) = renderer.size();
            if self.runtime.render_captures().has_pending_gpu_destroy() {
                let _ = renderer.wait_all_in_flight_and_unbind_preview();
                self.runtime.clear_bound_frame_preview_slots();
                let gpu = renderer.shared_gpu();
                let _ = self
                    .runtime
                    .render_captures_mut()
                    .flush_pending_gpu_destroy(&gpu);
            }
            self.runtime.prepare_docked_vram_preview(&mut renderer);
            let _ = self.runtime.prepare_docked_preview_slots(&mut renderer);
            let _ = self.runtime.poll_pending_frame_pixel_history(&mut renderer);
            let _ = self.runtime.poll_pending_frame_export(&mut renderer);
            let _ = self
                .runtime
                .poll_pending_clipboard_screenshot(&mut renderer);
            renderer.set_live_diagnostic_mode(self.runtime.desired_live_diagnostic_mode());
            let effective_scale = self.runtime.context().effective_scale();
            let camera = Camera::ui((actual_w as f32, actual_h as f32), effective_scale);
            let active_theme = self.runtime.context().theme;
            let active_palette = self.runtime.active_palette();
            let backdrops = crate::collect_backdrops_for_theme(
                &report.backdrops,
                effective_scale,
                active_theme,
                &active_palette,
                self.runtime.context().transparency_enabled,
            );
            let canvas_camera = self.runtime.resolved_canvas_gpu_camera();
            let host_primitive_count = self.runtime.host_primitive_count();
            let host_backdrop_count = self.runtime.host_backdrop_count();
            let host_offset = self.runtime.last_host_offset();
            let capture_armed = self.runtime.render_captures().is_armed();
            let capture_custom_viewports = if capture_armed {
                crate::render_capture_store::snapshot_custom_viewports(
                    self.runtime.last_custom_viewports(),
                )
            } else {
                Vec::new()
            };
            let mut appearance = crate::appearance::WindowAppearance::new();
            appearance.set_host_clear_alpha(self.runtime.clear_alpha());
            appearance.set_backdrop_strength(self.runtime.backdrop_strength());
            // 离屏测试宿主统一模拟支持预乘 Alpha 与原生后景能力的合成器（Win11 24H2 基线），
            // 避免 Linux CI 因 `windows_build = None` 将 Mica/Tabbed 回落为不透明清屏。
            let caps = crate::appearance::AppearanceCaps::new(Some(26100), true, true);
            let _ = appearance.set_intent(
                self.runtime.backdrop_intent(),
                caps,
                self.runtime.context().theme,
            );
            self.runtime.sync_renderer_exploded_view(&mut renderer);
            self.runtime
                .sync_renderer_compare_diff_params(&mut renderer);
            let dirty_ranges = if bumps_gen {
                &[][..]
            } else {
                report.diff.ranges()
            };
            let pending_roi_ticket = self.runtime.prepare_post_frame_roi_capture(&mut renderer);
            let (scene_data, render_captures) = self.runtime.scene_and_render_captures_mut();
            let scene = crate::scene_upload_with_canvas_camera(
                scene_data,
                &backdrops,
                camera,
                canvas_camera,
                self.scene_generation,
                dirty_ranges,
                report.aux_changed || bumps_gen,
            );

            crate::sync_scene_inspector_params(&mut renderer, scene_data);
            renderer.set_clear_alpha(appearance.applied_clear_alpha());
            renderer.set_capture_epoch(render_captures.epoch());
            let now = std::time::Instant::now();
            if let Some(plan) = render_captures.begin_capturing(now) {
                let clamped_prims = host_primitive_count.min(scene.primitives.len());
                let clamped_backdrops = host_backdrop_count.min(scene.backdrops.len());
                let has_overlays = clamped_prims < scene.primitives.len()
                    || clamped_backdrops < scene.backdrops.len();
                let capture_node_spans = crate::render_capture_store::snapshot_node_spans(
                    &scene_data.node_spans,
                    clamped_prims,
                );
                let capture_res: Result<Option<unbound_gpu::capture::FrameCaptureResult>, String> =
                    if !plan.include_devtools && has_overlays {
                        (|| {
                            let host_scene = unbound_gpu::SceneUpload {
                                primitives: &scene.primitives[..clamped_prims],
                                transforms: scene.transforms,
                                clips: scene.clips,
                                payloads: scene.payloads,
                                generation: scene.generation.wrapping_add(0x4000_0000_0000_0000),
                                camera: scene.camera,
                                key_prefix: scene.key_prefix,
                                dirty_ranges: &[],
                                aux_changed: true,
                                backdrops: &scene.backdrops[..clamped_backdrops],
                                canvas_camera: scene.canvas_camera,
                                canvas_primitive_count: scene
                                    .canvas_primitive_count
                                    .min(u32::try_from(clamped_prims).unwrap_or(u32::MAX)),
                            };
                            renderer
                                .arm_one_shot_capture(plan.mode)
                                .map_err(|e| e.to_string())?;
                            renderer.render(&host_scene).map_err(|e| e.to_string())?;
                            let captured = renderer
                                .read_last_capture_blocking()
                                .map_err(|e| e.to_string())?;
                            let present_scene = unbound_gpu::SceneUpload {
                                dirty_ranges: &[],
                                aux_changed: true,
                                ..scene
                            };
                            renderer.render(&present_scene).map_err(|e| e.to_string())?;
                            Ok(captured)
                        })()
                    } else {
                        (|| {
                            renderer
                                .arm_one_shot_capture(plan.mode)
                                .map_err(|e| e.to_string())?;
                            renderer.render(&scene).map_err(|e| e.to_string())?;
                            renderer
                                .read_last_capture_blocking()
                                .map_err(|e| e.to_string())
                        })()
                    };
                match capture_res {
                    Ok(Some(captured)) => {
                        let _ = render_captures.finish_capturing_immediately_with_metadata(
                            captured,
                            clamped_prims,
                            [host_offset.x, host_offset.y],
                            capture_node_spans,
                            capture_custom_viewports,
                            now,
                            None,
                        );
                    }
                    Ok(None) => {
                        let _ = render_captures.abort_in_flight(
                            crate::render_capture_store::RenderCaptureError::Io {
                                detail: "offscreen render capture produced no frame".to_owned(),
                            },
                        );
                    }
                    Err(err) => {
                        let _ = render_captures.abort_in_flight(
                            crate::render_capture_store::RenderCaptureError::Io {
                                detail: err.clone(),
                            },
                        );
                        return Err(err);
                    }
                }
            } else if self.partial_redraw_enabled {
                let frame_damage = if bumps_gen { None } else { report.damage_rect };
                renderer
                    .render_with_damage(&scene, frame_damage)
                    .map_err(|e| e.to_string())?;
            } else {
                renderer.render(&scene).map_err(|e| e.to_string())?;
            }
            // 渲染提交已完成待上传批次录制与阶梯扩容，同步实际页尺寸回 IconAtlas。
            self.runtime.sync_icon_atlas_page_sizes(&self.atlases);
            if let Some(ticket) = pending_roi_ticket
                && let Some(roi_result) = renderer.take_post_frame_roi_capture()
            {
                let _ =
                    self.runtime
                        .finish_post_frame_roi_capture(ticket, roi_result, &mut renderer);
            }
            self.last_gpu_render_damage = renderer.last_frame_render_damage();
            self.last_gpu_full_redraw_reason = renderer.last_frame_full_redraw_reason();
            let swapchain_meta = unbound_gpu::vram_inventory::SwapchainVramMeta {
                width: actual_w,
                height: actual_h,
                image_count: 1,
                format: unbound_gpu::vk::Format::B8G8R8A8_SRGB,
                estimated_bytes: u64::from(actual_w) * u64::from(actual_h) * 4,
            };
            let _ = self
                .runtime
                .sync_vram_inspector(&mut renderer, swapchain_meta);
            self.uploaded_scene_revision = Some(current_revision);
            let bgra = renderer.read_pixels().map_err(|e| e.to_string())?;
            let image = RgbaImage::from_bgra8(actual_w, actual_h, bgra);
            Ok((image, report))
        })();

        self.renderer = Some(renderer);
        let (image, final_report) = result?;
        self.last_frame = Some(image.clone());
        self.last_report = Some(final_report);
        Ok(image)
    }

    fn sync_theme(&mut self, renderer: &mut Renderer) {
        let (key, sys_accent, transition_cfg) = {
            let ctx = self.runtime.context();
            let sys_accent = ctx.resolved_system_accent();
            (
                make_theme_snapshot_key(ctx.theme, ctx.preset, ctx.accent, sys_accent),
                sys_accent,
                ctx.theme_transition,
            )
        };
        let now_secs = self.theme_driver.elapsed_secs();
        let outcome = self.theme_driver.sync_preset_at(
            key,
            sys_accent,
            transition_cfg,
            now_secs,
            now_secs,
            unbound_anim::MotionPolicy::reduced(),
        );
        if outcome.lut_updated {
            let _ = self.theme_driver.upload_luts_to_renderer(renderer);
        }
        self.runtime.context_mut().theme_transition_remaining_secs = outcome.remaining_secs;
    }

    fn process_external_texture_ops(
        &mut self,
        renderer: &mut Renderer,
        ops: Vec<ExternalTextureOp>,
    ) -> bool {
        let mut needs_rebuild = false;
        for op in ops {
            match op {
                ExternalTextureOp::Upload {
                    handle,
                    width,
                    height,
                    srgb,
                    filter,
                    address_mode,
                    rgba,
                } => {
                    let desc = ManagedExternalTextureDesc::new(width, height, srgb)
                        .with_filter(filter)
                        .with_address_mode(address_mode);
                    match renderer.upload_external_rgba8(desc, &rgba) {
                        Ok(slot) => {
                            self.external_gpu_slots
                                .insert(handle, (slot, width, height, srgb, filter, address_mode));
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_rebuild = true;
                        }
                        Err(error) => {
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            needs_rebuild = true;
                        }
                    }
                }
                ExternalTextureOp::Update {
                    handle,
                    width,
                    height,
                    rgba,
                } => {
                    let Some((slot, cur_w, cur_h, srgb, filter, address_mode)) =
                        self.external_gpu_slots.get(&handle).copied()
                    else {
                        continue;
                    };
                    if cur_w == width && cur_h == height {
                        if let Err(error) = renderer.update_external_rgba8(slot, &rgba) {
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                        }
                        needs_rebuild = true;
                    } else {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.destroy_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        let _ = renderer.destroy_external_texture(slot);
                        self.external_gpu_slots.remove(&handle);
                        let desc = ManagedExternalTextureDesc::new(width, height, srgb)
                            .with_filter(filter)
                            .with_address_mode(address_mode);
                        match renderer.upload_external_rgba8(desc, &rgba) {
                            Ok(new_slot) => {
                                self.external_gpu_slots.insert(
                                    handle,
                                    (new_slot, width, height, srgb, filter, address_mode),
                                );
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(new_slot));
                            }
                            Err(error) => {
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                            }
                        }
                        needs_rebuild = true;
                    }
                }
                ExternalTextureOp::SetSampler {
                    handle,
                    filter,
                    address_mode,
                } => {
                    if let Some(entry) = self.external_gpu_slots.get_mut(&handle) {
                        let slot = entry.0;
                        if renderer
                            .set_external_texture_sampler(slot, filter, address_mode)
                            .is_ok()
                        {
                            entry.4 = filter;
                            entry.5 = address_mode;
                            needs_rebuild = true;
                        }
                    }
                }
                ExternalTextureOp::Release { handle } => {
                    if let Some((slot, _, _, _, _, _)) = self.external_gpu_slots.remove(&handle) {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.destroy_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        let _ = renderer.destroy_external_texture(slot);
                    }
                }
            }
        }
        needs_rebuild
    }

    fn process_managed_external_texture_ops(
        &mut self,
        renderer: &mut Renderer,
        ops: Vec<ManagedExternalTextureOp>,
    ) -> bool {
        use ash::vk::Handle as _;

        let mut needs_rebuild = false;
        for op in ops {
            match op {
                ManagedExternalTextureOp::Upload { handle, desc, data } => {
                    match renderer.upload_external_texture(desc, &data) {
                        Ok(slot) => {
                            self.external_gpu_slots.insert(
                                handle,
                                (
                                    slot,
                                    desc.width,
                                    desc.height,
                                    desc.srgb,
                                    desc.filter,
                                    desc.address_mode,
                                ),
                            );
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_rebuild = true;
                        }
                        Err(error) => {
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            needs_rebuild = true;
                        }
                    }
                }
                ManagedExternalTextureOp::Update { handle, desc, data } => {
                    let Some((slot, _, _, _, _, _)) = self.external_gpu_slots.get(&handle).copied()
                    else {
                        continue;
                    };
                    let same_layout =
                        renderer
                            .managed_external_texture_desc(slot)
                            .is_some_and(|cur| {
                                cur.width == desc.width
                                    && cur.height == desc.height
                                    && cur.format == desc.format
                                    && cur.mip_levels == desc.mip_levels
                            });
                    if same_layout {
                        if let Err(error) = renderer.update_external_texture(slot, &data) {
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                        }
                        needs_rebuild = true;
                    } else {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.release_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        let _ = renderer.release_external_texture(slot);
                        self.external_gpu_slots.remove(&handle);
                        match renderer.upload_external_texture(desc, &data) {
                            Ok(new_slot) => {
                                self.external_gpu_slots.insert(
                                    handle,
                                    (
                                        new_slot,
                                        desc.width,
                                        desc.height,
                                        desc.srgb,
                                        desc.filter,
                                        desc.address_mode,
                                    ),
                                );
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(new_slot));
                            }
                            Err(error) => {
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                            }
                        }
                        needs_rebuild = true;
                    }
                }
                ManagedExternalTextureOp::ImportWin32 { handle, desc } => {
                    match renderer.import_external_image_win32(desc) {
                        Ok(imported) => {
                            let slot = imported.bindless_slot;
                            self.external_gpu_slots.insert(
                                handle,
                                (
                                    slot,
                                    desc.width,
                                    desc.height,
                                    false,
                                    unbound_gpu::ExternalTextureFilter::Linear,
                                    unbound_gpu::TextureAddressMode::ClampToEdge,
                                ),
                            );
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_rebuild = true;
                        }
                        Err(error) => {
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            needs_rebuild = true;
                        }
                    }
                }
                ManagedExternalTextureOp::RegisterView {
                    handle,
                    raw_image_view,
                    raw_sampler,
                    width,
                    height,
                } => {
                    if raw_image_view == 0 || raw_sampler == 0 {
                        self.runtime.asset_hub_mut().commit_external_texture_slot(
                            handle,
                            Err("null Vulkan image view or sampler handle".to_string()),
                        );
                        needs_rebuild = true;
                        continue;
                    }
                    let view = ash::vk::ImageView::from_raw(raw_image_view);
                    let sampler = ash::vk::Sampler::from_raw(raw_sampler);
                    match renderer.register_external_texture(view, sampler) {
                        Ok(slot) => {
                            self.external_gpu_slots.insert(
                                handle,
                                (
                                    slot,
                                    width,
                                    height,
                                    false,
                                    unbound_gpu::ExternalTextureFilter::Linear,
                                    unbound_gpu::TextureAddressMode::ClampToEdge,
                                ),
                            );
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_rebuild = true;
                        }
                        Err(error) => {
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            needs_rebuild = true;
                        }
                    }
                }
                ManagedExternalTextureOp::BindSnapshot {
                    handle,
                    snapshot_id,
                    width,
                    height,
                    in_place,
                } => {
                    let Some(snapshot) = self
                        .runtime
                        .asset_hub_mut()
                        .take_pending_snapshot(snapshot_id)
                    else {
                        self.runtime.asset_hub_mut().commit_external_texture_slot(
                            handle,
                            Err("missing pending shared snapshot texture".to_string()),
                        );
                        needs_rebuild = true;
                        continue;
                    };
                    if in_place && let Some(entry) = self.external_gpu_slots.get_mut(&handle) {
                        let slot = entry.0;
                        match renderer.rebind_external_texture(
                            slot,
                            snapshot.view(),
                            snapshot.sampler(),
                        ) {
                            Ok(()) => {
                                entry.1 = width;
                                entry.2 = height;
                                if let Some(old_snap) =
                                    self.bound_snapshots.insert(handle, snapshot)
                                {
                                    crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(
                            renderer, old_snap,
                        );
                                }
                                for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                                    let _ = renderer.release_external_texture(blur_slot);
                                }
                                self.runtime
                                    .asset_hub_mut()
                                    .clear_blurred_texture_slots_for_source(slot);
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(slot));
                            }
                            Err(error) => {
                                crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(renderer, snapshot);
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                                needs_rebuild = true;
                            }
                        }
                    } else {
                        match renderer
                            .register_external_texture(snapshot.view(), snapshot.sampler())
                        {
                            Ok(slot) => {
                                self.external_gpu_slots.insert(
                                    handle,
                                    (
                                        slot,
                                        width,
                                        height,
                                        false,
                                        unbound_gpu::ExternalTextureFilter::Linear,
                                        unbound_gpu::TextureAddressMode::ClampToEdge,
                                    ),
                                );
                                if let Some(old_snap) =
                                    self.bound_snapshots.insert(handle, snapshot)
                                {
                                    crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(
                            renderer, old_snap,
                        );
                                }
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(slot));
                                needs_rebuild = true;
                            }
                            Err(error) => {
                                crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(renderer, snapshot);
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                                needs_rebuild = true;
                            }
                        }
                    }
                }
                ManagedExternalTextureOp::Release { handle } => {
                    if let Some(old_snap) = self.bound_snapshots.remove(&handle) {
                        crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(
                            renderer, old_snap,
                        );
                    }
                    if let Some((slot, _, _, _, _, _)) = self.external_gpu_slots.remove(&handle) {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.release_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        let _ = renderer.release_external_texture(slot);
                    }
                }
            }
        }
        needs_rebuild
    }

    fn process_video_surface_ops(
        &mut self,
        renderer: &mut Renderer,
        ops: Vec<VideoSurfaceOp>,
    ) -> bool {
        let mut needs_rebuild = false;
        for op in ops {
            match op {
                VideoSurfaceOp::UploadFrame {
                    handle,
                    frame,
                    target_slot,
                } => match renderer.upload_video_frame(target_slot, &frame) {
                    Ok(result) => {
                        let old_slot = self.runtime.asset_hub_mut().commit_video_surface_slot(
                            handle,
                            result.slot,
                            frame.width,
                            frame.height,
                            frame.format,
                            result.vram_bytes,
                        );
                        if let Some(stale_slot) = old_slot {
                            for blur_slot in self.blur_tracker.remove_all_for_source(stale_slot) {
                                let _ = renderer.destroy_external_texture(blur_slot);
                            }
                            self.runtime
                                .asset_hub_mut()
                                .clear_blurred_texture_slots_for_source(stale_slot);
                            let _ = renderer.destroy_video_surface(stale_slot);
                        }
                        if target_slot != Some(result.slot) {
                            needs_rebuild = true;
                        }
                    }
                    Err(_) => {
                        if let Some(stale_slot) = self
                            .runtime
                            .asset_hub_mut()
                            .mark_video_surface_upload_failed(
                                handle,
                                frame.width,
                                frame.height,
                                frame.format,
                            )
                        {
                            for blur_slot in self.blur_tracker.remove_all_for_source(stale_slot) {
                                let _ = renderer.destroy_external_texture(blur_slot);
                            }
                            self.runtime
                                .asset_hub_mut()
                                .clear_blurred_texture_slots_for_source(stale_slot);
                            let _ = renderer.destroy_video_surface(stale_slot);
                        }
                        needs_rebuild = true;
                    }
                },
                VideoSurfaceOp::Evict { slot, .. } => {
                    for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                        let _ = renderer.destroy_external_texture(blur_slot);
                    }
                    self.runtime
                        .asset_hub_mut()
                        .clear_blurred_texture_slots_for_source(slot);
                    let _ = renderer.destroy_video_surface(slot);
                    needs_rebuild = true;
                }
                VideoSurfaceOp::Release { slot, .. } => {
                    if let Some(slot) = slot {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.destroy_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        let _ = renderer.destroy_video_surface(slot);
                    }
                }
            }
        }
        needs_rebuild
    }

    fn sync_custom_viewports(
        &mut self,
        renderer: &mut Renderer,
        entries: &[CustomViewportFrameEntry],
    ) -> bool {
        let (_device_lost, mut slot_changed) = crate::window_host_core::apply_viewport_pass_ops(
            &mut self.runtime,
            renderer,
            &mut self.viewport_pass_factories,
        );
        let mut active_ids = FxHashSet::default();
        for entry in entries {
            active_ids.insert(entry.viewport_id);
            let _ = renderer.sync_viewport_layout(
                entry.viewport_id,
                entry.logical_rect,
                entry.render_scale,
                entry.physical_size,
            );
            let committed = renderer.viewport_bindless_slot(entry.viewport_id);
            if self.runtime.viewport_slot(entry.viewport_id) != committed {
                slot_changed = true;
            }
            self.runtime
                .commit_viewport_slot(entry.viewport_id, committed);
        }
        for id in renderer.viewport_ids() {
            if !active_ids.contains(&id) {
                let _ = renderer.sync_viewport_layout(id, Rect::ZERO, 1.0, None);
            }
        }
        let dispatches = renderer.take_viewport_pass_dispatches();
        if dispatches > 0 {
            self.runtime.record_viewport_pass_dispatches(dispatches);
        }
        slot_changed
    }

    fn process_bc7_ops(&mut self, renderer: &mut Renderer, ops: Vec<Bc7GpuOp>) -> bool {
        if ops.is_empty() {
            return false;
        }
        let supports_bc7 = renderer.compressed_texture_capabilities().supports_bc7;
        let mut needs_rebuild = false;
        let mut dirty_fallback_pages: FxHashSet<AtlasPageId> = FxHashSet::default();

        for op in ops {
            match op {
                Bc7GpuOp::CreateAtlasPage { page_id } => {
                    if supports_bc7 {
                        match renderer.create_bc7_atlas_page(page_id.0) {
                            Ok(slot) => {
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Ok(slot));
                                needs_rebuild = true;
                            }
                            Err(error) => {
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Err(format!("{error:?}")));
                                needs_rebuild = true;
                            }
                        }
                    } else {
                        let page_bytes =
                            (BC7_ATLAS_PAGE_SIZE as usize) * (BC7_ATLAS_PAGE_SIZE as usize) * 4;
                        let canvas = vec![0u8; page_bytes];
                        let desc = ManagedExternalTextureDesc::new(
                            BC7_ATLAS_PAGE_SIZE,
                            BC7_ATLAS_PAGE_SIZE,
                            false,
                        );
                        match renderer.upload_external_rgba8(desc, &canvas) {
                            Ok(slot) => {
                                self.bc7_fallback_pages.insert(page_id, (slot, canvas));
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Ok(slot));
                                needs_rebuild = true;
                            }
                            Err(error) => {
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Err(format!("{error:?}")));
                                needs_rebuild = true;
                            }
                        }
                    }
                }
                Bc7GpuOp::UploadAtlasRegion {
                    page_id,
                    x,
                    y,
                    width,
                    height,
                    bytes,
                } => {
                    if supports_bc7 {
                        if renderer
                            .stage_bc7_atlas_subregion(page_id.0, x, y, width, height, &bytes)
                            .is_ok()
                        {
                            needs_rebuild = true;
                        }
                    } else if let Some((_, canvas)) = self.bc7_fallback_pages.get_mut(&page_id) {
                        if let Ok(payload) =
                            CompressedTexturePayload::bc7_unorm(width, height, bytes)
                        {
                            let rgba = decode_bc7_to_rgba8_fallback(&payload);
                            let page_stride = (BC7_ATLAS_PAGE_SIZE as usize) * 4;
                            let row_bytes = (width as usize) * 4;
                            for row in 0..(height as usize) {
                                let dst = ((y as usize) + row) * page_stride + (x as usize) * 4;
                                let src = row * row_bytes;
                                if dst + row_bytes <= canvas.len() && src + row_bytes <= rgba.len()
                                {
                                    canvas[dst..dst + row_bytes]
                                        .copy_from_slice(&rgba[src..src + row_bytes]);
                                }
                            }
                            dirty_fallback_pages.insert(page_id);
                            needs_rebuild = true;
                        }
                    }
                }
                Bc7GpuOp::UploadStandalone {
                    asset_id,
                    width,
                    height,
                    bytes,
                } => {
                    if supports_bc7 {
                        match renderer.upload_external_bc7(width, height, &bytes) {
                            Ok(slot) => {
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_standalone_slot(asset_id, Ok(slot));
                                needs_rebuild = true;
                            }
                            Err(error) => {
                                self.runtime.asset_hub_mut().commit_bc7_standalone_slot(
                                    asset_id,
                                    Err(format!("{error:?}")),
                                );
                                needs_rebuild = true;
                            }
                        }
                    } else if let Ok(payload) =
                        CompressedTexturePayload::bc7_unorm(width, height, bytes)
                    {
                        let rgba = decode_bc7_to_rgba8_fallback(&payload);
                        let desc = ManagedExternalTextureDesc::new(width, height, false);
                        match renderer.upload_external_rgba8(desc, &rgba) {
                            Ok(slot) => {
                                self.bc7_fallback_standalone.insert(asset_id, slot);
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_standalone_slot(asset_id, Ok(slot));
                                needs_rebuild = true;
                            }
                            Err(error) => {
                                self.runtime.asset_hub_mut().commit_bc7_standalone_slot(
                                    asset_id,
                                    Err(format!("{error:?}")),
                                );
                                needs_rebuild = true;
                            }
                        }
                    }
                }
                Bc7GpuOp::DestroyAtlasPage { page_id } => {
                    if supports_bc7 {
                        let _ = renderer.destroy_bc7_atlas_page(page_id.0);
                    } else if let Some((slot, _)) = self.bc7_fallback_pages.remove(&page_id) {
                        let _ = renderer.destroy_external_texture(slot);
                    }
                    needs_rebuild = true;
                }
                Bc7GpuOp::DestroyStandalone { asset_id, slot } => {
                    if supports_bc7 {
                        let _ = renderer.destroy_external_bc7(slot);
                    } else if let Some(fb_slot) = self.bc7_fallback_standalone.remove(&asset_id) {
                        let _ = renderer.destroy_external_texture(fb_slot);
                    }
                    needs_rebuild = true;
                }
            }
        }

        for page_id in dirty_fallback_pages {
            if let Some((slot, canvas)) = self.bc7_fallback_pages.get(&page_id) {
                let _ = renderer.update_external_rgba8(*slot, canvas);
            }
        }
        needs_rebuild
    }

    fn process_tile_atlas_ops(&mut self, renderer: &mut Renderer, ops: Vec<TileAtlasOp>) -> bool {
        if ops.is_empty() {
            return false;
        }
        let mut needs_rebuild = false;
        for op in ops {
            match op {
                TileAtlasOp::CreatePage {
                    page_id,
                    layout,
                    srgb,
                    enable_storage,
                } => match renderer.create_tile_atlas_page_with_storage(
                    page_id,
                    layout,
                    srgb,
                    enable_storage,
                ) {
                    Ok(slot) => {
                        let allocation_bytes = renderer.tile_atlas_page_allocation_bytes(page_id);
                        self.runtime
                            .asset_hub_mut()
                            .commit_tile_atlas_page_slot_with_allocation(
                                page_id,
                                Ok(slot),
                                allocation_bytes,
                            );
                        needs_rebuild = true;
                    }
                    Err(error) => {
                        self.runtime
                            .asset_hub_mut()
                            .commit_tile_atlas_page_slot_with_allocation(
                                page_id,
                                Err(format!("{error:?}")),
                                None,
                            );
                        needs_rebuild = true;
                    }
                },
                TileAtlasOp::UploadCell {
                    page_id,
                    cell_index,
                    x,
                    y,
                    width,
                    height,
                    rgba,
                } => {
                    if renderer
                        .stage_tile_atlas_cell(page_id, cell_index, x, y, width, height, rgba)
                        .is_ok()
                    {
                        needs_rebuild = true;
                    }
                }
                TileAtlasOp::BlitCellFromExternal {
                    page_id,
                    cell_index,
                    content_width,
                    content_height,
                    source,
                } => {
                    if renderer
                        .stage_tile_atlas_cell_blit_from_external_with_content_size(
                            page_id,
                            cell_index,
                            content_width,
                            content_height,
                            source,
                        )
                        .is_ok()
                    {
                        needs_rebuild = true;
                    }
                }
                TileAtlasOp::EvictExternalHeaps { keys } => {
                    let _ = renderer.evict_external_heaps(&keys);
                }
                TileAtlasOp::DestroyPage { page_id } => {
                    let _ = renderer.destroy_tile_atlas_page(page_id);
                    needs_rebuild = true;
                }
            }
        }
        needs_rebuild
    }

    fn dump_failure_png(&self, image: &RgbaImage, suffix: &str) -> Option<PathBuf> {
        let dir = self.failure_dump_dir.as_ref()?;
        let safe_name: String = suffix
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = dir.join(format!("{safe_name}.png"));
        if image.save_png(&path).is_ok() {
            Some(path)
        } else {
            None
        }
    }

    /// 断言最近一帧在指定矩形区域内不是纯色/空白；失败时按配置自动保存 PNG。
    pub fn assert_region_not_uniform(&self, rect: Rect, label: &str) {
        let frame = self
            .last_frame
            .as_ref()
            .expect("no rendered frame available; call render_frame first");
        if frame.region_is_uniform(rect) {
            let sample = frame
                .clamp_rect(rect)
                .map(|(x0, y0, _, _)| frame.pixel(x0, y0));
            let dump = self.dump_failure_png(frame, &format!("{label}_uniform"));
            panic!(
                "offscreen region {rect:?} is uniform ({label}); sample={sample:?}; dump={dump:?}"
            );
        }
    }

    /// 断言最近一帧相对参考帧 `prev` 在指定区域内发生了足够比例的像素变化；失败时自动保存对比 PNG。
    pub fn assert_region_changed(
        &self,
        prev: &RgbaImage,
        rect: Rect,
        min_changed_ratio: f64,
        label: &str,
    ) {
        let frame = self
            .last_frame
            .as_ref()
            .expect("no rendered frame available; call render_frame first");
        let ratio = frame.diff_region_ratio(prev, rect, 2);
        if ratio < min_changed_ratio {
            let before_dump = self.dump_failure_png(prev, &format!("{label}_before"));
            let after_dump = self.dump_failure_png(frame, &format!("{label}_after"));
            panic!(
                "offscreen region {rect:?} changed ratio {ratio:.4} < {min_changed_ratio:.4} ({label}); before={before_dump:?}, after={after_dump:?}"
            );
        }
    }

    /// 断言最近一帧中指定像素坐标接近预期 RGBA8 颜色。
    pub fn assert_pixel_near(&self, x: u32, y: u32, expected: [u8; 4], tolerance: u8, label: &str) {
        let frame = self
            .last_frame
            .as_ref()
            .expect("no rendered frame available; call render_frame first");
        let actual = frame.pixel(x, y);
        let max_d = actual[0]
            .abs_diff(expected[0])
            .max(actual[1].abs_diff(expected[1]))
            .max(actual[2].abs_diff(expected[2]))
            .max(actual[3].abs_diff(expected[3]));
        if max_d > tolerance {
            let dump = self.dump_failure_png(frame, &format!("{label}_pixel"));
            panic!(
                "pixel ({x}, {y}) = {actual:?}, expected {expected:?} +- {tolerance} ({label}); dump={dump:?}"
            );
        }
    }
}

impl<A: Application> InteractionDriver for OffscreenTestHarness<A> {
    fn click_button(&mut self, pos: Vec2, button: PointerButton) -> DirtyFlags {
        self.runtime.click_button(pos, button)
    }

    fn drag_button(
        &mut self,
        from: Vec2,
        to: Vec2,
        button: PointerButton,
        steps: usize,
    ) -> DirtyFlags {
        self.runtime.drag_button(from, to, button, steps)
    }

    fn wheel(&mut self, pos: Vec2, delta: Vec2) -> DirtyFlags {
        self.runtime.wheel(pos, delta)
    }

    fn key_tap(&mut self, key: AppKey, modifiers: Modifiers) -> DirtyFlags {
        self.runtime.key_tap(key, modifiers)
    }

    fn text_input(&mut self, text: impl Into<String>) -> DirtyFlags {
        self.runtime.text_input(text)
    }

    fn resize(&mut self, size: Vec2) -> DirtyFlags {
        let w = size.x.max(1.0).round() as u32;
        let h = size.y.max(1.0).round() as u32;
        let dirty = self.runtime.resize(size);
        self.uploaded_scene_revision = None;
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(renderer) = self.renderer.as_mut() {
            let _ = renderer.resize(w, h);
        }
        dirty
    }

    fn file_hover_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.runtime.file_hover_at(paths, pos, modifiers)
    }

    fn file_drop_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.runtime.file_drop_at(paths, pos, modifiers)
    }

    fn step_frames(&mut self, count: usize, dt: f32) {
        for _ in 0..count {
            let _ = self.render_frame(dt);
        }
    }
}

impl<A: Application> Drop for OffscreenTestHarness<A> {
    fn drop(&mut self) {
        if let Some(mut renderer) = self.renderer.take() {
            let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
            let _ = renderer.wait_all_in_flight_and_unbind_preview();
            self.runtime.clear_bound_frame_preview_slots();
            let gpu = renderer.shared_gpu();
            let _ = self
                .runtime
                .render_captures_mut()
                .on_window_closed(Some(&gpu));
            for (_, snap) in self.bound_snapshots.drain() {
                crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(
                    &mut renderer,
                    snap,
                );
            }
            renderer.destroy();
        } else {
            self.runtime.clear_bound_frame_preview_slots();
            let _ = self.runtime.render_captures_mut().on_window_closed(None);
        }
    }
}

/// 供多窗虚拟桌面宿主复用的单窗离屏 Vulkan 渲染表面。
///
/// 复用进程级共享无头 [`Gpu`]，为每个活跃窗口维护独立的 [`Renderer`] 与 [`AtlasSet`]，
/// 绝不创建 OS 窗口或交换链。
pub(crate) struct OffscreenSurface {
    renderer: Option<Renderer>,
    atlases: Arc<AtlasSet>,
    theme_driver: ThemeTransitionDriver,
    scene_generation: u64,
    uploaded_scene_revision: Option<u64>,
}

impl OffscreenSurface {
    /// 基于共享无头 Vulkan 设备为指定像素尺寸与运行时创建独立离屏表面。
    pub(crate) fn try_new<A: Application>(
        width: u32,
        height: u32,
        runtime: &mut AppRuntime<A>,
    ) -> Result<Self, OffscreenInitError> {
        let w = width.max(1);
        let h = height.max(1);
        let gpu = shared_offscreen_gpu()?;
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

        let mut renderer = Renderer::new_shared(Arc::clone(&gpu), w, h)
            .map_err(|e| OffscreenInitError::RendererInit(e.to_string()))?;
        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(e) => {
                let msg = e.to_string();
                renderer.destroy();
                return Err(OffscreenInitError::RendererInit(msg));
            }
        };
        if let Err(err) = renderer.install_atlases(Arc::clone(&atlases)) {
            renderer.destroy();
            return Err(OffscreenInitError::RendererInit(err.to_string()));
        }

        let video_tier = renderer.video_upload_capabilities().active_tier;
        runtime.asset_hub_mut().set_video_upload_tier(video_tier);
        let bc7_caps = renderer.compressed_texture_capabilities();
        runtime.asset_hub_mut().set_bc7_capabilities(bc7_caps);
        runtime.asset_hub_mut().set_bc7_gpu_backed(true);
        runtime.asset_hub_mut().set_tile_atlas_gpu_backed(true);
        runtime
            .asset_hub_mut()
            .set_gpu_device_luid(renderer.device_luid().map(|luid| luid.bytes));
        runtime.invalidate();

        let ctx = runtime.context();
        let theme_driver = ThemeTransitionDriver::new(
            ThemeSet::for_product_with_system_accent(
                ctx.preset,
                ctx.accent,
                ctx.resolved_system_accent(),
            ),
            ctx.theme,
        );

        Ok(Self {
            renderer: Some(renderer),
            atlases,
            theme_driver,
            scene_generation: 0,
            uploaded_scene_revision: None,
        })
    }

    /// 调整离屏渲染目标像素尺寸（仅在尺寸变化时触发重建）。
    pub(crate) fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        let w = width.max(1);
        let h = height.max(1);
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| "offscreen surface already destroyed".to_string())?;
        if renderer.size() != (w, h) {
            self.uploaded_scene_revision = None;
            renderer.resize(w, h).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// 渲染当前窗口场景并回读 RGBA8 图像（不推进时钟，绝不抹掉手势瞬态预览）。
    pub(crate) fn render_runtime<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
    ) -> Result<RgbaImage, String> {
        let report = runtime.frame(0.0);
        let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut renderer) = self.renderer.take() else {
            return Err("offscreen surface already destroyed".to_string());
        };

        let result = (|| -> Result<RgbaImage, String> {
            let (key, sys_accent, transition_cfg) = {
                let ctx = runtime.context();
                let sys_accent = ctx.resolved_system_accent();
                (
                    make_theme_snapshot_key(ctx.theme, ctx.preset, ctx.accent, sys_accent),
                    sys_accent,
                    ctx.theme_transition,
                )
            };
            let now_secs = self.theme_driver.elapsed_secs();
            let outcome = self.theme_driver.sync_preset_at(
                key,
                sys_accent,
                transition_cfg,
                now_secs,
                now_secs,
                unbound_anim::MotionPolicy::reduced(),
            );
            if outcome.lut_updated {
                let _ = self.theme_driver.upload_luts_to_renderer(&mut renderer);
            }
            runtime.context_mut().theme_transition_remaining_secs = outcome.remaining_secs;

            if !report.atlas_uploads.is_empty() {
                self.atlases
                    .upload_batch(&renderer.gpu, &report.atlas_uploads)
                    .map_err(|e| e.to_string())?;
            }

            let current_revision = runtime.scene_revision();
            let scene_stale = self.uploaded_scene_revision != Some(current_revision);
            if self.scene_generation == 0 || report.diff.bumps_generation() || scene_stale {
                self.scene_generation = self.scene_generation.wrapping_add(1).max(1);
            }
            let (actual_w, actual_h) = renderer.size();
            let effective_scale = runtime.context().effective_scale();
            let camera = Camera::ui((actual_w as f32, actual_h as f32), effective_scale);
            let active_theme = runtime.context().theme;
            let active_palette = runtime.active_palette();
            let backdrops = crate::collect_backdrops_for_theme(
                &report.backdrops,
                effective_scale,
                active_theme,
                &active_palette,
                runtime.context().transparency_enabled,
            );
            let canvas_camera = runtime.resolved_canvas_gpu_camera();
            let scene_data = runtime.scene();
            let scene = crate::scene_upload_with_canvas_camera(
                scene_data,
                &backdrops,
                camera,
                canvas_camera,
                self.scene_generation,
                report.diff.ranges(),
                report.aux_changed || scene_stale,
            );

            let mut appearance = crate::appearance::WindowAppearance::new();
            appearance.set_host_clear_alpha(runtime.clear_alpha());
            appearance.set_backdrop_strength(runtime.backdrop_strength());
            // 同 `OffscreenTestHarness::render_frame`：统一按预乘 Alpha 合成器基线建模。
            let caps = crate::appearance::AppearanceCaps::new(Some(26100), true, true);
            let _ = appearance.set_intent(runtime.backdrop_intent(), caps, runtime.context().theme);
            crate::sync_scene_inspector_params(&mut renderer, scene_data);
            runtime.sync_renderer_compare_diff_params(&mut renderer);
            runtime.sync_renderer_exploded_view(&mut renderer);
            renderer.set_clear_alpha(appearance.applied_clear_alpha());
            renderer.render(&scene).map_err(|e| e.to_string())?;
            // 渲染提交已完成待上传批次录制与阶梯扩容，同步实际页尺寸回 IconAtlas。
            runtime.sync_icon_atlas_page_sizes(&self.atlases);
            self.uploaded_scene_revision = Some(current_revision);
            let bgra = renderer.read_pixels().map_err(|e| e.to_string())?;
            Ok(RgbaImage::from_bgra8(actual_w, actual_h, bgra))
        })();

        self.renderer = Some(renderer);
        result
    }
}

impl Drop for OffscreenSurface {
    fn drop(&mut self) {
        if let Some(renderer) = self.renderer.take() {
            let _guard = GPU_SUBMIT_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
            renderer.destroy();
        }
    }
}
