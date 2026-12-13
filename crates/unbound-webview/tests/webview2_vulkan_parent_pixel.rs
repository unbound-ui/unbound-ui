//! Windows 真机 Vulkan 父窗 + DWM 玻璃帧与 WebView2 离屏像素回归测试。
//!
//! 仅依赖 `unbound-platform`、`unbound-gpu` 与 `unbound-webview`（严守不反向依赖 `unbound-app` 约束）：
//! 1. 通过 `unbound-platform` 创建启用 `DwmExtendFrameIntoClientArea(-1,-1,-1,-1)` 的真实无边框 Win32 顶层父窗；
//! 2. 通过 `unbound-gpu` 在该父窗上创建真实 Vulkan `Surface::new_win32` 与 `Swapchain` 并持续 Present 帧；
//! 3. 将父窗 `HWND` 经 `WebView2HostConfig::with_hwnds(parent_hwnd, None)` 传入宿主，验证 `EmbeddedTexture`
//!    模式稳定产出非全黑、非全白、非零 alpha 且彩色像素占比 `>= 40%` 的真实 RGBA 帧；
//! 4. 验证 `EmbeddedTexture -> ChildWindow -> EmbeddedTexture` 模式热切后仍稳定产出满足相同阈值的彩色帧。
//!
//! 仅在 `windows` 平台且启用 `webview2` feature 时编译执行。

#![cfg(all(target_os = "windows", feature = "webview2"))]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use unbound_gpu::surface::{AcquireOutcome, PresentOutcome};
use unbound_gpu::swapchain::CompositeAlphaMode;
use unbound_gpu::{Gpu, GpuConfig, GpuError, PresentConfig, Surface, Swapchain, TestGpuMode, vk};
use unbound_platform::{
    BorderlessDwmConfig, Flow, NativeWindow, PlatformApp, PlatformEvent, PlatformState,
    PlatformWindow, SurfaceAlpha, WindowBackdropMaterial, WindowConfig,
    apply_borderless_dwm_with_config, set_window_backdrop,
};
use unbound_webview::{
    CaptureReadbackPolicy, WebView2Host, WebView2HostConfig, WebViewCreateOptions, WebViewFrame,
    WebViewHost, WebViewLifecycleState, WebViewRenderMode, WebViewRuntimeAvailability,
    WebViewViewport, detect_runtime_availability,
};

/// 彩色像素占比最低验收阈值（40%）。
const MIN_COLORFUL_PIXEL_RATIO: f64 = 0.40;

/// 端到端像素回归总超时上限。
const REGRESSION_TIMEOUT: Duration = Duration::from_secs(25);

/// `ChildWindow` 停留期间至少保持的时长与父窗 Vulkan Present 帧数。
const CHILD_WINDOW_HOLD_DURATION: Duration = Duration::from_millis(180);
const CHILD_WINDOW_MIN_PRESENTS: u64 = 4;

/// 高对比度彩色测试页面：全视口饱和渐变叠加红色/金色几何块，确保稳定高于 40% 彩色占比。
const HIGH_CONTRAST_COLORFUL_HTML: &str = r##"<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<title>Vulkan Parent WebView2 Pixel Regression</title>
<style>
html, body {
  margin: 0;
  padding: 0;
  width: 100%;
  height: 100%;
  overflow: hidden;
  background: linear-gradient(135deg, #0b3d91 0%, #16a34a 50%, #f59e0b 100%);
  color: #ffffff;
  font-family: Segoe UI, sans-serif;
}
.panel {
  display: flex;
  align-items: center;
  gap: 20px;
  padding: 28px;
}
.swatch {
  width: 120px;
  height: 120px;
  border-radius: 16px;
  background: #dc2626;
  border: 6px solid #facc15;
}
</style>
</head>
<body>
  <div class="panel">
    <div class="swatch"></div>
    <h1>Unbound UI Vulkan Parent Pixel Regression</h1>
  </div>
</body>
</html>"##;

/// 单帧 RGBA8 像素质量统计结果。
#[derive(Clone, Copy, Debug)]
struct FramePixelStats {
    width: u32,
    height: u32,
    all_black: bool,
    all_white: bool,
    non_zero_alpha_pixels: usize,
    total_pixels: usize,
    colorful_ratio: f64,
}

impl FramePixelStats {
    /// 统计帧内黑屏/白屏标记、非零 alpha 像素数及彩色像素占比（`alpha > 0` 且色差 `>= 24`）。
    fn analyze(frame: &WebViewFrame) -> Self {
        let total_pixels = (frame.width as usize).saturating_mul(frame.height as usize);
        if total_pixels == 0 || !frame.is_valid() {
            return Self {
                width: frame.width,
                height: frame.height,
                all_black: true,
                all_white: true,
                non_zero_alpha_pixels: 0,
                total_pixels: 0,
                colorful_ratio: 0.0,
            };
        }

        let mut all_black = true;
        let mut all_white = true;
        let mut non_zero_alpha_pixels = 0usize;
        let mut colorful_pixels = 0usize;

        for px in frame.pixels_rgba8.chunks_exact(4) {
            let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
            if r > 8 || g > 8 || b > 8 {
                all_black = false;
            }
            if r < 247 || g < 247 || b < 247 {
                all_white = false;
            }
            if a > 0 {
                non_zero_alpha_pixels += 1;
                let max_c = r.max(g).max(b);
                let min_c = r.min(g).min(b);
                if max_c.saturating_sub(min_c) >= 24 {
                    colorful_pixels += 1;
                }
            }
        }

        Self {
            width: frame.width,
            height: frame.height,
            all_black,
            all_white,
            non_zero_alpha_pixels,
            total_pixels,
            colorful_ratio: colorful_pixels as f64 / total_pixels as f64,
        }
    }

    /// 判定帧是否满足非全黑、非全白、非零 alpha 且彩色像素占比达标。
    fn meets_threshold(&self, min_colorful_ratio: f64) -> bool {
        self.total_pixels > 0
            && !self.all_black
            && !self.all_white
            && self.non_zero_alpha_pixels > 0
            && self.colorful_ratio >= min_colorful_ratio
    }
}

/// 绑定在 Win32 父窗上的最小 Vulkan 呈现器，用于持续向父窗 Swapchain 提交 Present 帧。
struct VulkanParentPresenter {
    gpu: Gpu,
    surface: Surface,
    swapchain: Swapchain,
    present_config: PresentConfig,
    cmd_pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    width: u32,
    height: u32,
    needs_recreate: bool,
    presented_frames: u64,
}

impl VulkanParentPresenter {
    /// 为目标 Win32 父窗创建 `Gpu`、`Surface::new_win32`、`Swapchain` 及单帧命令提交资源。
    fn new(parent_hwnd: isize, width: u32, height: u32) -> Result<Self, GpuError> {
        let gpu = Gpu::new(GpuConfig {
            app_name: "webview2_vulkan_parent_pixel".into(),
            validation: false,
            instance_extensions: vec!["VK_KHR_surface".into(), "VK_KHR_win32_surface".into()],
            device_extensions: vec!["VK_KHR_swapchain".into()],
            pool_capacity: 1 << 20,
            ring_capacity: 1 << 20,
            test_gpu_mode: TestGpuMode::Auto,
            ..GpuConfig::default()
        })?;

        let surface = match Surface::new_win32(&gpu, parent_hwnd) {
            Ok(surface) => surface,
            Err(err) => {
                gpu.destroy();
                return Err(err);
            }
        };

        let present_config =
            PresentConfig::from_capabilities(&gpu.enabled_device_extensions, false)
                .with_composite_alpha(CompositeAlphaMode::PreMultiplied);
        let init_width = width.max(1);
        let init_height = height.max(1);

        let swapchain =
            match Swapchain::new(&gpu, &surface, init_width, init_height, &present_config) {
                Ok(swapchain) => swapchain,
                Err(err) => {
                    surface.destroy(&gpu);
                    gpu.destroy();
                    return Err(err);
                }
            };

        let init_sync =
            (|| -> Result<(vk::CommandPool, vk::CommandBuffer, vk::Fence), GpuError> {
                let device = &gpu.device;
                // SAFETY: `gpu.device` 与图形队列族索引在 `Gpu::new` 成功后恒有效。
                let cmd_pool = unsafe {
                    device
                        .create_command_pool(
                            &vk::CommandPoolCreateInfo::default()
                                .queue_family_index(gpu.families.graphics)
                                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                            None,
                        )
                        .map_err(GpuError::from)?
                };
                // SAFETY: `cmd_pool` 刚刚创建成功，分配单条主命令缓冲。
                let cmd = unsafe {
                    match device.allocate_command_buffers(
                        &vk::CommandBufferAllocateInfo::default()
                            .command_pool(cmd_pool)
                            .level(vk::CommandBufferLevel::PRIMARY)
                            .command_buffer_count(1),
                    ) {
                        Ok(buffers) => buffers[0],
                        Err(err) => {
                            device.destroy_command_pool(cmd_pool, None);
                            return Err(GpuError::from(err));
                        }
                    }
                };
                // SAFETY: 创建未触发态栅栏，每帧提交并等待后立即重置。
                let fence = unsafe {
                    match device.create_fence(&vk::FenceCreateInfo::default(), None) {
                        Ok(fence) => fence,
                        Err(err) => {
                            device.destroy_command_pool(cmd_pool, None);
                            return Err(GpuError::from(err));
                        }
                    }
                };
                Ok((cmd_pool, cmd, fence))
            })();

        let (cmd_pool, cmd, fence) = match init_sync {
            Ok(handles) => handles,
            Err(err) => {
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                gpu.destroy();
                return Err(err);
            }
        };

        Ok(Self {
            gpu,
            surface,
            swapchain,
            present_config,
            cmd_pool,
            cmd,
            fence,
            width: init_width,
            height: init_height,
            needs_recreate: false,
            presented_frames: 0,
        })
    }

    /// 获取下一张交换链图像、清屏并提交 Present，遇到表面过期时自动重建交换链。
    fn present_frame(&mut self, width: u32, height: u32) -> Result<(), GpuError> {
        let target_w = width.max(1);
        let target_h = height.max(1);
        if self.needs_recreate || target_w != self.width || target_h != self.height {
            self.swapchain.recreate(
                &self.gpu,
                &self.surface,
                target_w,
                target_h,
                &self.present_config,
            )?;
            self.width = target_w;
            self.height = target_h;
            self.needs_recreate = false;
        }

        let (acquired, suboptimal) = match self.swapchain.acquire_outcome(u64::MAX)? {
            AcquireOutcome::OutOfDate => {
                self.needs_recreate = true;
                return Ok(());
            }
            AcquireOutcome::Ready { image, suboptimal } => (image, suboptimal),
        };

        let device = &self.gpu.device;
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);

        let to_transfer = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .image(acquired.image)
            .subresource_range(range);

        let to_present = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::BOTTOM_OF_PIPE)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
            .image(acquired.image)
            .subresource_range(range);

        // 逐帧微调深色背景清屏值，模拟真实桌面应用持续重绘主窗交换链。
        let pulse = ((self.presented_frames % 16) as f32) * 0.004;
        let clear = vk::ClearColorValue {
            float32: [0.06, 0.08, 0.12 + pulse, 1.0],
        };

        // SAFETY: 命令缓冲上一帧已通过 `wait_for_fences` 同步空闲，此处安全重置并录制清屏命令。
        unsafe {
            device
                .reset_command_buffer(self.cmd, vk::CommandBufferResetFlags::empty())
                .map_err(GpuError::from)?;
            device
                .begin_command_buffer(
                    self.cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .map_err(GpuError::from)?;
            device.cmd_pipeline_barrier2(
                self.cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&[to_transfer]),
            );
            device.cmd_clear_color_image(
                self.cmd,
                acquired.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &clear,
                &[range],
            );
            device.cmd_pipeline_barrier2(
                self.cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&[to_present]),
            );
            device
                .end_command_buffer(self.cmd)
                .map_err(GpuError::from)?;
        }

        let wait_semaphores = [acquired.available];
        let wait_stages = [vk::PipelineStageFlags::TRANSFER];
        let signal_semaphores = [acquired.render_finished];
        let submit_info = [vk::SubmitInfo::default()
            .wait_semaphores(&wait_semaphores)
            .wait_dst_stage_mask(&wait_stages)
            .command_buffers(std::slice::from_ref(&self.cmd))
            .signal_semaphores(&signal_semaphores)];

        // SAFETY: 栅栏处于未触发态，等待/触发信号量与命令缓冲均属同一逻辑设备。
        unsafe {
            device
                .queue_submit(self.gpu.graphics_queue, &submit_info, self.fence)
                .map_err(GpuError::from)?;
        }

        let present_outcome =
            self.swapchain
                .present_outcome(&self.gpu, acquired.index, acquired.render_finished)?;

        // SAFETY: 等待本次提交完成后立即复位栅栏，确保下一帧可安全复用命令缓冲与栅栏。
        unsafe {
            device
                .wait_for_fences(&[self.fence], true, u64::MAX)
                .map_err(GpuError::from)?;
            device.reset_fences(&[self.fence]).map_err(GpuError::from)?;
        }

        if suboptimal || matches!(present_outcome, PresentOutcome::Recreate) {
            self.needs_recreate = true;
        }
        self.presented_frames += 1;
        Ok(())
    }

    /// 按 Vulkan 对象逆序销毁呈现器资源（须在父窗 `HWND` 销毁之前调用）。
    fn destroy(self) {
        // SAFETY: 先等待设备完全空闲再销毁栅栏与命令池，随后依序销毁交换链、表面与设备。
        unsafe {
            let _ = self.gpu.device.device_wait_idle();
            self.gpu.device.destroy_fence(self.fence, None);
            self.gpu.device.destroy_command_pool(self.cmd_pool, None);
        }
        self.swapchain.destroy(&self.gpu);
        self.surface.destroy(&self.gpu);
        self.gpu.destroy();
    }
}

/// 回归测试状态机阶段。
enum RegressionPhase {
    WaitingInitialEmbedded,
    HoldingChildWindow {
        entered_at: Instant,
        child_present_start: u64,
        initial_stats: FramePixelStats,
    },
    WaitingPostHotswapEmbedded {
        post_present_start: u64,
        initial_stats: FramePixelStats,
    },
    Finished,
}

/// 回归测试通过汇总。
#[derive(Debug)]
struct RegressionSummary {
    initial_stats: FramePixelStats,
    post_hotswap_stats: FramePixelStats,
    total_vulkan_presents: u64,
}

/// 驱动真实 Win32 父窗、Vulkan Swapchain 持续 Present 与 WebView2 热切像素验证的平台应用。
struct VulkanParentPixelApp {
    presenter: Option<VulkanParentPresenter>,
    host: Option<WebView2Host>,
    phase: RegressionPhase,
    deadline: Instant,
    best_initial_ratio: f64,
    best_post_ratio: f64,
    outcome: Rc<RefCell<Option<Result<RegressionSummary, String>>>>,
}

impl VulkanParentPixelApp {
    fn new(outcome: Rc<RefCell<Option<Result<RegressionSummary, String>>>>) -> Self {
        Self {
            presenter: None,
            host: None,
            phase: RegressionPhase::WaitingInitialEmbedded,
            deadline: Instant::now() + REGRESSION_TIMEOUT,
            best_initial_ratio: 0.0,
            best_post_ratio: 0.0,
            outcome,
        }
    }

    /// 显式按“先销毁 WebView2 宿主、再销毁 Vulkan 交换链与表面”的顺序释放全部原生资源。
    fn cleanup(&mut self) {
        self.host = None;
        if let Some(presenter) = self.presenter.take() {
            presenter.destroy();
        }
    }

    fn finish_with(&mut self, result: Result<RegressionSummary, String>) -> Flow {
        if self.outcome.borrow().is_none() {
            *self.outcome.borrow_mut() = Some(result);
        }
        self.phase = RegressionPhase::Finished;
        self.cleanup();
        Flow::Exit
    }
}

impl Drop for VulkanParentPixelApp {
    fn drop(&mut self) {
        self.cleanup();
    }
}

impl PlatformApp for VulkanParentPixelApp {
    fn resumed(&mut self, _state: &mut PlatformState, window: &NativeWindow) {
        let Some(parent_hwnd) = window.win32_hwnd() else {
            let _ = self.finish_with(Err("Win32 parent window did not expose HWND".to_owned()));
            return;
        };

        // 显式启用全客户区 DwmExtendFrameIntoClientArea(-1,-1,-1,-1) 与系统后景材质，
        // 完整复现无边框桌面主窗与 Vulkan 透明交换链并存的真实宿主环境。
        apply_borderless_dwm_with_config(parent_hwnd, BorderlessDwmConfig::default(), true);
        let _ = set_window_backdrop(parent_hwnd, WindowBackdropMaterial::Mica);
        window.set_visible_no_activate(true);

        let phys = window.inner_size();
        let init_w = if phys.width > 0 { phys.width } else { 800 };
        let init_h = if phys.height > 0 { phys.height } else { 600 };

        let presenter = match VulkanParentPresenter::new(parent_hwnd, init_w, init_h) {
            Ok(presenter) => presenter,
            Err(err) => {
                let _ = self.finish_with(Err(format!(
                    "failed to initialize Vulkan parent presenter on Win32 HWND: {err}"
                )));
                return;
            }
        };

        let config = WebView2HostConfig::new(
            WebViewCreateOptions::default()
                .with_viewport(WebViewViewport::new(640, 360, 1.0))
                .with_private(true)
                .with_default_muted(true)
                .with_capture_readback_policy(CaptureReadbackPolicy::AlwaysRgba8),
        )
        .with_hwnds(parent_hwnd, None);

        let mut host = match WebView2Host::new(config) {
            Ok(host) => host,
            Err(err) => {
                presenter.destroy();
                let _ = self.finish_with(Err(format!(
                    "failed to create WebView2Host with Vulkan parent HWND: {err}"
                )));
                return;
            }
        };

        if let Err(err) = host.navigate_to_html(HIGH_CONTRAST_COLORFUL_HTML) {
            drop(host);
            presenter.destroy();
            let _ = self.finish_with(Err(format!(
                "failed to queue navigate_to_html during Creating: {err}"
            )));
            return;
        }

        self.presenter = Some(presenter);
        self.host = Some(host);
        window.request_redraw();
    }

    fn event(
        &mut self,
        _state: &mut PlatformState,
        _window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        if matches!(event, PlatformEvent::CloseRequested) {
            return self.finish_with(Err(
                "parent window closed before WebView2 pixel regression completed".to_owned(),
            ));
        }
        Flow::Continue
    }

    fn frame(&mut self, _state: &mut PlatformState, window: &NativeWindow) -> Flow {
        if matches!(self.phase, RegressionPhase::Finished) {
            return Flow::Exit;
        }

        let phys = window.inner_size();
        let present_count = if let Some(presenter) = self.presenter.as_mut() {
            if let Err(err) = presenter.present_frame(phys.width, phys.height) {
                return self.finish_with(Err(format!("Vulkan parent present_frame failed: {err}")));
            }
            presenter.presented_frames
        } else {
            return self.finish_with(Err(
                "Vulkan parent presenter was not initialized before frame loop".to_owned(),
            ));
        };

        let (lifecycle_state, render_mode) = if let Some(host) = self.host.as_mut() {
            host.pump_messages(Duration::from_millis(12));
            let _ = host.drain_events();
            (host.lifecycle_state(), host.render_mode())
        } else {
            return self.finish_with(Err(
                "WebView2Host was not initialized before frame loop".to_owned()
            ));
        };

        if Instant::now() > self.deadline {
            let phase_name = match self.phase {
                RegressionPhase::WaitingInitialEmbedded => "WaitingInitialEmbedded",
                RegressionPhase::HoldingChildWindow { .. } => "HoldingChildWindow",
                RegressionPhase::WaitingPostHotswapEmbedded { .. } => "WaitingPostHotswapEmbedded",
                RegressionPhase::Finished => "Finished",
            };
            return self.finish_with(Err(format!(
                "timed out in phase {phase_name} (state={lifecycle_state:?}, mode={render_mode:?}, vulkan_presents={present_count}, best_initial_ratio={:.3}, best_post_ratio={:.3})",
                self.best_initial_ratio,
                self.best_post_ratio,
            )));
        }

        match self.phase {
            RegressionPhase::WaitingInitialEmbedded => {
                let maybe_frame =
                    if lifecycle_state == WebViewLifecycleState::Active && present_count >= 2 {
                        self.host.as_mut().and_then(WebViewHost::take_latest_frame)
                    } else {
                        None
                    };
                if let Some(frame) = maybe_frame {
                    let stats = FramePixelStats::analyze(&frame);
                    if stats.colorful_ratio > self.best_initial_ratio {
                        self.best_initial_ratio = stats.colorful_ratio;
                    }
                    if stats.meets_threshold(MIN_COLORFUL_PIXEL_RATIO) {
                        let switch_result = self.host.as_mut().map(|host| {
                            host.set_render_mode(WebViewRenderMode::ChildWindow)
                                .map(|()| host.render_mode())
                        });
                        match switch_result {
                            Some(Ok(WebViewRenderMode::ChildWindow)) => {
                                self.phase = RegressionPhase::HoldingChildWindow {
                                    entered_at: Instant::now(),
                                    child_present_start: present_count,
                                    initial_stats: stats,
                                };
                            }
                            Some(Ok(other_mode)) => {
                                return self.finish_with(Err(format!(
                                    "render_mode mismatch after switching to ChildWindow: {other_mode:?}"
                                )));
                            }
                            Some(Err(err)) => {
                                return self.finish_with(Err(format!(
                                    "failed to hotswap EmbeddedTexture -> ChildWindow: {err}"
                                )));
                            }
                            None => {
                                return self.finish_with(Err(
                                    "WebView2Host missing during ChildWindow hotswap".to_owned(),
                                ));
                            }
                        }
                    }
                }
            }
            RegressionPhase::HoldingChildWindow {
                entered_at,
                child_present_start,
                initial_stats,
            } => {
                if entered_at.elapsed() >= CHILD_WINDOW_HOLD_DURATION
                    && present_count >= child_present_start + CHILD_WINDOW_MIN_PRESENTS
                {
                    let switch_result = self.host.as_mut().map(|host| {
                        host.set_render_mode(WebViewRenderMode::EmbeddedTexture)
                            .map(|()| {
                                let mode_after = host.render_mode();
                                // 清空切回前可能残留的旧邮箱帧，确保后续采样必为切回后新捕获的帧。
                                let _ = host.take_latest_frame();
                                mode_after
                            })
                    });
                    match switch_result {
                        Some(Ok(WebViewRenderMode::EmbeddedTexture)) => {
                            self.phase = RegressionPhase::WaitingPostHotswapEmbedded {
                                post_present_start: present_count,
                                initial_stats,
                            };
                        }
                        Some(Ok(other_mode)) => {
                            return self.finish_with(Err(format!(
                                "render_mode mismatch after switching back to EmbeddedTexture: {other_mode:?}"
                            )));
                        }
                        Some(Err(err)) => {
                            return self.finish_with(Err(format!(
                                "failed to hotswap ChildWindow -> EmbeddedTexture: {err}"
                            )));
                        }
                        None => {
                            return self.finish_with(Err(
                                "WebView2Host missing during EmbeddedTexture restore".to_owned(),
                            ));
                        }
                    }
                }
            }
            RegressionPhase::WaitingPostHotswapEmbedded {
                post_present_start,
                initial_stats,
            } => {
                let maybe_frame = if present_count >= post_present_start + 2 {
                    self.host.as_mut().and_then(WebViewHost::take_latest_frame)
                } else {
                    None
                };
                if let Some(frame) = maybe_frame {
                    let stats = FramePixelStats::analyze(&frame);
                    if stats.colorful_ratio > self.best_post_ratio {
                        self.best_post_ratio = stats.colorful_ratio;
                    }
                    if stats.meets_threshold(MIN_COLORFUL_PIXEL_RATIO) {
                        return self.finish_with(Ok(RegressionSummary {
                            initial_stats,
                            post_hotswap_stats: stats,
                            total_vulkan_presents: present_count,
                        }));
                    }
                }
            }
            RegressionPhase::Finished => return Flow::Exit,
        }

        window.request_redraw();
        Flow::Continue
    }
}

#[test]
fn windows_vulkan_parent_webview2_embedded_texture_pixel_and_hotswap_regression() {
    let availability = detect_runtime_availability();
    let WebViewRuntimeAvailability::Ready { browser_version } = availability else {
        eprintln!(
            "skipping WebView2 Vulkan parent pixel regression test because runtime is not installed: {availability:?}"
        );
        return;
    };
    assert!(!browser_version.trim().is_empty());

    let window_config = WindowConfig {
        title: "Unbound Vulkan Parent WebView2 Pixel Regression".to_owned(),
        width: 800,
        height: 600,
        decorations: false,
        visible: true,
        surface_alpha: SurfaceAlpha::PreMultiplied,
        backdrop: Some(WindowBackdropMaterial::Mica),
        ..WindowConfig::default()
    };

    let outcome = Rc::new(RefCell::new(None));
    let app = VulkanParentPixelApp::new(Rc::clone(&outcome));
    PlatformWindow::new(&window_config)
        .expect("PlatformWindow::new should succeed on Windows")
        .run(app)
        .expect("PlatformWindow::run should exit cleanly");

    let summary = outcome
        .borrow_mut()
        .take()
        .expect("regression app must record an outcome before exiting")
        .expect("Vulkan parent + WebView2 EmbeddedTexture pixel regression failed");

    assert!(
        summary.total_vulkan_presents >= 8,
        "expected continuous Vulkan parent presents, got {}",
        summary.total_vulkan_presents
    );

    assert!(
        summary.initial_stats.width > 0 && summary.initial_stats.height > 0,
        "initial frame must have non-zero dimensions: {:?}",
        summary.initial_stats
    );
    assert!(
        !summary.initial_stats.all_black && !summary.initial_stats.all_white,
        "initial frame must be neither all-black nor all-white: {:?}",
        summary.initial_stats
    );
    assert!(
        summary.initial_stats.non_zero_alpha_pixels > 0,
        "initial frame must contain non-zero alpha pixels: {:?}",
        summary.initial_stats
    );
    assert!(
        summary.initial_stats.colorful_ratio >= MIN_COLORFUL_PIXEL_RATIO,
        "initial frame colorful ratio {:.3} below threshold {:.2}: {:?}",
        summary.initial_stats.colorful_ratio,
        MIN_COLORFUL_PIXEL_RATIO,
        summary.initial_stats
    );

    assert!(
        summary.post_hotswap_stats.width > 0 && summary.post_hotswap_stats.height > 0,
        "post-hotswap frame must have non-zero dimensions: {:?}",
        summary.post_hotswap_stats
    );
    assert!(
        !summary.post_hotswap_stats.all_black && !summary.post_hotswap_stats.all_white,
        "post-hotswap frame must be neither all-black nor all-white: {:?}",
        summary.post_hotswap_stats
    );
    assert!(
        summary.post_hotswap_stats.non_zero_alpha_pixels > 0,
        "post-hotswap frame must contain non-zero alpha pixels: {:?}",
        summary.post_hotswap_stats
    );
    assert!(
        summary.post_hotswap_stats.colorful_ratio >= MIN_COLORFUL_PIXEL_RATIO,
        "post-hotswap frame colorful ratio {:.3} below threshold {:.2}: {:?}",
        summary.post_hotswap_stats.colorful_ratio,
        MIN_COLORFUL_PIXEL_RATIO,
        summary.post_hotswap_stats
    );

    eprintln!(
        "[vulkan-parent-pixel] presents={}, initial={}x{} colorful={:.1}% alpha_nz={}/{}, post_hotswap={}x{} colorful={:.1}% alpha_nz={}/{}",
        summary.total_vulkan_presents,
        summary.initial_stats.width,
        summary.initial_stats.height,
        summary.initial_stats.colorful_ratio * 100.0,
        summary.initial_stats.non_zero_alpha_pixels,
        summary.initial_stats.total_pixels,
        summary.post_hotswap_stats.width,
        summary.post_hotswap_stats.height,
        summary.post_hotswap_stats.colorful_ratio * 100.0,
        summary.post_hotswap_stats.non_zero_alpha_pixels,
        summary.post_hotswap_stats.total_pixels,
    );
}
