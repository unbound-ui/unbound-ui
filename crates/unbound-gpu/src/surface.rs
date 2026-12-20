//! 窗口化呈现：表面（Surface）、交换链（Swapchain）与获取/呈现循环。
//!
//! 本 crate 的渲染器默认保持无表面设计：所有测试均渲染至离屏图像，从而使 GPU 测试套件
//! 可在 CI 上运行。本模块在此基础上补充窗口化能力：[`Surface`] 持有 `VkSurfaceKHR`
//! 与交换链，[`Swapchain::acquire`] 向调用方返回可绘制的颜色图像视图。
//!
//! 呈现模式遵循 [`crate::swapchain`] 中的策略：`Auto` 全平台优先选用真无撕裂且非阻塞的
//! `VK_PRESENT_MODE_MAILBOX_KHR` 并保障三缓冲，不支持时按平台无撕裂边界回退。
//!
//! 窗口缩放时，拖拽过程中的几帧会处于过期状态，`vkAcquireNextImageKHR` 与
//! `vkQueuePresentKHR` 均会返回 `VK_ERROR_OUT_OF_DATE_KHR`。这并非错误——而是驱动请求
//! 重建交换链。旧交换链会作为 `oldSwapchain` 传给驱动，以便呈现引擎复用资源而无需销毁表面。

#![forbid(unsafe_op_in_unsafe_fn)]

use crate::device::{Gpu, GpuError};
use crate::swapchain::{
    CompositeAlphaMode, PresentConfig, PresentGravity, PresentGravityAxis, PresentMode,
    PresentSyncMode, ResizeBehaviour,
};
use ash::vk;

/// 绑定到原生窗口的 `VkSurfaceKHR`。
pub struct Surface {
    surface: vk::SurfaceKHR,
    /// `VK_KHR_surface` 实例扩展加载器。
    khr_surface: ash::khr::surface::Instance,
    /// Win32 专用加载器。需在表面存活期间保持有效，因为表面由其函数指针创建。
    #[cfg(windows)]
    #[allow(dead_code)]
    win32_surface: Option<ash::khr::win32_surface::Instance>,
    /// 绑定的原始 Win32 `HWND`（供 `Win32DComp` 交换链后端创建 `IDCompositionTarget`）。
    #[cfg(windows)]
    win32_hwnd: Option<isize>,
    /// Wayland 专用加载器。需在表面存活期间保持有效，因为表面由其函数指针创建。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[allow(dead_code)]
    wayland_surface: Option<ash::khr::wayland_surface::Instance>,
    /// X11 (XCB) 专用加载器。需在表面存活期间保持有效，因为表面由其函数指针创建。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[allow(dead_code)]
    xcb_surface: Option<ash::khr::xcb_surface::Instance>,
}

impl core::fmt::Debug for Surface {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Surface")
            .field("surface", &self.surface)
            .finish_non_exhaustive()
    }
}

impl Surface {
    /// 为 Win32 窗口句柄创建 Vulkan 表面。
    ///
    /// `hwnd` 为窗口的原始 `HWND`。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    #[cfg(windows)]
    pub fn new_win32(gpu: &Gpu, hwnd: isize) -> Result<Self, GpuError> {
        // ash 在 `Instance::new` 中解析扩展函数指针，缺失时会直接 *panic*。
        // 该 panic 发生在不可展开的 `extern "system"` 加载器中，因此会 abort
        // 整个进程，而不是沿调用方的错误路径展开。此处先检查已启用列表，
        // 把缺失扩展当作普通「不支持的请求」返回错误。
        const REQUIRED: [&str; 2] = ["VK_KHR_surface", "VK_KHR_win32_surface"];
        let missing: Vec<&'static str> = REQUIRED
            .into_iter()
            .filter(|name| {
                !gpu.enabled_instance_extensions
                    .iter()
                    .any(|enabled| enabled == name)
            })
            .collect();
        if !missing.is_empty() {
            return Err(GpuError::UnsupportedFeatures(missing));
        }

        let khr_surface = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);
        let win32_surface = ash::khr::win32_surface::Instance::new(&gpu.entry, &gpu.instance);
        // SAFETY: 句柄来自存活窗口，此处仅作读取。
        let create_info = vk::Win32SurfaceCreateInfoKHR::default().hwnd(hwnd);
        let surface = unsafe { win32_surface.create_win32_surface(&create_info, None) }
            .map_err(GpuError::from)?;
        Ok(Self {
            surface,
            khr_surface,
            win32_surface: Some(win32_surface),
            win32_hwnd: Some(hwnd),
        })
    }

    /// 为 Wayland 显示与表面句柄创建 Vulkan 表面。
    ///
    /// `display` 为 `wl_display*`，`surface` 为 `wl_surface*`。
    ///
    /// # Safety
    /// `display` 与 `surface` 必须指向存活的 Wayland 原生对象，且在整个表面生命周期内保持有效。
    ///
    /// # Errors
    /// 缺少必需实例扩展或 Vulkan 创建表面失败时返回错误。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    pub unsafe fn new_wayland(
        gpu: &Gpu,
        display: *mut core::ffi::c_void,
        surface: *mut core::ffi::c_void,
    ) -> Result<Self, GpuError> {
        const REQUIRED: [&str; 2] = ["VK_KHR_surface", "VK_KHR_wayland_surface"];
        let missing: Vec<&'static str> = REQUIRED
            .into_iter()
            .filter(|name| {
                !gpu.enabled_instance_extensions
                    .iter()
                    .any(|enabled| enabled == name)
            })
            .collect();
        if !missing.is_empty() {
            return Err(GpuError::UnsupportedFeatures(missing));
        }

        let khr_surface = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);
        let wayland_surface = ash::khr::wayland_surface::Instance::new(&gpu.entry, &gpu.instance);
        let create_info = vk::WaylandSurfaceCreateInfoKHR::default()
            .display(display)
            .surface(surface);
        // SAFETY: 调用方保证 `display` 与 `surface` 指向有效 Wayland 句柄。
        let vk_surface = unsafe { wayland_surface.create_wayland_surface(&create_info, None) }
            .map_err(GpuError::from)?;
        Ok(Self {
            surface: vk_surface,
            khr_surface,
            wayland_surface: Some(wayland_surface),
            xcb_surface: None,
        })
    }

    /// 为 X11 (XCB) 连接与窗口句柄创建 Vulkan 表面。
    ///
    /// `connection` 为 `xcb_connection_t*`，`window` 为 X11 窗口 ID（`xcb_window_t`）。
    ///
    /// # Safety
    /// `connection` 与 `window` 必须指向存活的 XCB 连接与窗口，且在整个表面生命周期内保持有效。
    ///
    /// # Errors
    /// 缺少必需实例扩展或 Vulkan 创建表面失败时返回错误。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    pub unsafe fn new_xcb(
        gpu: &Gpu,
        connection: *mut core::ffi::c_void,
        window: u32,
    ) -> Result<Self, GpuError> {
        const REQUIRED: [&str; 2] = ["VK_KHR_surface", "VK_KHR_xcb_surface"];
        let missing: Vec<&'static str> = REQUIRED
            .into_iter()
            .filter(|name| {
                !gpu.enabled_instance_extensions
                    .iter()
                    .any(|enabled| enabled == name)
            })
            .collect();
        if !missing.is_empty() {
            return Err(GpuError::UnsupportedFeatures(missing));
        }

        let khr_surface = ash::khr::surface::Instance::new(&gpu.entry, &gpu.instance);
        let xcb_surface = ash::khr::xcb_surface::Instance::new(&gpu.entry, &gpu.instance);
        let create_info = vk::XcbSurfaceCreateInfoKHR::default()
            .connection(connection)
            .window(window);
        // SAFETY: 调用方保证 `connection` 与 `window` 指向有效 XCB 对象。
        let vk_surface = unsafe { xcb_surface.create_xcb_surface(&create_info, None) }
            .map_err(GpuError::from)?;
        Ok(Self {
            surface: vk_surface,
            khr_surface,
            wayland_surface: None,
            xcb_surface: Some(xcb_surface),
        })
    }

    /// 基于标准 `raw-window-handle` 的显示与窗口句柄创建跨平台 Vulkan 表面。
    ///
    /// 自动按平台分发至 Win32 或 Wayland 表面加载器，复用既有实例扩展校验路径。
    ///
    /// # Safety
    /// 传入的显示与窗口句柄必须在返回表面的整个生命周期内保持有效。
    ///
    /// # Errors
    /// 句柄类型不受当前平台支持、缺少必需实例扩展或 Vulkan 建链失败时返回错误。
    pub unsafe fn from_raw_handles(
        gpu: &Gpu,
        display: raw_window_handle::RawDisplayHandle,
        window: raw_window_handle::RawWindowHandle,
    ) -> Result<Self, GpuError> {
        #[cfg(windows)]
        {
            let _ = display;
            match window {
                raw_window_handle::RawWindowHandle::Win32(handle) => {
                    Self::new_win32(gpu, handle.hwnd.get())
                }
                other => Err(GpuError::Allocation(format!(
                    "unsupported window handle on Windows: {other:?}"
                ))),
            }
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            match (display, window) {
                (
                    raw_window_handle::RawDisplayHandle::Wayland(d),
                    raw_window_handle::RawWindowHandle::Wayland(w),
                ) => {
                    // SAFETY: 由调用方契约保证句柄在表面存活期内有效。
                    unsafe { Self::new_wayland(gpu, d.display.as_ptr(), w.surface.as_ptr()) }
                }
                (
                    raw_window_handle::RawDisplayHandle::Xcb(d),
                    raw_window_handle::RawWindowHandle::Xcb(w),
                ) => {
                    let Some(conn) = d.connection else {
                        return Err(GpuError::Allocation(
                            "XCB display handle has null connection pointer".into(),
                        ));
                    };
                    // SAFETY: 由调用方契约保证 XCB 连接与窗口在表面存活期内有效。
                    unsafe { Self::new_xcb(gpu, conn.as_ptr(), w.window.get()) }
                }
                (d, w) => Err(GpuError::Allocation(format!(
                    "unsupported display/window handle pair on Unix: ({d:?}, {w:?})"
                ))),
            }
        }
        #[cfg(not(any(
            windows,
            all(unix, not(target_os = "macos"), not(target_os = "android"))
        )))]
        {
            let _ = (gpu, display, window);
            Err(GpuError::Allocation(
                "windowed presentation is not implemented for this platform".into(),
            ))
        }
    }

    /// 从原始窗口句柄创建表面。
    ///
    /// 在 Windows 上句柄须为 `HWND`，在 Linux/Unix 上支持 Wayland 显示与表面指针。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new(gpu: &Gpu, raw_handle: RawWindowHandle) -> Result<Self, GpuError> {
        #[cfg(windows)]
        {
            let RawWindowHandle::Win32 { hwnd } = raw_handle;
            Self::new_win32(gpu, hwnd)
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            match raw_handle {
                RawWindowHandle::Wayland { display, surface } => {
                    // SAFETY: 句柄由存活的 Wayland 窗口提供。
                    unsafe { Self::new_wayland(gpu, display, surface) }
                }
                RawWindowHandle::Xcb { connection, window } => {
                    // SAFETY: 句柄由存活的 X11/XCB 窗口提供。
                    unsafe { Self::new_xcb(gpu, connection, window) }
                }
            }
        }
        #[cfg(not(any(
            windows,
            all(unix, not(target_os = "macos"), not(target_os = "android"))
        )))]
        {
            let _ = (gpu, raw_handle);
            Err(GpuError::Allocation(
                "windowed presentation is not implemented for this platform".into(),
            ))
        }
    }

    /// 底层 Vulkan 表面句柄。
    #[must_use]
    pub const fn handle(&self) -> vk::SurfaceKHR {
        self.surface
    }

    /// 查询指定物理设备的表面能力。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn capabilities(&self, gpu: &Gpu) -> Result<vk::SurfaceCapabilitiesKHR, GpuError> {
        // SAFETY: 该表面属于当前实例。
        unsafe {
            self.khr_surface
                .get_physical_device_surface_capabilities(gpu.physical, self.surface)
                .map_err(GpuError::from)
        }
    }

    /// 表面是否支持预乘 alpha 合成。
    ///
    /// 原生 DWM 后景要求交换链以预乘方式合成；该查询是能力探测的图形层一半，
    /// 操作系统构建号条件由平台层补充。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn supports_premultiplied_alpha(&self, gpu: &Gpu) -> Result<bool, GpuError> {
        let capabilities = self.capabilities(gpu)?;
        Ok(capabilities
            .supported_composite_alpha
            .contains(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED))
    }

    /// 查询指定物理设备支持的呈现模式列表。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn present_modes(&self, gpu: &Gpu) -> Result<Vec<vk::PresentModeKHR>, GpuError> {
        // SAFETY: 该表面属于当前实例。
        unsafe {
            self.khr_surface
                .get_physical_device_surface_present_modes(gpu.physical, self.surface)
                .map_err(GpuError::from)
        }
    }

    /// 查询表面支持的像素格式列表。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn formats(&self, gpu: &Gpu) -> Result<Vec<vk::SurfaceFormatKHR>, GpuError> {
        // SAFETY: 该表面属于当前实例。
        unsafe {
            self.khr_surface
                .get_physical_device_surface_formats(gpu.physical, self.surface)
                .map_err(GpuError::from)
        }
    }

    /// 查询表面在指定呈现模式下的呈现缩放能力。
    ///
    /// 若无法查询（实例未暴露 `VK_KHR_get_surface_capabilities2` 或驱动拒绝调用）
    /// 则返回 `None`，此时沿用平台默认缩放行为。
    ///
    /// `VK_EXT_swapchain_maintenance1` 要求请求的缩放行为必须属于表面声明支持的范围。
    #[must_use]
    pub fn present_scaling_capabilities(
        &self,
        gpu: &Gpu,
        present_mode: vk::PresentModeKHR,
    ) -> Option<vk::SurfacePresentScalingCapabilitiesEXT<'_>> {
        if !gpu
            .enabled_instance_extensions
            .iter()
            .any(|name| name == "VK_KHR_get_surface_capabilities2")
        {
            return None;
        }
        let loader = ash::khr::get_surface_capabilities2::Instance::new(&gpu.entry, &gpu.instance);
        // 缩放能力取决于呈现模式，因此将模式一并传入查询。
        let mut present_mode_info = vk::SurfacePresentModeEXT::default().present_mode(present_mode);
        let surface_info = vk::PhysicalDeviceSurfaceInfo2KHR::default()
            .surface(self.surface)
            .push_next(&mut present_mode_info);
        let mut scaling = vk::SurfacePresentScalingCapabilitiesEXT::default();
        let mut capabilities = vk::SurfaceCapabilities2KHR::default();
        capabilities = capabilities.push_next(&mut scaling);
        // SAFETY: 该表面属于当前实例，且物理设备与创建表面时一致。
        let result = unsafe {
            loader.get_physical_device_surface_capabilities2(
                gpu.physical,
                &surface_info,
                &mut capabilities,
            )
        };
        result.ok().map(|()| scaling)
    }

    /// 销毁表面。
    pub fn destroy(self, gpu: &Gpu) {
        // SAFETY: 表面属于 `gpu.instance`，且实例生命周期长于表面。
        unsafe {
            self.khr_surface.destroy_surface(self.surface, None);
        }
        let _ = gpu;
    }
}

/// 用于创建表面的原始窗口句柄。
#[derive(Copy, Clone, Debug)]
pub enum RawWindowHandle {
    /// Win32 `HWND`。
    #[cfg(windows)]
    Win32 {
        /// 窗口句柄。
        hwnd: isize,
    },
    /// Wayland `wl_display*` 与 `wl_surface*`。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    Wayland {
        /// `wl_display` 原始指针。
        display: *mut core::ffi::c_void,
        /// `wl_surface` 原始指针。
        surface: *mut core::ffi::c_void,
    },
    /// X11 (XCB) `xcb_connection_t*` 与 `xcb_window_t`。
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    Xcb {
        /// `xcb_connection_t` 原始指针。
        connection: *mut core::ffi::c_void,
        /// X11 窗口 ID。
        window: u32,
    },
}

/// 低延迟呈现路径等待画面上屏的超时时间。
///
/// 等待必须有界：对于永不完成呈现的场景（被遮挡的窗口、无合成器的会话），
/// 无限等待会永久阻塞帧循环。50 ms 长于任何正常刷新间隔，又短到不至于让卡顿感过于明显。
pub const PRESENT_WAIT_TIMEOUT_NS: u64 = 50_000_000;

/// 连续多少次呈现超时后判定等待无意义。
///
/// 未参与合成的窗口永远不会完成呈现通知，继续等待只会给每帧白白增加延迟。
/// 连续超时达到此次数后，低延迟等待路径会自动关闭。
pub const PRESENT_WAIT_GIVE_UP_AFTER: u32 = 3;

/// 已获取并可供渲染的交换链图像。
#[derive(Copy, Clone, Debug)]
pub struct AcquiredImage {
    /// 该图像在交换链中的索引。
    pub index: u32,
    /// 供渲染写入的图像视图。
    pub view: vk::ImageView,
    /// 图像本体句柄。渲染器需要用它执行布局转换：仅凭图像视图无法转换布局。
    pub image: vk::Image,
    /// 交换链图像的实际像素格式（`B8G8R8A8_SRGB` 或回退的 `R8G8B8A8_SRGB`）。
    pub format: vk::Format,
    /// 当呈现引擎交出图像所有权时触发。
    ///
    /// 渲染提交在访问该图像前必须等待此信号量。
    pub available: vk::Semaphore,
    /// 该交换链图像是否支持 `TRANSFER_SRC`（如 Wayland / WSLg 不支持时为 `false`，Inspect 走离屏镜像兜底）。
    pub supports_transfer_src: bool,
    /// 交换链实际协商生效的透明合成模式（用于透明窗口条件化启用 sRGB-Premul Resolve Pass）。
    pub composite_alpha: CompositeAlphaMode,
    /// 该图像的渲染提交完成后必须触发的信号量。
    ///
    /// 每张交换链图像独占一个“渲染完成”信号量。不能复用单个全局信号量：
    /// 呈现引擎直到再次获取该图像时才释放它，而上一次呈现的等待可能仍未消费。
    /// 触发仍被 `vkQueuePresentKHR` 使用的信号量会触发校验错误（`VUID-vkQueueSubmit2-semaphore-03868`）。
    ///
    /// 按每张图像分配独立信号量后，只有同一图像索引再次被获取时才会重新触发该信号量——
    /// 而此时前一次呈现必然已完成，其等待也已消费完毕。
    pub render_finished: vk::Semaphore,
}

/// 拥有 `image_count` 张图像的交换链所需的渲染完成信号量数量。
///
/// 每张图像一个：信号量绑定到图像而非帧槽位，因为图像占用时长由呈现引擎而非渲染器决定。
pub(crate) const fn render_finished_slot_count(image_count: usize) -> usize {
    image_count
}

/// 获取 `image_index` 对应的渲染完成信号量槽位。
///
/// 同一交换链内该映射必须为单射：两张图像绝不可共享信号量，
/// 否则第二次呈现会触发第一次呈现仍在等待的信号量。
pub(crate) const fn render_finished_slot(image_index: u32, image_count: usize) -> usize {
    if image_count == 0 {
        0
    } else {
        (image_index as usize) % image_count
    }
}

/// 获取下一张交换链图像的结果。
#[derive(Copy, Clone, Debug)]
pub enum AcquireOutcome {
    /// 图像已就绪，可用于渲染。
    Ready {
        /// 获取到的图像信息。
        image: AcquiredImage,
        /// 为 true 表示交换链仍可用但已不再精确匹配表面，应在呈现后重建。
        suboptimal: bool,
    },
    /// 表面尺寸已不兼容变化；应立即重建交换链。
    OutOfDate,
}

/// 呈现已渲染交换链图像的结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    /// 正常呈现完成。
    Optimal,
    /// 已呈现，但交换链处于次优或过期状态，须在下一帧前重建。
    Recreate,
}

/// `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT` 枚举值。
///
/// 该模式来自 `VK_EXT_present_mode_fifo_latest_ready`（已晋升为
/// `VK_KHR_present_mode_fifo_latest_ready`），而非 `VK_EXT_swapchain_maintenance1`。
/// `ash` 0.38 早于这两个扩展，因此直接使用 Vulkan 注册表中的常量值。
///
/// 相邻值 `1000111000` 是 `VK_PRESENT_MODE_SHARED_DEMAND_REFRESH_KHR`，与本模式无关。
const PRESENT_MODE_FIFO_LATEST_READY: vk::PresentModeKHR =
    vk::PresentModeKHR::from_raw(1_000_361_000);

/// 窗口交换链表面格式协商：优先 `B8G8R8A8_SRGB`，缺失时回退 `R8G8B8A8_SRGB`。
///
/// 离屏 `RenderTarget` 始终锁定 [`crate::pipeline::COLOR_FORMAT`]（`B8G8R8A8_SRGB`）；
/// 窗口交换链在部分 Wayland / WSLg 驱动（如 Mesa `dzn` 或 `llvmpipe`）仅暴露
/// `R8G8B8A8_SRGB` 时允许优雅回退，由 [`crate::pipeline::Pipelines::graphics_for_format`]
/// 懒缓存对应的 4 条窗口管线变体。同格式下优先匹配 `SRGB_NONLINEAR` 色彩空间。
#[must_use]
pub(crate) fn select_surface_format(
    formats: &[vk::SurfaceFormatKHR],
) -> Option<vk::SurfaceFormatKHR> {
    const CANDIDATES: [vk::Format; 2] = [crate::pipeline::COLOR_FORMAT, vk::Format::R8G8B8A8_SRGB];
    for candidate in CANDIDATES {
        if let Some(exact) = formats
            .iter()
            .find(|f| f.format == candidate && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
        {
            return Some(*exact);
        }
        if let Some(fallback_cs) = formats.iter().find(|f| f.format == candidate) {
            return Some(*fallback_cs);
        }
    }
    None
}

/// 根据表面能力推导交换链图像用途标志。
///
/// `COLOR_ATTACHMENT | TRANSFER_DST` 为渲染器基本需求；`TRANSFER_SRC` 仅在表面声明的
/// `supported_usage_flags` 支持时按需启用，避免在不支持回读的 Wayland / WSLg 表面上建链失败。
#[must_use]
pub(crate) const fn resolve_swapchain_image_usage(
    supported_usage_flags: vk::ImageUsageFlags,
) -> vk::ImageUsageFlags {
    let base =
        vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::TRANSFER_DST.as_raw();
    if supported_usage_flags.contains(vk::ImageUsageFlags::TRANSFER_SRC) {
        vk::ImageUsageFlags::from_raw(base | vk::ImageUsageFlags::TRANSFER_SRC.as_raw())
    } else {
        vk::ImageUsageFlags::from_raw(base)
    }
}

/// 判定当前平台与表面模式在 [`PresentSyncMode::Auto`] 下是否允许回退至
/// `VK_PRESENT_MODE_IMMEDIATE_KHR`。
///
/// 仅 Windows 窗口化（非独占全屏）经 DWM 桌面合成器出屏天然无撕裂，允许在表面不支持
/// `MAILBOX_KHR` 时回退 `IMMEDIATE_KHR`；Linux Wayland / X11 及独占全屏必须返回 `false`
/// 以守住 `Auto` 无撕裂边界（ADR-0136）。
#[must_use]
pub(crate) const fn auto_allows_immediate_fallback(exclusive_fullscreen: bool) -> bool {
    cfg!(windows) && !exclusive_fullscreen
}

/// 将策略模式映射为表面实际支持的 Vulkan 呈现模式。
///
/// - `Auto`（`Mailbox` / `FifoLatestReady`）：全平台优先 `VK_PRESENT_MODE_MAILBOX_KHR`；
///   不支持时，若 `allow_auto_immediate` 为 `true`（仅 Windows 窗口化非独占全屏），
///   按 `IMMEDIATE_KHR → FIFO_LATEST_READY_EXT → FIFO_KHR` 回退；否则（Linux Wayland / X11
///   及独占全屏）跳过 `IMMEDIATE_KHR`，按 `FIFO_LATEST_READY_EXT → FIFO_KHR` 回退；
/// - `StrictVSync`（`Fifo`）：强制 `VK_PRESENT_MODE_FIFO_KHR`；
/// - `LowLatencyTearing`（`Immediate`）：按 `IMMEDIATE_KHR → MAILBOX_KHR → FIFO_KHR` 回退。
pub(crate) fn resolve_present_mode(
    mode: PresentMode,
    supports_latest_ready: bool,
    supports_mailbox: bool,
    supports_immediate: bool,
    allow_auto_immediate: bool,
) -> vk::PresentModeKHR {
    match mode {
        PresentMode::Mailbox | PresentMode::FifoLatestReady => {
            if supports_mailbox {
                vk::PresentModeKHR::MAILBOX
            } else if allow_auto_immediate && supports_immediate {
                vk::PresentModeKHR::IMMEDIATE
            } else if supports_latest_ready {
                PRESENT_MODE_FIFO_LATEST_READY
            } else {
                vk::PresentModeKHR::FIFO
            }
        }
        PresentMode::Fifo => vk::PresentModeKHR::FIFO,
        PresentMode::Immediate => {
            if supports_immediate {
                vk::PresentModeKHR::IMMEDIATE
            } else if supports_mailbox {
                vk::PresentModeKHR::MAILBOX
            } else {
                vk::PresentModeKHR::FIFO
            }
        }
    }
}

/// 计算交换链请求的图像数量，并在驱动声明上限时执行合法钳制。
///
/// 实际选用 `VK_PRESENT_MODE_MAILBOX_KHR` 时强制至少三缓冲（`(min_image_count + 1).max(3)`），
/// 保障 1 张扫描输出 + 1 张等待替换槽 + 1 张正在渲染，避免 `vkAcquireNextImageKHR` 被阻塞；
/// 其余呈现模式维持 `(min_image_count + 1).max(2)`。
/// Vulkan 规范中 `max_image_count == 0` 表示无上限，仅在 `max_image_count > 0` 时钳制不超过上限。
#[must_use]
pub(crate) const fn resolve_swapchain_image_count(
    present_mode: vk::PresentModeKHR,
    min_image_count: u32,
    max_image_count: u32,
) -> u32 {
    let floor = if matches!(present_mode, vk::PresentModeKHR::MAILBOX) {
        3
    } else {
        2
    };
    let desired = min_image_count.saturating_add(1);
    let image_count = if desired > floor { desired } else { floor };
    if max_image_count > 0 && image_count > max_image_count {
        max_image_count
    } else {
        image_count
    }
}

/// 将实际采用的 Vulkan 呈现模式映射回 [`PresentMode`] 供上层遥测读取。
pub(crate) fn present_mode_from_vk(mode: vk::PresentModeKHR) -> PresentMode {
    if mode == PRESENT_MODE_FIFO_LATEST_READY {
        PresentMode::FifoLatestReady
    } else if mode == vk::PresentModeKHR::MAILBOX {
        PresentMode::Mailbox
    } else if mode == vk::PresentModeKHR::IMMEDIATE {
        PresentMode::Immediate
    } else {
        PresentMode::Fifo
    }
}

/// 判定给定呈现同步策略与实际呈现模式是否应启用 `VK_KHR_present_wait` 步调等待。
///
/// 仅在 [`PresentSyncMode::StrictVSync`] 且设备具备 `VK_KHR_present_wait` 能力、
/// 实际呈现模式非 `Mailbox`/`Immediate` 时开启；`Auto` 与 `LowLatencyTearing`
/// 保持无阻塞提交，避免与上层 CPU 节拍器产生双阻塞竞争。
pub(crate) const fn should_wait_for_present(
    sync_mode: PresentSyncMode,
    requested: bool,
    has_present_wait: bool,
    present_mode: vk::PresentModeKHR,
) -> bool {
    sync_mode.is_strict_vsync()
        && requested
        && has_present_wait
        && !matches!(
            present_mode,
            vk::PresentModeKHR::MAILBOX | vk::PresentModeKHR::IMMEDIATE
        )
}

/// 计算本次呈现后应等待的 `present_id`（流水线步调目标）。
///
/// 返回上一帧已提交的 `last_presented_id`（而非本帧 `present_id`），从而允许
/// `frames_in_flight = 2` 的 CPU/GPU 流水线重叠，避免双缓冲退化为单帧锁步串行。
pub(crate) const fn present_wait_target_id(
    wait_for_present: bool,
    out_of_date: bool,
    skip_wait: bool,
    last_presented_id: u64,
) -> Option<u64> {
    if wait_for_present && !out_of_date && !skip_wait && last_presented_id > 0 {
        Some(last_presented_id)
    } else {
        None
    }
}

/// 计算创建交换链图像所使用的尺寸。
///
/// `current` 为驱动报告的 `currentExtent`：在 Win32 上它是表面对应窗口的权威尺寸。
/// 请求尺寸与驱动尺寸哪怕相差 1 像素，也会导致驱动在下一帧立即报告交换链过期，
/// 因此只要驱动提供了有效值就以驱动为准。
///
/// 钳制到 `min ..= max` 不会 panic：若驱动异常返回 `min > max` 会导致 `u32::clamp`
/// panic，因此取两者中较小值作为下界。
pub(crate) fn resolve_extent(
    current: (u32, u32),
    min: (u32, u32),
    max: (u32, u32),
    width: u32,
    height: u32,
) -> vk::Extent2D {
    let (mut w, mut h) = if current.0 != u32::MAX {
        (current.0, current.1)
    } else {
        (width, height)
    };
    w = w.clamp(min.0.min(max.0), min.0.max(max.0));
    h = h.clamp(min.1.min(max.1), min.1.max(max.1));
    vk::Extent2D {
        width: w,
        height: h,
    }
}

/// `vkAcquireNextImageKHR` 返回状态的分类。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum AcquireStatus {
    /// 图像已就绪，可用于渲染。
    Ready {
        /// 该图像在交换链中的索引。
        index: u32,
        /// 交换链仍可用但不再精确匹配表面。
        suboptimal: bool,
    },
    /// 表面已变化；必须重建交换链。
    OutOfDate,
}

/// 分类 `vkAcquireNextImageKHR` 的返回结果。
///
/// `VK_ERROR_OUT_OF_DATE_KHR` 并非错误：仅表示窗口尺寸变化需要重建交换链。其余错误均为致命错误。
pub(crate) fn classify_acquire(
    result: Result<(u32, bool), vk::Result>,
) -> Result<AcquireStatus, vk::Result> {
    match result {
        Ok((index, false)) => Ok(AcquireStatus::Ready {
            index,
            suboptimal: false,
        }),
        Ok((index, true)) => Ok(AcquireStatus::Ready {
            index,
            suboptimal: true,
        }),
        Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(AcquireStatus::OutOfDate),
        Err(other) => Err(other),
    }
}

/// 分类 `vkQueuePresentKHR` 的返回结果。
///
/// `VK_ERROR_OUT_OF_DATE_KHR` 与 `VK_SUBOPTIMAL_KHR` 表示需要重建交换链，
/// 并非帧渲染失败。其余错误均为致命错误。
pub(crate) fn classify_present(
    result: Result<bool, vk::Result>,
) -> Result<PresentOutcome, vk::Result> {
    match result {
        Ok(false) => Ok(PresentOutcome::Optimal),
        Ok(true) => Ok(PresentOutcome::Recreate),
        Err(vk::Result::ERROR_OUT_OF_DATE_KHR) | Err(vk::Result::SUBOPTIMAL_KHR) => {
            Ok(PresentOutcome::Recreate)
        }
        Err(other) => Err(other),
    }
}

/// 交换链及其供渲染器绘制的图像视图集合。
pub struct Swapchain {
    swapchain: vk::SwapchainKHR,
    khr_swapchain: ash::khr::swapchain::Device,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    /// 每个在飞帧槽位对应一个“图像就绪”信号量。
    ///
    /// `vkAcquireNextImageKHR` **必须**接收一个信号量（或围栏）：同时传入两个空句柄属于非法用法。
    /// 该信号量是呈现引擎与渲染提交之间的同步点，渲染提交在访问图像前等待此信号量。
    ///
    /// 使用信号量池而非单个信号量，因为二值信号量同时只能承载一个待消费信号；
    /// 池深度等于最大在飞帧数，渲染器自身的在飞围栏确保槽位复用前先前的等待已消费完毕。
    acquire_semaphores: Vec<vk::Semaphore>,
    /// 每张交换链图像对应一个“渲染完成”信号量。
    ///
    /// 该信号量绑定到图像而非帧槽位：渲染提交退役许久后呈现引擎仍可能还在等待它。
    /// 跨图像共享信号量正是触发 `VUID-vkQueueSubmit2-semaphore-03868` 的原因。
    render_finished_semaphores: Vec<vk::Semaphore>,
    /// 轮转池中下一个可用的信号量索引。
    next_semaphore: usize,
    format: vk::Format,
    supports_transfer_src: bool,
    color_space: vk::ColorSpaceKHR,
    /// 创建时实际采用的合成方式（请求不受支持时已回退为不透明）。
    composite_alpha: CompositeAlphaMode,
    /// 创建交换链时请求的呈现同步策略。
    sync_mode: PresentSyncMode,
    /// 创建交换链时经表面能力解析后的实际呈现模式。
    present_mode: PresentMode,
    next_index: u32,
    /// 当前已获取的图像索引（若有）。
    acquired: Option<u32>,
    /// 创建交换链时的尺寸，用于检测窗口尺寸变化。
    extent: (u32, u32),
    /// `VK_KHR_present_wait` 使用的下一个呈现标识符。
    ///
    /// 规范要求非零标识符必须严格大于同一交换链此前传入的所有标识符。
    next_present_id: u64,
    /// 上一次成功提交到呈现引擎的呈现标识符（0 表示本交换链尚未成功呈现过）。
    ///
    /// 等待前一帧上屏而非本帧，使双缓冲在飞帧流水线得以重叠。
    last_presented_id: u64,
    /// 是否等待画面真正呈现到屏幕。
    wait_for_present: bool,
    /// `VK_KHR_present_wait` 扩展及特性可用。
    has_present_wait: bool,
    /// `VK_EXT_swapchain_maintenance1` 扩展及其特性均已启用。
    ///
    /// 仅当扩展与特性同时启用时，呈现围栏和呈现缩放行为才合法。
    has_maintenance1: bool,
    /// 未能按时上屏的呈现超时总次数。
    present_timeouts: u32,
    /// 连续发生的呈现超时次数。
    consecutive_timeouts: u32,
    /// 交换链重建后跳过一次呈现等待。
    ///
    /// 用户拖拽窗口边缘时，合成器常会丢弃旧交换链的呈现请求；若每次阻塞 50 ms
    /// 会卡死消息循环。因此重建后的首帧呈现不执行等待。
    skip_present_wait_once: bool,
    /// 本交换链是否已向图形/呈现队列提交过获取或呈现操作；销毁前须确保队列引用全部退役。
    used_on_queue: bool,
    /// `VK_KHR_incremental_present` 扩展已启用，可通过 `VkPresentRegionsKHR` 向合成器透传脏区。
    has_incremental_present: bool,
    /// 当前 WSI 后端是否保证交换链图像在呈现后保留历史像素内容（局部重绘前提）。
    preserves_contents: bool,
    /// 每张交换链图像的物理像素脏区历史环（ADR-0107）。
    damage_ring: crate::damage::SwapchainDamageRing,
    /// 当前激活的呈像后端（`VulkanKhr` 或 `Win32DComp`）。
    backend: crate::win32_dcomp::SwapchainBackend,
    /// Windows 硬件 DirectComposition 后端状态（启用且初始化成功时为 `Some`）。
    #[cfg(windows)]
    win32_dcomp: Option<crate::win32_dcomp::platform::Win32DCompBackend>,
}

impl core::fmt::Debug for Swapchain {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Swapchain")
            .field("format", &self.format)
            .field("extent", &self.extent)
            .field("images", &self.images.len())
            .field("sync_mode", &self.sync_mode)
            .field("present_mode", &self.present_mode)
            .finish_non_exhaustive()
    }
}

impl Swapchain {
    /// 为指定表面创建交换链。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new(
        gpu: &Gpu,
        surface: &Surface,
        width: u32,
        height: u32,
        config: &PresentConfig,
    ) -> Result<Self, GpuError> {
        Self::with_old(
            gpu,
            surface,
            width,
            height,
            config,
            vk::SwapchainKHR::null(),
        )
    }

    /// 按显式后端策略创建交换链。
    ///
    /// 当 `allow_win32_dcomp` 为 `true` 且当前环境满足硬件 Windows + 互操作扩展条件时，
    /// 优先尝试启用 `Win32DComp` 后端；软光栅、缺少扩展或 DComp/D3D11 初始化失败时自动回退至 `VulkanKhr`。
    ///
    /// # Errors
    /// 当回退后的 `VulkanKhr` 路径仍创建失败时透传 Vulkan 错误。
    pub fn new_with_backend(
        gpu: &Gpu,
        surface: &Surface,
        width: u32,
        height: u32,
        config: &PresentConfig,
        allow_win32_dcomp: bool,
        controller: Option<std::sync::Arc<crate::win32_dcomp::Win32DCompVisualController>>,
    ) -> Result<Self, GpuError> {
        #[cfg(windows)]
        {
            let selected = crate::win32_dcomp::select_swapchain_backend(
                crate::win32_dcomp::SwapchainBackendInputs {
                    is_windows: true,
                    is_software_rasterizer: gpu.is_software_rasterizer(),
                    has_external_memory_win32: gpu.features.external_memory_win32,
                    has_win32_keyed_mutex: gpu.features.win32_keyed_mutex,
                    allow_win32_dcomp,
                },
            );
            if selected.is_win32_dcomp() {
                if let Some(hwnd) = surface.win32_hwnd {
                    if let Ok(sc) =
                        Self::new_win32_dcomp(gpu, hwnd, width, height, config, controller)
                    {
                        return Ok(sc);
                    }
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (allow_win32_dcomp, controller);
        }
        Self::with_old(
            gpu,
            surface,
            width,
            height,
            config,
            vk::SwapchainKHR::null(),
        )
    }

    #[cfg(windows)]
    fn new_win32_dcomp(
        gpu: &Gpu,
        hwnd: isize,
        width: u32,
        height: u32,
        config: &PresentConfig,
        controller: Option<std::sync::Arc<crate::win32_dcomp::Win32DCompVisualController>>,
    ) -> Result<Self, GpuError> {
        let width = width.max(1);
        let height = height.max(1);
        let dcomp = crate::win32_dcomp::platform::Win32DCompBackend::new(
            gpu,
            hwnd,
            width,
            height,
            config.composite_alpha,
            controller,
        )?;
        let (render_image, render_view) = dcomp.render_image_and_view()?;
        // SAFETY: 设备生命周期长于交换链。
        let acquire_semaphores = unsafe {
            let sem = gpu
                .device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(GpuError::from)?;
            vec![sem]
        };
        let render_finished_semaphores = unsafe {
            let sem = gpu
                .device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(|err| {
                    gpu.device.destroy_semaphore(acquire_semaphores[0], None);
                    GpuError::from(err)
                })?;
            vec![sem]
        };
        let khr_swapchain = ash::khr::swapchain::Device::new(&gpu.instance, &gpu.device);
        let extent = dcomp.extent();
        crate::breadcrumb::GpuPhaseBreadcrumb::set_extent(extent.0, extent.1);
        Ok(Self {
            swapchain: vk::SwapchainKHR::null(),
            khr_swapchain,
            images: vec![render_image],
            views: vec![render_view],
            acquire_semaphores,
            render_finished_semaphores,
            next_semaphore: 0,
            format: crate::pipeline::COLOR_FORMAT,
            supports_transfer_src: true,
            color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
            composite_alpha: dcomp.composite_alpha(),
            sync_mode: config.sync_mode,
            present_mode: config.mode,
            next_index: 0,
            acquired: None,
            extent,
            next_present_id: 1,
            last_presented_id: 0,
            wait_for_present: false,
            has_present_wait: false,
            has_maintenance1: false,
            present_timeouts: 0,
            consecutive_timeouts: 0,
            skip_present_wait_once: false,
            used_on_queue: false,
            has_incremental_present: false,
            preserves_contents: true,
            damage_ring: crate::damage::SwapchainDamageRing::new(1, extent),
            backend: crate::win32_dcomp::SwapchainBackend::Win32DComp,
            win32_dcomp: Some(dcomp),
        })
    }

    /// 创建交换链，并可选地退役旧交换链。
    ///
    /// 将 `old_swapchain` 传给驱动以便呈现引擎复用资源：若不传递，旧交换链会在新交换链
    /// 创建前被拆除，导致闪烁及引用已销毁交换链图像的校验错误。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    fn with_old(
        gpu: &Gpu,
        surface: &Surface,
        width: u32,
        height: u32,
        config: &PresentConfig,
        old_swapchain: vk::SwapchainKHR,
    ) -> Result<Self, GpuError> {
        let capabilities = surface.capabilities(gpu)?;
        let formats = surface.formats(gpu)?;
        let modes = surface.present_modes(gpu)?;

        // 交换链图像将作为渲染器的颜色附件，其格式必须与管线的 `COLOR_FORMAT` 严格匹配：
        // 针对某附件格式创建的图形管线不可用于其他格式，通道顺序不同也会导致红蓝反转。
        // 格式为 sRGB，使硬件自动对着色器的线性输出执行编码。
        let chosen = select_surface_format(&formats).ok_or_else(|| {
            let available: Vec<String> =
                formats.iter().map(|f| format!("{:?}", f.format)).collect();
            GpuError::Allocation(format!(
                "the surface exposes neither {:?} nor {:?}; it offers {:?}",
                crate::pipeline::COLOR_FORMAT,
                vk::Format::R8G8B8A8_SRGB,
                available
            ))
        })?;

        // `VK_EXT_swapchain_maintenance1` 仅在扩展与特性同时启用时可用：未启用特性时使用呈现围栏或呈现缩放属于非法用法。
        let has_maintenance1 = gpu
            .enabled_device_extensions
            .iter()
            .any(|name| name == "VK_EXT_swapchain_maintenance1")
            && gpu.features.swapchain_maintenance1;

        // `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT` 来自独立扩展
        // （`VK_EXT_present_mode_fifo_latest_ready` / `VK_KHR_present_mode_fifo_latest_ready`），
        // 而非 `VK_EXT_swapchain_maintenance1`。未启用该扩展时请求此模式属于非法用法。
        let latest_ready_extension = gpu
            .enabled_device_extensions
            .iter()
            .any(|name| name == "VK_EXT_present_mode_fifo_latest_ready")
            || gpu
                .enabled_device_extensions
                .iter()
                .any(|name| name == "VK_KHR_present_mode_fifo_latest_ready");
        let supports_latest_ready = latest_ready_extension
            && gpu.features.present_mode_fifo_latest_ready
            && modes.contains(&PRESENT_MODE_FIFO_LATEST_READY);
        let supports_mailbox = modes.contains(&vk::PresentModeKHR::MAILBOX);
        let supports_immediate = modes.contains(&vk::PresentModeKHR::IMMEDIATE);

        // 当前窗口化交换链处于非独占全屏模式，仅 Windows DWM 窗口化允许 Auto 回退 Immediate。
        let allow_auto_immediate = auto_allows_immediate_fallback(false);
        let present_mode = resolve_present_mode(
            config.mode,
            supports_latest_ready,
            supports_mailbox,
            supports_immediate,
            allow_auto_immediate,
        );
        // 仅请求表面实际支持的呈现模式。
        let present_mode = if modes.contains(&present_mode) {
            present_mode
        } else {
            vk::PresentModeKHR::FIFO
        };

        // 驱动的 `currentExtent` 是表面的权威尺寸：哪怕 1 像素不匹配也会导致驱动在下一帧立即报告交换链过期。
        let extent = resolve_extent(
            (
                capabilities.current_extent.width,
                capabilities.current_extent.height,
            ),
            (
                capabilities.min_image_extent.width,
                capabilities.min_image_extent.height,
            ),
            (
                capabilities.max_image_extent.width,
                capabilities.max_image_extent.height,
            ),
            width,
            height,
        );

        let image_count = resolve_swapchain_image_count(
            present_mode,
            capabilities.min_image_count,
            capabilities.max_image_count,
        );

        let queue_family_index = gpu.families.graphics;
        let queue_family_indices = [queue_family_index];

        // 以表面声明的合成能力为准：请求预乘但不受支持时回退为不透明，
        // 上层无需再次判断能力。预乘合成才能让 DWM 材质透过客户区。
        let composite_alpha = config.composite_alpha.resolve(
            capabilities
                .supported_composite_alpha
                .contains(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED),
        );

        // `VK_EXT_swapchain_maintenance1` 允许指定交换链尺寸与表面不匹配时的缩放行为，
        // 且该行为必须在表面声明的支持范围内，因此需先查询缩放能力。
        // 平台硬限制：预乘 alpha 合成与呈现缩放不能共存，透明模式下不得提交缩放参数。
        let mut scaling_info = if has_maintenance1 && composite_alpha.allows_present_scaling() {
            surface
                .present_scaling_capabilities(gpu, present_mode)
                .and_then(|caps| {
                    resolve_present_scaling_info(
                        has_maintenance1,
                        composite_alpha,
                        caps.supported_present_scaling,
                        caps.supported_present_gravity_x,
                        caps.supported_present_gravity_y,
                        config.resize,
                        config.present_gravity,
                    )
                })
        } else {
            None
        };

        let image_usage = resolve_swapchain_image_usage(capabilities.supported_usage_flags);
        let supports_transfer_src = image_usage.contains(vk::ImageUsageFlags::TRANSFER_SRC);
        let mut create_info = vk::SwapchainCreateInfoKHR::default()
            .surface(surface.handle())
            .min_image_count(image_count)
            .image_format(chosen.format)
            .image_color_space(chosen.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(image_usage)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .queue_family_indices(&queue_family_indices)
            .pre_transform(capabilities.current_transform)
            .composite_alpha(composite_alpha_flag(composite_alpha))
            .present_mode(present_mode)
            .clipped(true)
            // 将旧交换链移交驱动以复用呈现资源，而非先销毁表面。
            .old_swapchain(old_swapchain);
        if let Some(info) = scaling_info.as_mut() {
            create_info = create_info.push_next(info);
        }

        let khr_swapchain = ash::khr::swapchain::Device::new(&gpu.instance, &gpu.device);
        // SAFETY: 表面与设备属于同一 Vulkan 实例。
        let swapchain = unsafe { khr_swapchain.create_swapchain(&create_info, None) }
            .map_err(GpuError::from)?;

        // 图像由交换链拥有；此处仅为其创建视图。
        // SAFETY: 交换链刚刚创建完成。
        let images =
            unsafe { khr_swapchain.get_swapchain_images(swapchain) }.map_err(GpuError::from)?;

        let mut views = Vec::with_capacity(images.len());
        for image in &images {
            // SAFETY: 图像属于本交换链。
            let view = unsafe {
                gpu.device.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(*image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(chosen.format)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .base_mip_level(0)
                                .level_count(1)
                                .base_array_layer(0)
                                .layer_count(1),
                        ),
                    None,
                )
            }
            .map_err(GpuError::from)?;
            views.push(view);
        }

        // 每个在飞帧对应一个“图像就绪”信号量。
        let pool_size = gpu.frames_in_flight().max(1);
        let mut acquire_semaphores = Vec::with_capacity(pool_size as usize);
        for _ in 0..pool_size {
            // SAFETY: 设备生命周期长于交换链。
            let semaphore = unsafe {
                gpu.device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(GpuError::from)?
            };
            acquire_semaphores.push(semaphore);
        }

        // 每张交换链图像对应一个“渲染完成”信号量。数量必须匹配图像总数而非在飞帧数：
        // 该信号量描述的是*该图像*在呈现引擎中保持占用的生命周期。
        let mut render_finished_semaphores = Vec::with_capacity(images.len());
        for _ in 0..render_finished_slot_count(images.len()) {
            // SAFETY: 设备生命周期长于交换链。
            let semaphore = unsafe {
                gpu.device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(GpuError::from)?
            };
            render_finished_semaphores.push(semaphore);
        }

        // 低延迟呈现路径同时需要三项条件：`VK_KHR_present_wait` 扩展、其依赖的
        // `VK_KHR_present_id`，以及对应的 `presentWait`/`presentId` 特性。
        // 仅检查扩展名而不检查特性会在未启用特性时调用 `vkWaitForPresentKHR`，触发非法用法。
        let has_present_wait = gpu
            .enabled_device_extensions
            .iter()
            .any(|name| name == "VK_KHR_present_wait")
            && gpu
                .enabled_device_extensions
                .iter()
                .any(|name| name == "VK_KHR_present_id")
            && gpu.features.present_wait
            && gpu.features.present_id;

        let swapchain_image_count = images.len();
        Ok(Self {
            swapchain,
            khr_swapchain,
            images,
            views,
            acquire_semaphores,
            render_finished_semaphores,
            next_semaphore: 0,
            format: chosen.format,
            supports_transfer_src,
            color_space: chosen.color_space,
            composite_alpha,
            sync_mode: config.sync_mode,
            present_mode: present_mode_from_vk(present_mode),
            next_index: 0,
            acquired: None,
            extent: {
                crate::breadcrumb::GpuPhaseBreadcrumb::set_extent(extent.width, extent.height);
                (extent.width, extent.height)
            },
            next_present_id: 1,
            last_presented_id: 0,
            wait_for_present: should_wait_for_present(
                config.sync_mode,
                config.wait_for_present,
                has_present_wait,
                present_mode,
            ),
            has_present_wait,
            has_maintenance1,
            present_timeouts: 0,
            consecutive_timeouts: 0,
            skip_present_wait_once: false,
            used_on_queue: false,
            has_incremental_present: gpu
                .enabled_device_extensions
                .iter()
                .any(|name| name == "VK_KHR_incremental_present"),
            preserves_contents: true,
            damage_ring: crate::damage::SwapchainDamageRing::new(
                swapchain_image_count,
                (extent.width, extent.height),
            ),
            backend: crate::win32_dcomp::SwapchainBackend::VulkanKhr,
            #[cfg(windows)]
            win32_dcomp: None,
        })
    }

    /// 交换链图像使用的像素格式。
    #[must_use]
    pub const fn format(&self) -> vk::Format {
        self.format
    }

    /// 当前交换链激活的呈像后端类型。
    #[must_use]
    pub const fn backend(&self) -> crate::win32_dcomp::SwapchainBackend {
        self.backend
    }

    /// 当前交换链是否激活了硬件 `Win32DComp` 后端。
    #[must_use]
    pub const fn is_win32_dcomp_active(&self) -> bool {
        self.backend.is_win32_dcomp()
    }

    /// 获取可跨重建稳定持有的 DirectComposition visual 同步控制器（仅 `Win32DComp` 激活时返回 `Some`）。
    #[must_use]
    pub fn dcomp_controller(
        &self,
    ) -> Option<std::sync::Arc<crate::win32_dcomp::Win32DCompVisualController>> {
        #[cfg(windows)]
        {
            return self
                .win32_dcomp
                .as_ref()
                .map(crate::win32_dcomp::platform::Win32DCompBackend::controller);
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// 设置 DirectComposition visual 偏移并立即 `Commit()`（非 `Win32DComp` 后端返回 `false`）。
    pub fn set_visual_offset(&mut self, dx: f32, dy: f32) -> bool {
        self.dcomp_controller()
            .is_some_and(|ctrl| ctrl.set_offset(dx, dy))
    }

    /// 设置 DirectComposition visual 不透明度并立即 `Commit()`（非 `Win32DComp` 后端返回 `false`）。
    pub fn set_visual_opacity(&mut self, opacity: f32) -> bool {
        self.dcomp_controller()
            .is_some_and(|ctrl| ctrl.set_opacity(opacity))
    }

    /// 交换链呈现使用的色彩空间。
    #[must_use]
    pub const fn color_space(&self) -> vk::ColorSpaceKHR {
        self.color_space
    }

    /// 创建交换链时实际采用的合成方式。
    ///
    /// 请求预乘但表面不支持时，这里会报告已回退的不透明合成。
    #[must_use]
    pub const fn composite_alpha(&self) -> CompositeAlphaMode {
        self.composite_alpha
    }

    /// 创建交换链时请求的呈现同步策略。
    #[must_use]
    pub const fn sync_mode(&self) -> PresentSyncMode {
        self.sync_mode
    }

    /// 交换链当前实际采用的 Vulkan 呈现模式。
    #[must_use]
    pub const fn present_mode(&self) -> PresentMode {
        self.present_mode
    }

    /// 当前交换链是否启用了 `VK_KHR_present_wait` 步调等待。
    #[must_use]
    pub const fn wait_for_present_enabled(&self) -> bool {
        self.wait_for_present
    }

    /// 判定运行期目标同步策略相对当前交换链是否需要下一帧重建。
    ///
    /// 同模式切换（例如 `Auto` 下常规与交互预算切换）返回 `false`；
    /// 同步策略变更时返回 `true`。
    #[must_use]
    pub const fn needs_recreate_for_sync_mode(&self, target: PresentSyncMode) -> bool {
        self.sync_mode.needs_swapchain_recreate(target)
    }

    /// 当前交换链尺寸。
    #[must_use]
    pub const fn extent(&self) -> (u32, u32) {
        self.extent
    }

    /// 当前交换链持有的图像数量。
    #[must_use]
    pub fn image_count(&self) -> u32 {
        u32::try_from(self.images.len()).unwrap_or(u32::MAX)
    }

    /// 是否已启用 `VK_KHR_incremental_present` 扩展以透传 `VkPresentRegionsKHR`。
    #[must_use]
    pub const fn has_incremental_present(&self) -> bool {
        self.has_incremental_present
    }

    /// 当前交换链是否声明保留历史图像像素内容。
    #[must_use]
    pub const fn preserves_contents(&self) -> bool {
        self.preserves_contents
    }

    /// 覆写 WSI 后端内容保真能力声明（不支持保真时安全降级回全帧重绘）。
    pub fn set_preserves_contents(&mut self, preserves: bool) {
        self.preserves_contents = preserves;
        if !preserves {
            self.damage_ring.invalidate_all();
        }
    }

    /// 只读访问本交换链的每图脏区历史环。
    #[must_use]
    pub const fn damage_ring(&self) -> &crate::damage::SwapchainDamageRing {
        &self.damage_ring
    }

    /// 可变访问本交换链的每图脏区历史环。
    pub fn damage_ring_mut(&mut self) -> &mut crate::damage::SwapchainDamageRing {
        &mut self.damage_ring
    }

    /// 记录本帧脏区并解析指定交换链图像的局部/全帧渲染计划。
    #[must_use]
    pub fn plan_image_damage(
        &mut self,
        image_index: u32,
        frame_damage: Option<crate::damage::DamageRect>,
        mut guards: crate::damage::PartialRedrawGuards,
    ) -> crate::damage::PartialRedrawPlan {
        guards.wsi_preserves_contents = guards.wsi_preserves_contents && self.preserves_contents;
        self.damage_ring.record_frame_damage(frame_damage);
        self.damage_ring
            .plan_image_render(image_index, self.extent, guards)
    }

    /// 标记指定交换链图像已完成本帧渲染并消费其累积脏区。
    pub fn commit_image_rendered(&mut self, image_index: u32) {
        self.damage_ring.commit_rendered(image_index);
    }

    /// 导出供显存盘点使用的交换链几何与估算显存元数据。
    #[must_use]
    pub fn vram_meta(&self) -> crate::vram_inventory::SwapchainVramMeta {
        crate::vram_inventory::SwapchainVramMeta {
            width: self.extent.0,
            height: self.extent.1,
            image_count: self.image_count(),
            format: self.format,
            estimated_bytes: self.estimated_vram_bytes(),
        }
    }

    /// 当前交换链全部图像占用的估算显存字节数（`width × height × bpp × image_count`）。
    #[must_use]
    pub fn estimated_vram_bytes(&self) -> u64 {
        let bpp: u64 = match self.format {
            vk::Format::R16G16B16A16_SFLOAT | vk::Format::R16G16B16A16_UNORM => 8,
            _ => 4,
        };
        u64::from(self.extent.0)
            .saturating_mul(u64::from(self.extent.1))
            .saturating_mul(bpp)
            .saturating_mul(u64::from(self.image_count()))
    }

    /// 是否已启用 `VK_EXT_swapchain_maintenance1` 及其特性。
    ///
    /// 启用后可向操作系统提交呈现围栏并指定呈现缩放行为。
    #[must_use]
    pub const fn has_maintenance1(&self) -> bool {
        self.has_maintenance1
    }

    /// 未能按时上屏的呈现超时次数。
    ///
    /// 非零计数通常意味着窗口未按预期参与合成——帧循环仍在运行，但图像并未真正显示。
    #[must_use]
    pub const fn present_timeouts(&self) -> u32 {
        self.present_timeouts
    }

    /// 按新表面尺寸重建交换链，并将旧交换链移交驱动以复用资源。
    ///
    /// 重建前先等待设备空闲：替换期间旧交换链的图像不得处于在飞状态。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn recreate(
        &mut self,
        gpu: &Gpu,
        surface: &Surface,
        width: u32,
        height: u32,
        config: &PresentConfig,
    ) -> Result<(), GpuError> {
        crate::breadcrumb::GpuPhaseBreadcrumb::set_extent(width, height);
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainRecreateBegin,
        );
        #[cfg(windows)]
        if let Some(dcomp) = self.win32_dcomp.as_mut() {
            dcomp.resize(gpu, width, height)?;
            let (render_image, render_view) = dcomp.render_image_and_view()?;
            self.images = vec![render_image];
            self.views = vec![render_view];
            self.extent = dcomp.extent();
            self.acquired = None;
            self.damage_ring = crate::damage::SwapchainDamageRing::new(1, self.extent);
            crate::breadcrumb::GpuPhaseBreadcrumb::set_extent(self.extent.0, self.extent.1);
            crate::breadcrumb::GpuPhaseBreadcrumb::record(
                crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainRecreateEnd,
            );
            return Ok(());
        }
        gpu.wait_idle();
        let mut replacement = Self::with_old(gpu, surface, width, height, config, self.swapchain)?;
        // 继承旧交换链的 WSI 保真降级标志与局部重绘面积阈值，防止缩放重建覆盖配置。
        replacement.preserves_contents = self.preserves_contents;
        replacement
            .damage_ring
            .set_max_area_ratio(self.damage_ring.max_area_ratio());
        // 窗口仍在拖拽期间合成器可能丢弃呈现请求，下一帧不得阻塞等待。
        replacement.skip_present_wait_once = true;
        let mut old = core::mem::replace(self, replacement);
        // 上方 `gpu.wait_idle()` 已确保旧交换链队列引用全部退役，避免在 `destroy` 中重复等待。
        old.mark_queue_idled();
        old.destroy(gpu);
        crate::breadcrumb::GpuPhaseBreadcrumb::set_extent(self.extent.0, self.extent.1);
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainRecreateEnd,
        );
        Ok(())
    }

    /// 获取下一张待绘制的交换链图像。
    ///
    /// 返回 [`Self::views`] 中的索引、目标图像视图以及图像就绪信号量。
    /// 调用方随后须呈现同一索引，且渲染提交在访问图像前须等待该信号量。
    ///
    /// 为兼容早期调用方，表面过期会作为错误返回；新代码请使用 [`Self::acquire_outcome`]，
    /// 它会将其报告为 [`AcquireOutcome::OutOfDate`]。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含表面丢失）。
    /// 当前交换链图像是否支持 `TRANSFER_SRC` 直接拷图。
    #[must_use]
    pub const fn supports_transfer_src(&self) -> bool {
        self.supports_transfer_src
    }

    pub fn acquire(&mut self, timeout_ns: u64) -> Result<AcquiredImage, GpuError> {
        match self.acquire_outcome(timeout_ns)? {
            AcquireOutcome::Ready { image, .. } => Ok(image),
            AcquireOutcome::OutOfDate => Err(GpuError::Vulkan(vk::Result::ERROR_OUT_OF_DATE_KHR)),
        }
    }

    /// 获取下一张交换链图像，并将表面过期作为正常状态分支返回。
    ///
    /// `VK_ERROR_OUT_OF_DATE_KHR` 并非失败：表示窗口已缩放需重建交换链，
    /// 调用方可紧接着调用 [`Self::recreate`] 继续运行。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含表面丢失）。
    pub fn acquire_outcome(&mut self, timeout_ns: u64) -> Result<AcquireOutcome, GpuError> {
        // 信号量取自轮转池：二值信号量同时仅能承载一个待消费信号，槽位仅在前一帧消费后复用。
        let semaphore = self.acquire_semaphores[self.next_semaphore];
        #[cfg(windows)]
        if let Some(dcomp) = self.win32_dcomp.as_mut() {
            dcomp.signal_acquire_semaphore(semaphore)?;
            self.next_semaphore = (self.next_semaphore + 1) % self.acquire_semaphores.len();
            self.next_index = 0;
            self.acquired = Some(0);
            self.used_on_queue = true;
            return Ok(AcquireOutcome::Ready {
                image: AcquiredImage {
                    index: 0,
                    view: self.views[0],
                    available: semaphore,
                    image: self.images[0],
                    format: self.format,
                    supports_transfer_src: self.supports_transfer_src,
                    composite_alpha: self.composite_alpha,
                    render_finished: self.render_finished_semaphores[0],
                },
                suboptimal: false,
            });
        }
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainAcquireBegin,
        );
        // SAFETY: 交换链属于当前设备。
        let raw = unsafe {
            self.khr_swapchain.acquire_next_image(
                self.swapchain,
                timeout_ns,
                semaphore,
                vk::Fence::null(),
            )
        };
        let status = classify_acquire(raw).map_err(GpuError::from)?;
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainAcquireEnd,
        );
        match status {
            AcquireStatus::OutOfDate => {
                // 信号量未被触发，因此该槽位未消耗：下次尝试可继续复用。
                self.acquired = None;
                Ok(AcquireOutcome::OutOfDate)
            }
            AcquireStatus::Ready { index, suboptimal } => {
                self.next_semaphore = (self.next_semaphore + 1) % self.acquire_semaphores.len();
                self.next_index = index;
                self.acquired = Some(index);
                self.used_on_queue = true;
                let view = self.views[index as usize];
                // 该信号量绑定于此图像：仅当同一图像再次被获取后才会重新触发。
                let slot = render_finished_slot(index, self.render_finished_semaphores.len());
                Ok(AcquireOutcome::Ready {
                    image: AcquiredImage {
                        index,
                        view,
                        available: semaphore,
                        image: self.images[index as usize],
                        format: self.format,
                        supports_transfer_src: self.supports_transfer_src,
                        composite_alpha: self.composite_alpha,
                        render_finished: self.render_finished_semaphores[slot],
                    },
                    suboptimal,
                })
            }
        }
    }

    /// 呈现已获取的图像，并等待渲染器完成绘制。
    ///
    /// `render_finished` 由渲染器帧提交触发；呈现操作等待它以确保屏幕绝不显示半绘帧。
    ///
    /// 表面过期在此并非致命错误：请使用 [`Self::present_outcome`] 判断是否需要重建交换链。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含表面丢失）。
    pub fn present(
        &mut self,
        gpu: &Gpu,
        index: u32,
        render_finished: vk::Semaphore,
    ) -> Result<(), GpuError> {
        self.present_outcome(gpu, index, render_finished)
            .map(|_| ())
    }

    /// 呈现已获取的图像，并将过期或次优状态作为正常结果返回。
    ///
    /// `VK_ERROR_OUT_OF_DATE_KHR` 与 `VK_SUBOPTIMAL_KHR` 表示下一帧前需重建交换链，而非帧失败。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含表面丢失）。
    pub fn present_outcome(
        &mut self,
        gpu: &Gpu,
        index: u32,
        render_finished: vk::Semaphore,
    ) -> Result<PresentOutcome, GpuError> {
        self.present_outcome_with_damage(gpu, index, render_finished, None)
    }

    /// 呈现已获取的图像，并在驱动支持 `VK_KHR_incremental_present` 时透传局部脏区提示。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含表面丢失）。
    pub fn present_outcome_with_damage(
        &mut self,
        gpu: &Gpu,
        index: u32,
        render_finished: vk::Semaphore,
        damage: Option<crate::damage::DamageRect>,
    ) -> Result<PresentOutcome, GpuError> {
        #[cfg(windows)]
        if let Some(dcomp) = self.win32_dcomp.as_mut() {
            let outcome = dcomp.present(gpu, render_finished)?;
            self.acquired = None;
            return Ok(outcome);
        }
        let swapchains = [self.swapchain];
        // 呈现信息接收的是图像索引，而非图像句柄本身。
        let indices = [index];
        // 当前 ash 版本中 `PresentInfoKHR` 为普通结构体：可直接写入指针字段。
        // 呈现操作等待渲染器完成本帧绘制。
        let wait_semaphores = [render_finished];

        // `VK_KHR_present_wait` 使用单调递增的非零标识符标识本次呈现；
        // 该值由应用指定，且须严格大于同一交换链此前传入的所有标识符。
        let present_id = self.next_present_id;
        let present_ids = [present_id];
        let present_id_struct = vk::PresentIdKHR {
            s_type: vk::StructureType::PRESENT_ID_KHR,
            p_next: core::ptr::null(),
            swapchain_count: 1,
            p_present_ids: present_ids.as_ptr(),
            _marker: core::marker::PhantomData,
        };
        let mut p_next = if self.has_present_wait {
            &present_id_struct as *const vk::PresentIdKHR as *const core::ffi::c_void
        } else {
            core::ptr::null()
        };

        // 可选透传 `VK_KHR_incremental_present` 脏区提示；不支持该扩展的驱动（含 Lavapipe）自动跳过。
        let clamped_damage = damage
            .map(|rect| rect.clamp_to_extent(self.extent.0, self.extent.1))
            .filter(|rect| !rect.is_empty());
        let rect_layer = clamped_damage
            .map(crate::damage::DamageRect::to_vk_rect_layer)
            .unwrap_or_default();
        let present_region = vk::PresentRegionKHR {
            rectangle_count: u32::from(clamped_damage.is_some()),
            p_rectangles: &rect_layer,
            _marker: core::marker::PhantomData,
        };
        let present_regions_struct = vk::PresentRegionsKHR {
            s_type: vk::StructureType::PRESENT_REGIONS_KHR,
            p_next,
            swapchain_count: 1,
            p_regions: &present_region,
            _marker: core::marker::PhantomData,
        };
        if self.has_incremental_present && clamped_damage.is_some() {
            p_next =
                &present_regions_struct as *const vk::PresentRegionsKHR as *const core::ffi::c_void;
        }

        let present_info = vk::PresentInfoKHR {
            s_type: vk::StructureType::PRESENT_INFO_KHR,
            p_next,
            wait_semaphore_count: 1,
            p_wait_semaphores: wait_semaphores.as_ptr(),
            swapchain_count: 1,
            p_swapchains: swapchains.as_ptr(),
            p_image_indices: indices.as_ptr(),
            p_results: core::ptr::null_mut(),
            _marker: core::marker::PhantomData,
        };
        crate::breadcrumb::GpuPhaseBreadcrumb::set_extent(self.extent.0, self.extent.1);
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainPresentBegin,
        );
        // SAFETY: 交换链与图像均属于当前设备；持图形队列互斥锁避免与共享设备上的提交并发竞争。
        self.used_on_queue = true;
        let result = unsafe {
            let _queue_guard = gpu.lock_graphics_queue();
            self.khr_swapchain
                .queue_present(gpu.graphics_queue, &present_info)
        };
        self.acquired = None;
        // `queue_present` 通过返回值报告次优状态，通过错误码报告过期状态。
        // 两者均非帧失败，仅意味着“重建交换链”。
        let mut outcome = classify_present(result).map_err(GpuError::from)?;
        // 当呈现已报告交换链过期时，图像并未上屏，继续等待只会白白耗尽超时。
        let out_of_date = matches!(result, Err(vk::Result::ERROR_OUT_OF_DATE_KHR));

        if self.has_present_wait {
            // 同一交换链的呈现标识符必须保持严格递增。
            self.next_present_id += 1;
            let prev_presented_id = self.last_presented_id;
            if !out_of_date {
                self.last_presented_id = present_id;
            }
            // 重建后的首帧从不等待：合成器可能仍持有旧交换链。
            let skip_wait = core::mem::take(&mut self.skip_present_wait_once);
            if let Some(wait_id) = present_wait_target_id(
                self.wait_for_present,
                out_of_date,
                skip_wait,
                prev_presented_id,
            ) {
                // 等待上一帧（`prev_presented_id`）真正上屏而非本帧：保持 `frames_in_flight = 2`
                // 流水线重叠，避免刚提交完本帧就同步阻塞把双缓冲退化为单帧串行锁步。
                //
                // 等待**有界**：对于未参与合成、被遮挡或最小化的窗口，超时仅表示
                // “本帧未实际显示”，属于偶发抖动而非致命错误。
                // SAFETY: 交换链仍存活且 `wait_id` 此前已成功传入同一交换链的 `queue_present`。
                let waited = unsafe {
                    ash::khr::present_wait::Device::new(&gpu.instance, &gpu.device)
                        .wait_for_present(self.swapchain, wait_id, PRESENT_WAIT_TIMEOUT_NS)
                };
                match waited {
                    Ok(()) => {
                        self.consecutive_timeouts = 0;
                    }
                    Err(vk::Result::TIMEOUT) => {
                        self.present_timeouts += 1;
                        self.consecutive_timeouts += 1;
                        if self.consecutive_timeouts >= PRESENT_WAIT_GIVE_UP_AFTER {
                            // 窗口未被合成。继续等待永不发生的呈现会给每帧增加完整超时，
                            // 因此自动关闭低延迟等待路径。
                            self.wait_for_present = false;
                            self.consecutive_timeouts = 0;
                        }
                    }
                    // 交换链已不再匹配表面：触发重建而非判为帧失败。
                    Err(vk::Result::ERROR_OUT_OF_DATE_KHR) | Err(vk::Result::SUBOPTIMAL_KHR) => {
                        outcome = PresentOutcome::Recreate;
                    }
                    // 表面本身已丢失：无法再进行任何呈现，保持为硬错误。
                    Err(vk::Result::ERROR_SURFACE_LOST_KHR) => {
                        return Err(GpuError::Vulkan(vk::Result::ERROR_SURFACE_LOST_KHR));
                    }
                    Err(error) => return Err(GpuError::from(error)),
                }
            }
        }
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainPresentEnd,
        );
        Ok(outcome)
    }

    /// 声明调用方已显式完成图形/呈现队列空闲等待，后续 [`Self::destroy`] 无需重复阻塞。
    pub const fn mark_queue_idled(&mut self) {
        self.used_on_queue = false;
    }

    /// 判断销毁交换链前是否仍需主动等待图形/呈现队列空闲。
    #[must_use]
    pub const fn needs_queue_wait_on_destroy(&self) -> bool {
        self.used_on_queue
    }

    /// 销毁交换链及其所有图像视图与同步信号量。
    ///
    /// 若本交换链已参与过队列获取或呈现且调用方尚未同步队列空闲，此处自动执行
    /// [`Gpu::wait_graphics_queue_idle`]，从根本上杜绝在队列仍引用信号量或交换链图像时
    /// 销毁资源（`VUID-vkDestroySemaphore-semaphore-05149` /
    /// `VUID-vkDestroySwapchainKHR-swapchain-01282`）。
    pub fn destroy(self, gpu: &Gpu) {
        if self.used_on_queue {
            gpu.wait_graphics_queue_idle();
        }
        #[cfg(windows)]
        let has_dcomp = self.win32_dcomp.is_some();
        #[cfg(not(windows))]
        let has_dcomp = false;
        #[cfg(windows)]
        if let Some(dcomp) = self.win32_dcomp {
            dcomp.destroy(gpu);
        }
        // SAFETY: 图形/呈现队列已空闲，视图、信号量与交换链均不再被任何队列批次引用。
        unsafe {
            for semaphore in &self.acquire_semaphores {
                gpu.device.destroy_semaphore(*semaphore, None);
            }
            for semaphore in &self.render_finished_semaphores {
                gpu.device.destroy_semaphore(*semaphore, None);
            }
            if !has_dcomp {
                for view in &self.views {
                    gpu.device.destroy_image_view(*view, None);
                }
                self.khr_swapchain.destroy_swapchain(self.swapchain, None);
            }
        }
    }
}

/// 将合成方式映射为 Vulkan 标志位。
fn composite_alpha_flag(mode: CompositeAlphaMode) -> vk::CompositeAlphaFlagsKHR {
    match mode {
        CompositeAlphaMode::Opaque => vk::CompositeAlphaFlagsKHR::OPAQUE,
        CompositeAlphaMode::PreMultiplied => vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
    }
}

/// 将零依赖的 [`PresentGravityAxis`] 映射为 Vulkan `VkPresentGravityFlagsEXT`。
const fn vk_present_gravity(axis: PresentGravityAxis) -> vk::PresentGravityFlagsEXT {
    match axis {
        PresentGravityAxis::Min => vk::PresentGravityFlagsEXT::MIN,
        PresentGravityAxis::Max => vk::PresentGravityFlagsEXT::MAX,
    }
}

/// 校验并解析单个轴向的呈现重力标志：优先命中请求值，不支持时安全降级为 `MIN`，两者皆不支持则返回 `None`。
fn resolve_gravity_axis(
    requested: vk::PresentGravityFlagsEXT,
    supported: vk::PresentGravityFlagsEXT,
) -> Option<vk::PresentGravityFlagsEXT> {
    if supported.contains(requested) {
        Some(requested)
    } else if supported.contains(vk::PresentGravityFlagsEXT::MIN) {
        Some(vk::PresentGravityFlagsEXT::MIN)
    } else {
        None
    }
}

/// 根据设备维护扩展能力、合成模式与呈现配置构建缩放扩展参数。
///
/// 当缺少 `VK_EXT_swapchain_maintenance1`、合成模式禁止缩放（例如 `PreMultiplied`——
/// 注意：`PreMultiplied` 下 `PresentGravity` 不生效），或表面不支持请求的重力轴向组合时返回 `None`，
/// 调用方直接跳过挂载 `SwapchainPresentScalingCreateInfoEXT`，实现零报错优雅降级。
fn resolve_present_scaling_info(
    has_maintenance1: bool,
    composite_alpha: CompositeAlphaMode,
    supported_present_scaling: vk::PresentScalingFlagsEXT,
    supported_present_gravity_x: vk::PresentGravityFlagsEXT,
    supported_present_gravity_y: vk::PresentGravityFlagsEXT,
    resize: ResizeBehaviour,
    present_gravity: PresentGravity,
) -> Option<vk::SwapchainPresentScalingCreateInfoEXT<'static>> {
    if !has_maintenance1 || !composite_alpha.allows_present_scaling() {
        return None;
    }
    match resize {
        ResizeBehaviour::Stretch
            if supported_present_scaling.contains(vk::PresentScalingFlagsEXT::STRETCH) =>
        {
            Some(
                vk::SwapchainPresentScalingCreateInfoEXT::default()
                    .scaling_behavior(vk::PresentScalingFlagsEXT::STRETCH),
            )
        }
        ResizeBehaviour::OneToOne
            if supported_present_scaling.contains(vk::PresentScalingFlagsEXT::ONE_TO_ONE) =>
        {
            let gravity_x = resolve_gravity_axis(
                vk_present_gravity(present_gravity.x),
                supported_present_gravity_x,
            )?;
            let gravity_y = resolve_gravity_axis(
                vk_present_gravity(present_gravity.y),
                supported_present_gravity_y,
            )?;
            // 绝不拉伸旧图像：按当前已校验呈现重力锚定在对应边角，由新帧填充窗口其余区域。
            Some(
                vk::SwapchainPresentScalingCreateInfoEXT::default()
                    .scaling_behavior(vk::PresentScalingFlagsEXT::ONE_TO_ONE)
                    .present_gravity_x(gravity_x)
                    .present_gravity_y(gravity_y),
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::vk;

    #[test]
    fn the_swapchain_requires_the_surface_extensions() {
        // 完整呈现栈：表面、交换链以及启用低延迟呈现模式的维护扩展。
        let extensions = vec![
            "VK_KHR_surface".to_string(),
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
        ];
        assert!(crate::swapchain::is_supported(&extensions));

        // 缺少交换链扩展时呈现栈不完整。
        let incomplete = vec!["VK_KHR_surface".to_string()];
        assert!(!crate::swapchain::is_supported(&incomplete));
    }

    /// 缺少实例扩展必须是可诊断的错误而非 abort：
    /// 当 `vkCreateWin32SurfaceKHR` 无法解析时，ash 加载器会在
    /// 不可展开的函数内部 panic。
    #[cfg(windows)]
    #[test]
    fn new_win32_reports_missing_instance_extensions() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            // 无 GPU 时，只能校验上面的纯逻辑断言。
            return;
        };
        // 无头测试设备完全不请求 surface 扩展，因此该检查必须在
        // ash 尝试加载函数指针之前触发。
        assert!(
            matches!(
                Surface::new_win32(&gpu, 0),
                Err(GpuError::UnsupportedFeatures(_))
            ),
            "a missing instance extension must be an error, not an abort"
        );
        gpu.destroy();
    }

    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[test]
    fn new_wayland_reports_missing_instance_extensions() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        // 无头测试设备未启用 Wayland 表面扩展，必须在调用 ash 加载器前返回可诊断错误。
        assert!(
            matches!(
                unsafe { Surface::new_wayland(&gpu, core::ptr::null_mut(), core::ptr::null_mut()) },
                Err(GpuError::UnsupportedFeatures(_))
            ),
            "a missing Wayland instance extension must return UnsupportedFeatures"
        );
        gpu.destroy();
    }

    #[test]
    fn surface_format_negotiation_prefers_bgra8_and_falls_back_to_rgba8() {
        let bgra = vk::SurfaceFormatKHR {
            format: vk::Format::B8G8R8A8_SRGB,
            color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
        };
        let rgba = vk::SurfaceFormatKHR {
            format: vk::Format::R8G8B8A8_SRGB,
            color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
        };
        let unorm = vk::SurfaceFormatKHR {
            format: vk::Format::B8G8R8A8_UNORM,
            color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
        };

        // 两者都在时优先命中 `B8G8R8A8_SRGB`（即使 `R8G8B8A8_SRGB` 排在前面）。
        assert_eq!(select_surface_format(&[rgba, bgra]), Some(bgra));
        // 仅暴露 `R8G8B8A8_SRGB` 时优雅回退。
        assert_eq!(select_surface_format(&[unorm, rgba]), Some(rgba));
        // 两者都缺失时返回 `None`。
        assert_eq!(select_surface_format(&[unorm]), None);
    }

    #[test]
    fn swapchain_image_usage_enables_transfer_src_only_when_supported() {
        let without = resolve_swapchain_image_usage(
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST,
        );
        assert!(without.contains(vk::ImageUsageFlags::COLOR_ATTACHMENT));
        assert!(without.contains(vk::ImageUsageFlags::TRANSFER_DST));
        assert!(!without.contains(vk::ImageUsageFlags::TRANSFER_SRC));

        let with = resolve_swapchain_image_usage(
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::TRANSFER_SRC,
        );
        assert!(with.contains(vk::ImageUsageFlags::TRANSFER_SRC));
    }

    #[test]
    fn the_swapchain_uses_the_renderers_colour_format() {
        // 交换链图像用作渲染器的颜色附件，格式必须与图形管线一致；通道顺序不同会导致红蓝反转。
        assert_eq!(
            crate::pipeline::COLOR_FORMAT,
            vk::Format::B8G8R8A8_SRGB,
            "the swapchain must match the pipeline's attachment format"
        );
    }

    /// 最低延迟呈现模式拥有独立扩展与枚举值：`1000111000` 是
    /// `VK_PRESENT_MODE_SHARED_DEMAND_REFRESH_KHR`，并非 latest-ready 模式；
    /// 且 `Auto` 全平台优先 `MAILBOX_KHR`，仅在缺失 `MAILBOX_KHR` 时按平台无撕裂边界回退。
    #[test]
    fn fifo_latest_ready_maps_to_the_extension_present_mode() {
        // 表面支持 MAILBOX 时，Auto（无论请求 Mailbox 还是旧入口 FifoLatestReady）始终优先 MAILBOX。
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, true, true, true, false),
            vk::PresentModeKHR::MAILBOX
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, true, true, true, true),
            vk::PresentModeKHR::MAILBOX
        );
        assert_eq!(
            resolve_present_mode(PresentMode::FifoLatestReady, true, true, true, false),
            vk::PresentModeKHR::MAILBOX
        );

        // 表面缺失 MAILBOX 且不允许 Auto 回退 Immediate（Linux / 独占全屏）：
        // 命中 `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT`（1000361000，绝非 1000111000）。
        let latest_ready_vk = resolve_present_mode(PresentMode::Mailbox, true, false, true, false);
        assert_eq!(
            latest_ready_vk.as_raw(),
            1_000_361_000,
            "VK_PRESENT_MODE_FIFO_LATEST_READY_EXT"
        );
        assert_ne!(
            latest_ready_vk,
            vk::PresentModeKHR::from_raw(1_000_111_000),
            "1000111000 is VK_PRESENT_MODE_SHARED_DEMAND_REFRESH_KHR"
        );

        // Windows 窗口化（allow_auto_immediate = true）缺失 MAILBOX 时：
        // Immediate -> FifoLatestReady -> Fifo。
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, true, false, true, true),
            vk::PresentModeKHR::IMMEDIATE
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, true, false, false, true),
            PRESENT_MODE_FIFO_LATEST_READY
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, false, false, false, true),
            vk::PresentModeKHR::FIFO
        );

        // Linux Wayland / X11 与独占全屏（allow_auto_immediate = false）缺失 MAILBOX 时：
        // 严格跳过 Immediate，按 FifoLatestReady -> Fifo 回退。
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, false, false, true, false),
            vk::PresentModeKHR::FIFO
        );
        assert_eq!(
            resolve_present_mode(PresentMode::FifoLatestReady, false, false, true, false),
            vk::PresentModeKHR::FIFO
        );

        // StrictVSync：始终强制 FIFO。
        assert_eq!(
            resolve_present_mode(PresentMode::Fifo, true, true, true, true),
            vk::PresentModeKHR::FIFO
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Fifo, true, true, true, false),
            vk::PresentModeKHR::FIFO
        );

        // LowLatencyTearing：Immediate → Mailbox → Fifo（不受 allow_auto_immediate 影响）。
        assert_eq!(
            resolve_present_mode(PresentMode::Immediate, true, true, true, false),
            vk::PresentModeKHR::IMMEDIATE
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Immediate, true, true, false, false),
            vk::PresentModeKHR::MAILBOX
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Immediate, true, false, false, true),
            vk::PresentModeKHR::FIFO
        );

        // Vulkan 呈现模式反向映射供遥测使用。
        assert_eq!(
            present_mode_from_vk(PRESENT_MODE_FIFO_LATEST_READY),
            PresentMode::FifoLatestReady
        );
        assert_eq!(
            present_mode_from_vk(vk::PresentModeKHR::MAILBOX),
            PresentMode::Mailbox
        );
        assert_eq!(
            present_mode_from_vk(vk::PresentModeKHR::IMMEDIATE),
            PresentMode::Immediate
        );
        assert_eq!(
            present_mode_from_vk(vk::PresentModeKHR::FIFO),
            PresentMode::Fifo
        );
    }

    /// 穷举 `PresentSyncMode` × 平台无撕裂边界 × 表面能力（latest_ready / mailbox / immediate）全组合矩阵。
    #[test]
    fn present_sync_mode_surface_resolution_matrix() {
        // 平台默认策略边界：独占全屏在任何平台均禁止 Auto 回退 Immediate；窗口化仅 Windows 允许。
        assert!(!auto_allows_immediate_fallback(true));
        assert_eq!(auto_allows_immediate_fallback(false), cfg!(windows));

        for allow_auto_immediate in [false, true] {
            for latest in [false, true] {
                for mailbox in [false, true] {
                    for immediate in [false, true] {
                        // Auto: 全平台优先 Mailbox；不支持时 Windows 窗口化回退 Immediate -> FifoLatestReady -> Fifo，
                        // Linux / 独占全屏跳过 Immediate 回退 FifoLatestReady -> Fifo。
                        let auto_req = PresentMode::choose_for_sync(PresentSyncMode::Auto, latest);
                        assert_eq!(auto_req, PresentMode::Mailbox);
                        let auto_vk = resolve_present_mode(
                            auto_req,
                            latest,
                            mailbox,
                            immediate,
                            allow_auto_immediate,
                        );
                        let expected_auto = if mailbox {
                            vk::PresentModeKHR::MAILBOX
                        } else if allow_auto_immediate && immediate {
                            vk::PresentModeKHR::IMMEDIATE
                        } else if latest {
                            PRESENT_MODE_FIFO_LATEST_READY
                        } else {
                            vk::PresentModeKHR::FIFO
                        };
                        assert_eq!(
                            auto_vk, expected_auto,
                            "Auto mismatch for allow_auto_immediate={allow_auto_immediate}, latest={latest}, mailbox={mailbox}, immediate={immediate}"
                        );

                        // StrictVSync: 始终强制 FIFO
                        let strict_req =
                            PresentMode::choose_for_sync(PresentSyncMode::StrictVSync, latest);
                        let strict_vk = resolve_present_mode(
                            strict_req,
                            latest,
                            mailbox,
                            immediate,
                            allow_auto_immediate,
                        );
                        assert_eq!(strict_vk, vk::PresentModeKHR::FIFO);

                        // LowLatencyTearing: Immediate -> Mailbox -> Fifo
                        let tearing_req = PresentMode::choose_for_sync(
                            PresentSyncMode::LowLatencyTearing,
                            latest,
                        );
                        let tearing_vk = resolve_present_mode(
                            tearing_req,
                            latest,
                            mailbox,
                            immediate,
                            allow_auto_immediate,
                        );
                        let expected_tearing = if immediate {
                            vk::PresentModeKHR::IMMEDIATE
                        } else if mailbox {
                            vk::PresentModeKHR::MAILBOX
                        } else {
                            vk::PresentModeKHR::FIFO
                        };
                        assert_eq!(tearing_vk, expected_tearing);
                    }
                }
            }
        }
    }

    /// 实际选用 `MAILBOX_KHR` 时强制保障至少三缓冲，并在 `max_image_count > 0` 时严格遵守驱动上限。
    #[test]
    fn mailbox_swapchain_image_count_enforces_triple_buffering_within_surface_bounds() {
        // MAILBOX + 无上限（max_image_count == 0）：至少三缓冲。
        assert_eq!(
            resolve_swapchain_image_count(vk::PresentModeKHR::MAILBOX, 1, 0),
            3
        );
        assert_eq!(
            resolve_swapchain_image_count(vk::PresentModeKHR::MAILBOX, 2, 0),
            3
        );
        assert_eq!(
            resolve_swapchain_image_count(vk::PresentModeKHR::MAILBOX, 3, 0),
            4
        );

        // MAILBOX + 驱动声明上限（max_image_count > 0）：严格钳制，不违反 Vulkan 规范。
        assert_eq!(
            resolve_swapchain_image_count(vk::PresentModeKHR::MAILBOX, 1, 2),
            2
        );
        assert_eq!(
            resolve_swapchain_image_count(vk::PresentModeKHR::MAILBOX, 2, 3),
            3
        );
        assert_eq!(
            resolve_swapchain_image_count(vk::PresentModeKHR::MAILBOX, 3, 3),
            3
        );

        // 非 MAILBOX 模式维持 `(min_image_count + 1).max(2)` 并受 `max_image_count` 钳制。
        for mode in [
            vk::PresentModeKHR::FIFO,
            vk::PresentModeKHR::IMMEDIATE,
            PRESENT_MODE_FIFO_LATEST_READY,
        ] {
            assert_eq!(resolve_swapchain_image_count(mode, 1, 0), 2);
            assert_eq!(resolve_swapchain_image_count(mode, 2, 0), 3);
            assert_eq!(resolve_swapchain_image_count(mode, 2, 2), 2);
        }
    }

    #[test]
    fn present_wait_skips_non_vsync_modes_and_pipelines_previous_frame() {
        let vk_modes = [
            PRESENT_MODE_FIFO_LATEST_READY,
            vk::PresentModeKHR::MAILBOX,
            vk::PresentModeKHR::FIFO,
            vk::PresentModeKHR::IMMEDIATE,
        ];

        // Auto 与 LowLatencyTearing 均保持无阻塞提交，任何实际模式下都不开启 present_wait。
        for sync_mode in [PresentSyncMode::Auto, PresentSyncMode::LowLatencyTearing] {
            for vk_mode in vk_modes {
                assert!(!should_wait_for_present(sync_mode, true, true, vk_mode));
                assert!(!should_wait_for_present(sync_mode, false, true, vk_mode));
                assert!(!should_wait_for_present(sync_mode, true, false, vk_mode));
            }
        }

        // StrictVSync 仅在请求、设备支持且非 Mailbox/Immediate 时开启 present_wait。
        assert!(!should_wait_for_present(
            PresentSyncMode::StrictVSync,
            true,
            true,
            vk::PresentModeKHR::MAILBOX
        ));
        assert!(!should_wait_for_present(
            PresentSyncMode::StrictVSync,
            true,
            true,
            vk::PresentModeKHR::IMMEDIATE
        ));
        assert!(should_wait_for_present(
            PresentSyncMode::StrictVSync,
            true,
            true,
            vk::PresentModeKHR::FIFO
        ));
        assert!(should_wait_for_present(
            PresentSyncMode::StrictVSync,
            true,
            true,
            PRESENT_MODE_FIFO_LATEST_READY
        ));
        assert!(!should_wait_for_present(
            PresentSyncMode::StrictVSync,
            true,
            false,
            vk::PresentModeKHR::FIFO
        ));
        assert!(!should_wait_for_present(
            PresentSyncMode::StrictVSync,
            false,
            true,
            vk::PresentModeKHR::FIFO
        ));

        // 首帧尚未有前序呈现 ID（0）时不等待；后续帧等待前一帧上屏。
        assert_eq!(present_wait_target_id(true, false, false, 0), None);
        assert_eq!(present_wait_target_id(true, false, false, 1), Some(1));
        assert_eq!(present_wait_target_id(true, true, false, 2), None);
        assert_eq!(present_wait_target_id(true, false, true, 2), None);
    }

    /// 驱动的 `currentExtent` 是表面权威尺寸：相差 1 像素即可导致下一帧报告交换链过期。
    #[test]
    fn the_extent_prefers_the_drivers_current_extent() {
        let extent = resolve_extent((1920, 1080), (0, 0), (u32::MAX, u32::MAX), 800, 600);
        assert_eq!(extent.width, 1920);
        assert_eq!(extent.height, 1080);

        // `u32::MAX` 为“表面未指定固定尺寸”哨兵值，此时采用请求尺寸。
        let extent = resolve_extent((u32::MAX, u32::MAX), (0, 0), (u32::MAX, u32::MAX), 800, 600);
        assert_eq!(extent.width, 800);
        assert_eq!(extent.height, 600);

        // 将结果钳制在驱动允许的尺寸范围内。
        let extent = resolve_extent((10, 10), (100, 100), (200, 200), 800, 600);
        assert_eq!(extent.width, 100);
        assert_eq!(extent.height, 100);
    }

    /// 驱动异常报告 `min > max` 时钳制操作不得 panic。
    #[test]
    fn the_extent_clamp_survives_a_nonsensical_range() {
        let extent = resolve_extent((150, 150), (300, 300), (200, 200), 150, 150);
        assert_eq!(extent.width, 200);
        assert_eq!(extent.height, 200);
    }

    /// 表面过期是对重建交换链的请求，而非帧失败。
    #[test]
    fn present_and_acquire_outcomes_classify_correctly() {
        assert_eq!(classify_present(Ok(false)), Ok(PresentOutcome::Optimal));
        assert_eq!(classify_present(Ok(true)), Ok(PresentOutcome::Recreate));
        assert_eq!(
            classify_present(Err(vk::Result::ERROR_OUT_OF_DATE_KHR)),
            Ok(PresentOutcome::Recreate)
        );
        assert_eq!(
            classify_present(Err(vk::Result::SUBOPTIMAL_KHR)),
            Ok(PresentOutcome::Recreate)
        );
        // 表面丢失为致命错误：无法再继续呈现。
        assert!(classify_present(Err(vk::Result::ERROR_SURFACE_LOST_KHR)).is_err());

        assert_eq!(
            classify_acquire(Ok((3, false))),
            Ok(AcquireStatus::Ready {
                index: 3,
                suboptimal: false
            })
        );
        assert_eq!(
            classify_acquire(Ok((3, true))),
            Ok(AcquireStatus::Ready {
                index: 3,
                suboptimal: true
            })
        );
        assert_eq!(
            classify_acquire(Err(vk::Result::ERROR_OUT_OF_DATE_KHR)),
            Ok(AcquireStatus::OutOfDate)
        );
        assert!(classify_acquire(Err(vk::Result::ERROR_SURFACE_LOST_KHR)).is_err());
    }

    /// 渲染完成信号量绑定到交换链*图像*而非帧槽位。
    ///
    /// 所有图像共用一个全局信号量曾导致 `VUID-vkQueueSubmit2-semaphore-03868`：
    /// 图像 0 的呈现引擎仍在等待信号量时，图像 1 的帧又重新触发了它。
    #[test]
    fn the_render_finished_semaphores_are_allocated_per_image() {
        // 每张图像一个信号量——而非每个在飞帧一个。
        assert_eq!(render_finished_slot_count(1), 1);
        assert_eq!(render_finished_slot_count(3), 3);
        assert_eq!(render_finished_slot_count(0), 0);

        // 映射为单射：任意两张图像绝不共享信号量。
        let count = 4;
        let slots: Vec<usize> = (0..count as u32)
            .map(|index| render_finished_slot(index, count))
            .collect();
        let mut unique = slots.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), count, "every image needs its own semaphore");

        // 空交换链场景下不得 panic。
        assert_eq!(render_finished_slot(0, 0), 0);
        assert_eq!(render_finished_slot(7, 0), 0);
    }

    /// 窗口化调用方依赖的签名守卫。
    ///
    /// 新的 outcome-aware API 为增量新增，原有四个调用保持签名不变，本测试用于编译期保护。
    #[test]
    #[allow(clippy::type_complexity)]
    fn the_windowed_api_keeps_its_shape() {
        let _new: fn(&Gpu, &Surface, u32, u32, &PresentConfig) -> Result<Swapchain, GpuError> =
            Swapchain::new;
        let _acquire: fn(&mut Swapchain, u64) -> Result<AcquiredImage, GpuError> =
            Swapchain::acquire;
        let _present: fn(&mut Swapchain, &Gpu, u32, vk::Semaphore) -> Result<(), GpuError> =
            Swapchain::present;
        let _destroy: fn(Swapchain, &Gpu) = Swapchain::destroy;
        let _extent: fn(&Swapchain) -> (u32, u32) = Swapchain::extent;

        // 新的 outcome-aware API 为增量扩展。
        let _acquire_outcome: fn(&mut Swapchain, u64) -> Result<AcquireOutcome, GpuError> =
            Swapchain::acquire_outcome;
        let _present_outcome: fn(
            &mut Swapchain,
            &Gpu,
            u32,
            vk::Semaphore,
        ) -> Result<PresentOutcome, GpuError> = Swapchain::present_outcome;
        let _recreate: fn(
            &mut Swapchain,
            &Gpu,
            &Surface,
            u32,
            u32,
            &PresentConfig,
        ) -> Result<(), GpuError> = Swapchain::recreate;
        let _sync_mode: fn(&Swapchain) -> PresentSyncMode = Swapchain::sync_mode;
        let _present_mode: fn(&Swapchain) -> PresentMode = Swapchain::present_mode;
        let _wait_enabled: fn(&Swapchain) -> bool = Swapchain::wait_for_present_enabled;
        let _needs_recreate: fn(&Swapchain, PresentSyncMode) -> bool =
            Swapchain::needs_recreate_for_sync_mode;
    }

    /// 重建交换链时将旧交换链移交驱动而非先销毁表面。
    ///
    /// 窗口部分需要真实 `HWND`，测试套件不构造窗口；此处验证无需窗口的设备协商与纯逻辑决策。
    #[test]
    fn swapchain_recreate_retires_the_old_handle_cleanly() {
        // 呈现模式与尺寸是决定驱动是否接受新交换链的两个核心决策。
        assert_eq!(
            resolve_present_mode(PresentMode::FifoLatestReady, false, false, false, false),
            vk::PresentModeKHR::FIFO
        );
        let extent = resolve_extent((1280, 720), (0, 0), (u32::MAX, u32::MAX), 640, 360);
        assert_eq!((extent.width, extent.height), (1280, 720));

        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            // 无 GPU 环境：仅执行上方的纯逻辑断言即可。
            return;
        };

        // 测试设备未请求 `VK_EXT_swapchain_maintenance1`，因此不得声明该特性已启用：
        // 该标志反映的是特性启用状态，而非扩展名存在与否。
        assert!(
            !gpu.enabled_device_extensions
                .iter()
                .any(|name| name == "VK_EXT_swapchain_maintenance1")
        );
        assert!(
            !gpu.features.swapchain_maintenance1,
            "the feature must not be enabled without the extension"
        );

        // 表面维护扩展依赖链引入的实例扩展，仅在请求该设备扩展时才会被添加。
        assert!(
            !gpu.enabled_instance_extensions
                .iter()
                .any(|name| name == "VK_EXT_surface_maintenance1")
        );

        gpu.destroy();
    }

    /// 呈现缩放参数映射必须覆盖水平/垂直 `Min`/`Max` 全部四组合，默认空闲态为 `Min`/`Min`。
    #[test]
    fn present_scaling_maps_all_gravity_combinations() {
        let cases = [
            (
                PresentGravity::default(),
                vk::PresentGravityFlagsEXT::MIN,
                vk::PresentGravityFlagsEXT::MIN,
            ),
            (
                PresentGravity::TOP_RIGHT,
                vk::PresentGravityFlagsEXT::MAX,
                vk::PresentGravityFlagsEXT::MIN,
            ),
            (
                PresentGravity::BOTTOM_LEFT,
                vk::PresentGravityFlagsEXT::MIN,
                vk::PresentGravityFlagsEXT::MAX,
            ),
            (
                PresentGravity::BOTTOM_RIGHT,
                vk::PresentGravityFlagsEXT::MAX,
                vk::PresentGravityFlagsEXT::MAX,
            ),
        ];
        let all_gravity = vk::PresentGravityFlagsEXT::MIN | vk::PresentGravityFlagsEXT::MAX;
        for (gravity, expected_x, expected_y) in cases {
            let info = resolve_present_scaling_info(
                true,
                CompositeAlphaMode::Opaque,
                vk::PresentScalingFlagsEXT::ONE_TO_ONE,
                all_gravity,
                all_gravity,
                ResizeBehaviour::OneToOne,
                gravity,
            )
            .expect("opaque mode with maintenance1 and ONE_TO_ONE must emit scaling info");
            assert_eq!(
                info.scaling_behavior,
                vk::PresentScalingFlagsEXT::ONE_TO_ONE
            );
            assert_eq!(info.present_gravity_x, expected_x);
            assert_eq!(info.present_gravity_y, expected_y);
        }

        let stretch = resolve_present_scaling_info(
            true,
            CompositeAlphaMode::Opaque,
            vk::PresentScalingFlagsEXT::STRETCH,
            all_gravity,
            all_gravity,
            ResizeBehaviour::Stretch,
            PresentGravity::BOTTOM_RIGHT,
        )
        .expect("opaque mode with maintenance1 and STRETCH must emit scaling info");
        assert_eq!(
            stretch.scaling_behavior,
            vk::PresentScalingFlagsEXT::STRETCH
        );
    }

    /// `PreMultiplied` 或缺少 `VK_EXT_swapchain_maintenance1` 时必须关闭缩放扩展且无 panic。
    #[test]
    fn present_scaling_degrades_cleanly_for_premultiplied_or_missing_maintenance1() {
        let supported =
            vk::PresentScalingFlagsEXT::ONE_TO_ONE | vk::PresentScalingFlagsEXT::STRETCH;
        let all_gravity = vk::PresentGravityFlagsEXT::MIN | vk::PresentGravityFlagsEXT::MAX;
        // 缺少 VK_EXT_swapchain_maintenance1（例如被 RTSS 启动期剥离）
        assert!(
            resolve_present_scaling_info(
                false,
                CompositeAlphaMode::Opaque,
                supported,
                all_gravity,
                all_gravity,
                ResizeBehaviour::OneToOne,
                PresentGravity::BOTTOM_RIGHT,
            )
            .is_none()
        );
        // PreMultiplied 合成与呈现缩放互斥（PreMultiplied 下 PresentGravity 不生效）
        assert!(
            resolve_present_scaling_info(
                true,
                CompositeAlphaMode::PreMultiplied,
                supported,
                all_gravity,
                all_gravity,
                ResizeBehaviour::OneToOne,
                PresentGravity::BOTTOM_RIGHT,
            )
            .is_none()
        );
        assert!(
            resolve_present_scaling_info(
                true,
                CompositeAlphaMode::PreMultiplied,
                supported,
                all_gravity,
                all_gravity,
                ResizeBehaviour::Stretch,
                PresentGravity::TOP_LEFT,
            )
            .is_none()
        );
        // 表面不支持请求的缩放标志时也应返回 None
        assert!(
            resolve_present_scaling_info(
                true,
                CompositeAlphaMode::Opaque,
                vk::PresentScalingFlagsEXT::empty(),
                all_gravity,
                all_gravity,
                ResizeBehaviour::OneToOne,
                PresentGravity::BOTTOM_RIGHT,
            )
            .is_none()
        );
    }

    /// `resolve_present_scaling_info` 必须校验 `supported_present_gravity_x/y` 能力。
    #[test]
    fn present_scaling_validates_supported_gravity_axes() {
        let one_to_one = vk::PresentScalingFlagsEXT::ONE_TO_ONE;
        let min = vk::PresentGravityFlagsEXT::MIN;
        let max = vk::PresentGravityFlagsEXT::MAX;
        let both = min | max;

        // 仅支持 MIN 时，请求 MAX 安全降级到 MIN。
        let fallback = resolve_present_scaling_info(
            true,
            CompositeAlphaMode::Opaque,
            one_to_one,
            min,
            min,
            ResizeBehaviour::OneToOne,
            PresentGravity::BOTTOM_RIGHT,
        )
        .expect("MIN fallback must still emit scaling info");
        assert_eq!(fallback.present_gravity_x, min);
        assert_eq!(fallback.present_gravity_y, min);

        // X 支持 MAX 而 Y 仅支持 MIN：X 保留 MAX，Y 降级为 MIN。
        let asym = resolve_present_scaling_info(
            true,
            CompositeAlphaMode::Opaque,
            one_to_one,
            both,
            min,
            ResizeBehaviour::OneToOne,
            PresentGravity::BOTTOM_RIGHT,
        )
        .expect("asymmetric gravity support must resolve per axis");
        assert_eq!(asym.present_gravity_x, max);
        assert_eq!(asym.present_gravity_y, min);

        // 任一轴向重力能力为空时返回 None，避免提交非法创建参数。
        assert!(
            resolve_present_scaling_info(
                true,
                CompositeAlphaMode::Opaque,
                one_to_one,
                vk::PresentGravityFlagsEXT::empty(),
                both,
                ResizeBehaviour::OneToOne,
                PresentGravity::BOTTOM_RIGHT,
            )
            .is_none()
        );
        assert!(
            resolve_present_scaling_info(
                true,
                CompositeAlphaMode::Opaque,
                one_to_one,
                both,
                vk::PresentGravityFlagsEXT::empty(),
                ResizeBehaviour::OneToOne,
                PresentGravity::BOTTOM_RIGHT,
            )
            .is_none()
        );
    }
}
