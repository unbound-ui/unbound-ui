#![forbid(unsafe_op_in_unsafe_fn)]

use crate::device::{Gpu, GpuError};
use crate::swapchain::{
    CompositeAlphaMode, PresentConfig, PresentGravity, PresentGravityAxis, PresentMode,
    PresentSyncMode, ResizeBehaviour,
};
use ash::vk;

pub struct Surface {
    surface: vk::SurfaceKHR,
    khr_surface: ash::khr::surface::Instance,
    #[cfg(windows)]
    #[allow(dead_code)]
    win32_surface: Option<ash::khr::win32_surface::Instance>,
    #[cfg(windows)]
    win32_hwnd: Option<isize>,
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    #[allow(dead_code)]
    wayland_surface: Option<ash::khr::wayland_surface::Instance>,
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
    #[cfg(windows)]
    pub fn new_win32(gpu: &Gpu, hwnd: isize) -> Result<Self, GpuError> {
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

    #[must_use]
    pub const fn handle(&self) -> vk::SurfaceKHR {
        self.surface
    }

    pub fn capabilities(&self, gpu: &Gpu) -> Result<vk::SurfaceCapabilitiesKHR, GpuError> {
        // SAFETY: 该表面属于当前实例。
        unsafe {
            self.khr_surface
                .get_physical_device_surface_capabilities(gpu.physical, self.surface)
                .map_err(GpuError::from)
        }
    }

    pub fn supports_premultiplied_alpha(&self, gpu: &Gpu) -> Result<bool, GpuError> {
        let capabilities = self.capabilities(gpu)?;
        Ok(capabilities
            .supported_composite_alpha
            .contains(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED))
    }

    pub fn present_modes(&self, gpu: &Gpu) -> Result<Vec<vk::PresentModeKHR>, GpuError> {
        // SAFETY: 该表面属于当前实例。
        unsafe {
            self.khr_surface
                .get_physical_device_surface_present_modes(gpu.physical, self.surface)
                .map_err(GpuError::from)
        }
    }

    pub fn formats(&self, gpu: &Gpu) -> Result<Vec<vk::SurfaceFormatKHR>, GpuError> {
        // SAFETY: 该表面属于当前实例。
        unsafe {
            self.khr_surface
                .get_physical_device_surface_formats(gpu.physical, self.surface)
                .map_err(GpuError::from)
        }
    }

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

    pub fn destroy(self, gpu: &Gpu) {
        // SAFETY: 表面属于 `gpu.instance`，且实例生命周期长于表面。
        unsafe {
            self.khr_surface.destroy_surface(self.surface, None);
        }
        let _ = gpu;
    }
}

#[derive(Copy, Clone, Debug)]
pub enum RawWindowHandle {
    #[cfg(windows)]
    Win32 { hwnd: isize },
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    Wayland {
        display: *mut core::ffi::c_void,
        surface: *mut core::ffi::c_void,
    },
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    Xcb {
        connection: *mut core::ffi::c_void,
        window: u32,
    },
}

pub const PRESENT_WAIT_TIMEOUT_NS: u64 = 50_000_000;

pub const PRESENT_WAIT_GIVE_UP_AFTER: u32 = 3;

#[derive(Copy, Clone, Debug)]
pub struct AcquiredImage {
    pub index: u32,
    pub view: vk::ImageView,
    pub image: vk::Image,
    pub format: vk::Format,
    pub available: vk::Semaphore,
    pub supports_transfer_src: bool,
    pub composite_alpha: CompositeAlphaMode,
    pub render_finished: vk::Semaphore,
}

pub(crate) const fn render_finished_slot_count(image_count: usize) -> usize {
    image_count
}

pub(crate) const fn render_finished_slot(image_index: u32, image_count: usize) -> usize {
    if image_count == 0 {
        0
    } else {
        (image_index as usize) % image_count
    }
}

#[derive(Copy, Clone, Debug)]
pub enum AcquireOutcome {
    Ready {
        image: AcquiredImage,
        suboptimal: bool,
    },
    OutOfDate,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    Optimal,
    Recreate,
}

const PRESENT_MODE_FIFO_LATEST_READY: vk::PresentModeKHR =
    vk::PresentModeKHR::from_raw(1_000_361_000);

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

#[must_use]
pub(crate) const fn auto_allows_immediate_fallback(exclusive_fullscreen: bool) -> bool {
    cfg!(windows) && !exclusive_fullscreen
}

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum AcquireStatus {
    Ready { index: u32, suboptimal: bool },
    OutOfDate,
}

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

pub struct Swapchain {
    swapchain: vk::SwapchainKHR,
    khr_swapchain: ash::khr::swapchain::Device,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    acquire_semaphores: Vec<vk::Semaphore>,
    render_finished_semaphores: Vec<vk::Semaphore>,
    next_semaphore: usize,
    format: vk::Format,
    supports_transfer_src: bool,
    color_space: vk::ColorSpaceKHR,
    composite_alpha: CompositeAlphaMode,
    sync_mode: PresentSyncMode,
    present_mode: PresentMode,
    next_index: u32,
    acquired: Option<u32>,
    extent: (u32, u32),
    next_present_id: u64,
    last_presented_id: u64,
    wait_for_present: bool,
    has_present_wait: bool,
    has_maintenance1: bool,
    present_timeouts: u32,
    consecutive_timeouts: u32,
    skip_present_wait_once: bool,
    used_on_queue: bool,
    has_incremental_present: bool,
    preserves_contents: bool,
    damage_ring: crate::damage::SwapchainDamageRing,
    backend: crate::win32_dcomp::SwapchainBackend,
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

        let has_maintenance1 = gpu
            .enabled_device_extensions
            .iter()
            .any(|name| name == "VK_EXT_swapchain_maintenance1")
            && gpu.features.swapchain_maintenance1;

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

        let allow_auto_immediate = auto_allows_immediate_fallback(false);
        let present_mode = resolve_present_mode(
            config.mode,
            supports_latest_ready,
            supports_mailbox,
            supports_immediate,
            allow_auto_immediate,
        );
        let present_mode = if modes.contains(&present_mode) {
            present_mode
        } else {
            vk::PresentModeKHR::FIFO
        };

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

        let composite_alpha = config.composite_alpha.resolve(
            capabilities
                .supported_composite_alpha
                .contains(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED),
        );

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
            .old_swapchain(old_swapchain);
        if let Some(info) = scaling_info.as_mut() {
            create_info = create_info.push_next(info);
        }

        let khr_swapchain = ash::khr::swapchain::Device::new(&gpu.instance, &gpu.device);
        // SAFETY: 表面与设备属于同一 Vulkan 实例。
        let swapchain = unsafe { khr_swapchain.create_swapchain(&create_info, None) }
            .map_err(GpuError::from)?;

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

    #[must_use]
    pub const fn format(&self) -> vk::Format {
        self.format
    }

    #[must_use]
    pub const fn backend(&self) -> crate::win32_dcomp::SwapchainBackend {
        self.backend
    }

    #[must_use]
    pub const fn is_win32_dcomp_active(&self) -> bool {
        self.backend.is_win32_dcomp()
    }

    #[must_use]
    pub fn dcomp_controller(
        &self,
    ) -> Option<std::sync::Arc<crate::win32_dcomp::Win32DCompVisualController>> {
        #[cfg(windows)]
        {
            self.win32_dcomp
                .as_ref()
                .map(crate::win32_dcomp::platform::Win32DCompBackend::controller)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    pub fn set_visual_offset(&mut self, dx: f32, dy: f32) -> bool {
        self.dcomp_controller()
            .is_some_and(|ctrl| ctrl.set_offset(dx, dy))
    }

    pub fn set_visual_opacity(&mut self, opacity: f32) -> bool {
        self.dcomp_controller()
            .is_some_and(|ctrl| ctrl.set_opacity(opacity))
    }

    #[must_use]
    pub const fn color_space(&self) -> vk::ColorSpaceKHR {
        self.color_space
    }

    #[must_use]
    pub const fn composite_alpha(&self) -> CompositeAlphaMode {
        self.composite_alpha
    }

    #[must_use]
    pub const fn sync_mode(&self) -> PresentSyncMode {
        self.sync_mode
    }

    #[must_use]
    pub const fn present_mode(&self) -> PresentMode {
        self.present_mode
    }

    #[must_use]
    pub const fn wait_for_present_enabled(&self) -> bool {
        self.wait_for_present
    }

    #[must_use]
    pub const fn needs_recreate_for_sync_mode(&self, target: PresentSyncMode) -> bool {
        self.sync_mode.needs_swapchain_recreate(target)
    }

    #[must_use]
    pub const fn extent(&self) -> (u32, u32) {
        self.extent
    }

    #[must_use]
    pub fn image_count(&self) -> u32 {
        u32::try_from(self.images.len()).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub const fn has_incremental_present(&self) -> bool {
        self.has_incremental_present
    }

    #[must_use]
    pub const fn preserves_contents(&self) -> bool {
        self.preserves_contents
    }

    pub fn set_preserves_contents(&mut self, preserves: bool) {
        self.preserves_contents = preserves;
        if !preserves {
            self.damage_ring.invalidate_all();
        }
    }

    #[must_use]
    pub const fn damage_ring(&self) -> &crate::damage::SwapchainDamageRing {
        &self.damage_ring
    }

    pub fn damage_ring_mut(&mut self) -> &mut crate::damage::SwapchainDamageRing {
        &mut self.damage_ring
    }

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

    pub fn commit_image_rendered(&mut self, image_index: u32) {
        self.damage_ring.commit_rendered(image_index);
    }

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

    #[must_use]
    pub const fn has_maintenance1(&self) -> bool {
        self.has_maintenance1
    }

    #[must_use]
    pub const fn present_timeouts(&self) -> u32 {
        self.present_timeouts
    }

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
        replacement.preserves_contents = self.preserves_contents;
        replacement
            .damage_ring
            .set_max_area_ratio(self.damage_ring.max_area_ratio());
        replacement.skip_present_wait_once = true;
        let mut old = core::mem::replace(self, replacement);
        old.mark_queue_idled();
        old.destroy(gpu);
        crate::breadcrumb::GpuPhaseBreadcrumb::set_extent(self.extent.0, self.extent.1);
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::SwapchainRecreateEnd,
        );
        Ok(())
    }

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

    pub fn acquire_outcome(&mut self, timeout_ns: u64) -> Result<AcquireOutcome, GpuError> {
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
                self.acquired = None;
                Ok(AcquireOutcome::OutOfDate)
            }
            AcquireStatus::Ready { index, suboptimal } => {
                self.next_semaphore = (self.next_semaphore + 1) % self.acquire_semaphores.len();
                self.next_index = index;
                self.acquired = Some(index);
                self.used_on_queue = true;
                let view = self.views[index as usize];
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

    pub fn present(
        &mut self,
        gpu: &Gpu,
        index: u32,
        render_finished: vk::Semaphore,
    ) -> Result<(), GpuError> {
        self.present_outcome(gpu, index, render_finished)
            .map(|_| ())
    }

    pub fn present_outcome(
        &mut self,
        gpu: &Gpu,
        index: u32,
        render_finished: vk::Semaphore,
    ) -> Result<PresentOutcome, GpuError> {
        self.present_outcome_with_damage(gpu, index, render_finished, None)
    }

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
        let indices = [index];
        let wait_semaphores = [render_finished];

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
        let mut outcome = classify_present(result).map_err(GpuError::from)?;
        let out_of_date = matches!(result, Err(vk::Result::ERROR_OUT_OF_DATE_KHR));

        if self.has_present_wait {
            self.next_present_id += 1;
            let prev_presented_id = self.last_presented_id;
            if !out_of_date {
                self.last_presented_id = present_id;
            }
            let skip_wait = core::mem::take(&mut self.skip_present_wait_once);
            if let Some(wait_id) = present_wait_target_id(
                self.wait_for_present,
                out_of_date,
                skip_wait,
                prev_presented_id,
            ) {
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
                            self.wait_for_present = false;
                            self.consecutive_timeouts = 0;
                        }
                    }
                    Err(vk::Result::ERROR_OUT_OF_DATE_KHR) | Err(vk::Result::SUBOPTIMAL_KHR) => {
                        outcome = PresentOutcome::Recreate;
                    }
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

    pub const fn mark_queue_idled(&mut self) {
        self.used_on_queue = false;
    }

    #[must_use]
    pub const fn needs_queue_wait_on_destroy(&self) -> bool {
        self.used_on_queue
    }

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

fn composite_alpha_flag(mode: CompositeAlphaMode) -> vk::CompositeAlphaFlagsKHR {
    match mode {
        CompositeAlphaMode::Opaque => vk::CompositeAlphaFlagsKHR::OPAQUE,
        CompositeAlphaMode::PreMultiplied => vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
    }
}

const fn vk_present_gravity(axis: PresentGravityAxis) -> vk::PresentGravityFlagsEXT {
    match axis {
        PresentGravityAxis::Min => vk::PresentGravityFlagsEXT::MIN,
        PresentGravityAxis::Max => vk::PresentGravityFlagsEXT::MAX,
    }
}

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
        let extensions = vec![
            "VK_KHR_surface".to_string(),
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
        ];
        assert!(crate::swapchain::is_supported(&extensions));

        let incomplete = vec!["VK_KHR_surface".to_string()];
        assert!(!crate::swapchain::is_supported(&incomplete));
    }

    #[cfg(windows)]
    #[test]
    fn new_win32_reports_missing_instance_extensions() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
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

        assert_eq!(select_surface_format(&[rgba, bgra]), Some(bgra));
        assert_eq!(select_surface_format(&[unorm, rgba]), Some(rgba));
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
        assert_eq!(
            crate::pipeline::COLOR_FORMAT,
            vk::Format::B8G8R8A8_SRGB,
            "the swapchain must match the pipeline's attachment format"
        );
    }

    #[test]
    fn fifo_latest_ready_maps_to_the_extension_present_mode() {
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

        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, false, false, true, false),
            vk::PresentModeKHR::FIFO
        );
        assert_eq!(
            resolve_present_mode(PresentMode::FifoLatestReady, false, false, true, false),
            vk::PresentModeKHR::FIFO
        );

        assert_eq!(
            resolve_present_mode(PresentMode::Fifo, true, true, true, true),
            vk::PresentModeKHR::FIFO
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Fifo, true, true, true, false),
            vk::PresentModeKHR::FIFO
        );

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

    #[test]
    fn present_sync_mode_surface_resolution_matrix() {
        assert!(!auto_allows_immediate_fallback(true));
        assert_eq!(auto_allows_immediate_fallback(false), cfg!(windows));

        for allow_auto_immediate in [false, true] {
            for latest in [false, true] {
                for mailbox in [false, true] {
                    for immediate in [false, true] {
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

    #[test]
    fn mailbox_swapchain_image_count_enforces_triple_buffering_within_surface_bounds() {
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

        for sync_mode in [PresentSyncMode::Auto, PresentSyncMode::LowLatencyTearing] {
            for vk_mode in vk_modes {
                assert!(!should_wait_for_present(sync_mode, true, true, vk_mode));
                assert!(!should_wait_for_present(sync_mode, false, true, vk_mode));
                assert!(!should_wait_for_present(sync_mode, true, false, vk_mode));
            }
        }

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

        assert_eq!(present_wait_target_id(true, false, false, 0), None);
        assert_eq!(present_wait_target_id(true, false, false, 1), Some(1));
        assert_eq!(present_wait_target_id(true, true, false, 2), None);
        assert_eq!(present_wait_target_id(true, false, true, 2), None);
    }

    #[test]
    fn the_extent_prefers_the_drivers_current_extent() {
        let extent = resolve_extent((1920, 1080), (0, 0), (u32::MAX, u32::MAX), 800, 600);
        assert_eq!(extent.width, 1920);
        assert_eq!(extent.height, 1080);

        let extent = resolve_extent((u32::MAX, u32::MAX), (0, 0), (u32::MAX, u32::MAX), 800, 600);
        assert_eq!(extent.width, 800);
        assert_eq!(extent.height, 600);

        let extent = resolve_extent((10, 10), (100, 100), (200, 200), 800, 600);
        assert_eq!(extent.width, 100);
        assert_eq!(extent.height, 100);
    }

    #[test]
    fn the_extent_clamp_survives_a_nonsensical_range() {
        let extent = resolve_extent((150, 150), (300, 300), (200, 200), 150, 150);
        assert_eq!(extent.width, 200);
        assert_eq!(extent.height, 200);
    }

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

    #[test]
    fn the_render_finished_semaphores_are_allocated_per_image() {
        assert_eq!(render_finished_slot_count(1), 1);
        assert_eq!(render_finished_slot_count(3), 3);
        assert_eq!(render_finished_slot_count(0), 0);

        let count = 4;
        let slots: Vec<usize> = (0..count as u32)
            .map(|index| render_finished_slot(index, count))
            .collect();
        let mut unique = slots.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), count, "every image needs its own semaphore");

        assert_eq!(render_finished_slot(0, 0), 0);
        assert_eq!(render_finished_slot(7, 0), 0);
    }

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

    #[test]
    fn swapchain_recreate_retires_the_old_handle_cleanly() {
        assert_eq!(
            resolve_present_mode(PresentMode::FifoLatestReady, false, false, false, false),
            vk::PresentModeKHR::FIFO
        );
        let extent = resolve_extent((1280, 720), (0, 0), (u32::MAX, u32::MAX), 640, 360);
        assert_eq!((extent.width, extent.height), (1280, 720));

        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        assert!(
            !gpu.enabled_device_extensions
                .iter()
                .any(|name| name == "VK_EXT_swapchain_maintenance1")
        );
        assert!(
            !gpu.features.swapchain_maintenance1,
            "the feature must not be enabled without the extension"
        );

        assert!(
            !gpu.enabled_instance_extensions
                .iter()
                .any(|name| name == "VK_EXT_surface_maintenance1")
        );

        gpu.destroy();
    }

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

    #[test]
    fn present_scaling_degrades_cleanly_for_premultiplied_or_missing_maintenance1() {
        let supported =
            vk::PresentScalingFlagsEXT::ONE_TO_ONE | vk::PresentScalingFlagsEXT::STRETCH;
        let all_gravity = vk::PresentGravityFlagsEXT::MIN | vk::PresentGravityFlagsEXT::MAX;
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

    #[test]
    fn present_scaling_validates_supported_gravity_axes() {
        let one_to_one = vk::PresentScalingFlagsEXT::ONE_TO_ONE;
        let min = vk::PresentGravityFlagsEXT::MIN;
        let max = vk::PresentGravityFlagsEXT::MAX;
        let both = min | max;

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
