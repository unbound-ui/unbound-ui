//! Win32 DirectComposition (`Win32DComp`) 交换链后端与跨平台选型/偏移纯逻辑。
//!
//! 方案要点（ADR-0156）：
//! - D3D11 + `IDXGIFactory2::CreateSwapChainForComposition`（`DXGI_FORMAT_B8G8R8A8_UNORM`，
//!   `DXGI_SWAP_EFFECT_FLIP_DISCARD`，`DXGI_SCALING_STRETCH`）。
//! - 离屏 D3D11 共享纹理（`DXGI_FORMAT_B8G8R8A8_TYPELESS` + `SHARED_NTHANDLE | SHARED_KEYEDMUTEX`），
//!   Vulkan 侧以 `VK_FORMAT_B8G8R8A8_SRGB` + `MUTABLE_FORMAT` 导入并通过 `vkCmdCopyImage` raw-byte
//!   拷贝（保持 ADR-0128 零二次 gamma 转换契约），D3D11 `CopyResource` 写入交换链背缓冲。
//! - 轻量线程安全控制器 [`Win32DCompVisualController`] 可跨 `Swapchain` 重建稳定持有，
//!   供 `WM_NCCALCSIZE` 直接执行 `SetOffsetX/Y + Commit()` 锚定不动边，以及供视觉隐身切换
//!   `SetOpacity + Commit()`，全程不阻塞 `DwmFlush()` / `WaitForCommitCompletion()` / 全局 `gpu.wait_idle()`。

#![forbid(unsafe_op_in_unsafe_fn)]

use crate::device::Gpu;
use crate::swapchain::CompositeAlphaMode;
use std::sync::{Arc, Mutex};

/// D3D11 / Vulkan KeyedMutex 交替所有权键：初始创建与 D3D11 释放后为 `0`，由 Vulkan 获取。
pub const KEYED_MUTEX_VULKAN_ACQUIRE_KEY: u64 = 0;
/// Vulkan 写完共享纹理后释放为 `1`，由 D3D11 获取并拷贝至 DXGI 交换链背缓冲。
pub const KEYED_MUTEX_VULKAN_RELEASE_KEY: u64 = 1;
/// D3D11 获取共享纹理的键（与 Vulkan 释放键一致）。
pub const KEYED_MUTEX_D3D11_ACQUIRE_KEY: u64 = KEYED_MUTEX_VULKAN_RELEASE_KEY;
/// D3D11 拷贝完成后归还给 Vulkan 的键。
pub const KEYED_MUTEX_D3D11_RELEASE_KEY: u64 = KEYED_MUTEX_VULKAN_ACQUIRE_KEY;

/// `DXGI_ALPHA_MODE_PREMULTIPLIED` 数值常量（跨平台单测可校验）。
pub const DXGI_ALPHA_MODE_PREMULTIPLIED_VALUE: u32 = 1;
/// `DXGI_ALPHA_MODE_IGNORE` 数值常量（跨平台单测可校验）。
pub const DXGI_ALPHA_MODE_IGNORE_VALUE: u32 = 3;

/// `Swapchain` 内部呈像后端类型。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SwapchainBackend {
    /// 既有 Vulkan `VK_KHR_swapchain` 后端（跨平台默认与回退路径）。
    #[default]
    VulkanKhr,
    /// Windows 硬件 DirectComposition 后端（零抖动边缘缩放锚定 + Visual Opacity）。
    Win32DComp,
}

impl SwapchainBackend {
    /// 当前后端是否为 `Win32DComp`。
    #[must_use]
    pub const fn is_win32_dcomp(self) -> bool {
        matches!(self, Self::Win32DComp)
    }
}

/// 决定 [`SwapchainBackend`] 选型的纯输入快照。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SwapchainBackendInputs {
    /// 是否运行在 Windows 平台。
    pub is_windows: bool,
    /// 当前设备是否为软光栅（例如 Lavapipe / SwiftShader）。
    pub is_software_rasterizer: bool,
    /// 设备是否已启用 `VK_KHR_external_memory_win32`。
    pub has_external_memory_win32: bool,
    /// 设备是否已启用 `VK_KHR_win32_keyed_mutex`。
    pub has_win32_keyed_mutex: bool,
    /// 调用方（窗口策略）是否允许启用 `Win32DComp`（幽灵窗/纯穿透浮窗应置 `false`）。
    pub allow_win32_dcomp: bool,
}

/// 根据平台、驱动能力与窗口策略选择交换链后端。
///
/// 软光栅、非 Windows、缺失任一互操作扩展或窗口未显式启用时一律安全回退 [`SwapchainBackend::VulkanKhr`]。
#[must_use]
pub const fn select_swapchain_backend(inputs: SwapchainBackendInputs) -> SwapchainBackend {
    if inputs.is_windows
        && inputs.allow_win32_dcomp
        && !inputs.is_software_rasterizer
        && inputs.has_external_memory_win32
        && inputs.has_win32_keyed_mutex
    {
        SwapchainBackend::Win32DComp
    } else {
        SwapchainBackend::VulkanKhr
    }
}

/// 查询当前 `Gpu` 是否具备启用硬件 `Win32DComp` 后端的前置能力。
#[must_use]
pub fn supports_win32_dcomp(gpu: &Gpu) -> bool {
    select_swapchain_backend(SwapchainBackendInputs {
        is_windows: cfg!(windows),
        is_software_rasterizer: gpu.is_software_rasterizer(),
        has_external_memory_win32: gpu.features.external_memory_win32,
        has_win32_keyed_mutex: gpu.features.win32_keyed_mutex,
        allow_win32_dcomp: true,
    })
    .is_win32_dcomp()
}

/// 计算拖拽上/左边缘缩放时锚定右/下不动边所需的 DirectComposition Visual 偏移 `(dx, dy)`。
///
/// 当 `WM_NCCALCSIZE` 将窗口左上角从 `(old_left, old_top)` 移动到 `(new_left, new_top)` 时，
/// 需要将旧画面视觉节点反向平移 `(old_left - new_left, old_top - new_top)`，直至新帧呈像时原子归零。
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub const fn compute_dcomp_anchor_offset(
    old_left: i32,
    old_top: i32,
    new_left: i32,
    new_top: i32,
) -> (f32, f32) {
    (
        old_left.saturating_sub(new_left) as f32,
        old_top.saturating_sub(new_top) as f32,
    )
}

/// 将交换链合成模式映射为 DXGI 合成透明模式枚举值。
///
/// ADR-0128：`PreMultiplied` 映射为 `DXGI_ALPHA_MODE_PREMULTIPLIED` (1)，
/// `Opaque` 映射为 `DXGI_ALPHA_MODE_IGNORE` (3)。
#[must_use]
pub const fn dxgi_alpha_mode_value(mode: CompositeAlphaMode) -> u32 {
    match mode {
        CompositeAlphaMode::PreMultiplied => DXGI_ALPHA_MODE_PREMULTIPLIED_VALUE,
        CompositeAlphaMode::Opaque => DXGI_ALPHA_MODE_IGNORE_VALUE,
    }
}

/// 跨 `Swapchain` 重建稳定持有的轻量 DirectComposition Visual 同步控制器。
///
/// `unbound-platform` 可在 `WM_NCCALCSIZE` 回调中直接调用 [`Self::set_offset`]（含 `Commit()`）
/// 锚定旧帧，或在视觉隐身切换时调用 [`Self::set_opacity`]（含 `Commit()`），无需借用 `&mut Swapchain`。
pub struct Win32DCompVisualController {
    state: Mutex<ControllerState>,
}

struct ControllerState {
    offset: (f32, f32),
    opacity: f32,
    #[cfg(windows)]
    binding: Option<platform::DCompVisualBinding>,
}

impl core::fmt::Debug for Win32DCompVisualController {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (offset, opacity, attached) = match self.state.lock() {
            Ok(guard) => {
                #[cfg(windows)]
                let attached = guard.binding.is_some();
                #[cfg(not(windows))]
                let attached = false;
                (guard.offset, guard.opacity, attached)
            }
            Err(_) => ((0.0, 0.0), 1.0, false),
        };
        f.debug_struct("Win32DCompVisualController")
            .field("offset", &offset)
            .field("opacity", &opacity)
            .field("attached", &attached)
            .finish()
    }
}

impl Default for Win32DCompVisualController {
    fn default() -> Self {
        Self::new()
    }
}

impl Win32DCompVisualController {
    /// 创建尚未绑定任何原生 DComp 节点的控制器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(ControllerState {
                offset: (0.0, 0.0),
                opacity: 1.0,
                #[cfg(windows)]
                binding: None,
            }),
        }
    }

    /// 以 `Arc` 形式创建控制器便于跨层共享。
    #[must_use]
    pub fn new_shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// 当前控制器是否已绑定到存活的 DComp visual。
    #[must_use]
    pub fn is_attached(&self) -> bool {
        self.state.lock().is_ok_and(|guard| {
            #[cfg(windows)]
            {
                guard.binding.is_some()
            }
            #[cfg(not(windows))]
            {
                let _ = &guard;
                false
            }
        })
    }

    /// 返回当前记录的 visual 偏移 `(dx, dy)`。
    #[must_use]
    pub fn current_offset(&self) -> (f32, f32) {
        self.state.lock().map_or((0.0, 0.0), |guard| guard.offset)
    }

    /// 返回当前记录的 visual 不透明度 `[0.0, 1.0]`。
    #[must_use]
    pub fn current_opacity(&self) -> f32 {
        self.state.lock().map_or(1.0, |guard| guard.opacity)
    }

    /// 设置 visual 偏移并在已绑定时立即提交 DComp batch（无 `DwmFlush`）。
    ///
    /// 返回是否实际向底层 DComp visual 下发并提交成功。
    pub fn set_offset(&self, dx: f32, dy: f32) -> bool {
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };
        let dx = if dx.is_finite() { dx } else { 0.0 };
        let dy = if dy.is_finite() { dy } else { 0.0 };
        guard.offset = (dx, dy);
        #[cfg(windows)]
        {
            if let Some(binding) = guard.binding.as_ref() {
                return binding.set_offset_and_commit(dx, dy);
            }
        }
        false
    }

    /// 将 visual 偏移归零并在已绑定时立即提交。
    pub fn reset_offset(&self) -> bool {
        self.set_offset(0.0, 0.0)
    }

    /// 设置 visual 不透明度（钳制至 `[0.0, 1.0]`）并在已绑定时立即提交 DComp batch。
    ///
    /// 返回是否实际向底层 DComp visual 下发并提交成功。
    pub fn set_opacity(&self, opacity: f32) -> bool {
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        guard.opacity = clamped;
        #[cfg(windows)]
        {
            if let Some(binding) = guard.binding.as_ref() {
                return binding.set_opacity_and_commit(clamped);
            }
        }
        false
    }

    /// 显式提交当前挂起的 DComp 事务。
    pub fn commit(&self) -> bool {
        let Ok(guard) = self.state.lock() else {
            return false;
        };
        #[cfg(windows)]
        {
            if let Some(binding) = guard.binding.as_ref() {
                return binding.commit();
            }
        }
        let _ = &guard;
        false
    }

    #[cfg(windows)]
    pub(crate) fn attach(&self, binding: platform::DCompVisualBinding) {
        if let Ok(mut guard) = self.state.lock() {
            let _ = binding.set_opacity(guard.opacity);
            let _ = binding.set_offset(guard.offset.0, guard.offset.1);
            let _ = binding.commit();
            guard.binding = Some(binding);
        }
    }

    #[cfg(windows)]
    pub(crate) fn detach(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.binding = None;
        }
    }
}

#[cfg(windows)]
pub(crate) mod platform {
    use super::{
        KEYED_MUTEX_D3D11_ACQUIRE_KEY, KEYED_MUTEX_D3D11_RELEASE_KEY,
        KEYED_MUTEX_VULKAN_ACQUIRE_KEY, KEYED_MUTEX_VULKAN_RELEASE_KEY, Win32DCompVisualController,
        dxgi_alpha_mode_value,
    };
    use crate::device::{Gpu, GpuError};
    use crate::surface::PresentOutcome;
    use crate::swapchain::CompositeAlphaMode;
    use ash::vk;
    use std::sync::Arc;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND};
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_RESOURCE_MISC_SHARED_NTHANDLE,
        D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice,
        ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionCreateDevice, IDCompositionDevice, IDCompositionEffectGroup,
        IDCompositionTarget, IDCompositionVisual,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_SCALING_STRETCH, DXGI_SHARED_RESOURCE_READ,
        DXGI_SHARED_RESOURCE_WRITE, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
        DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGIKeyedMutex,
        IDXGIResource1, IDXGISwapChain1,
    };
    use windows::core::Interface;

    const D3D11_KEYED_MUTEX_TIMEOUT_MS: u32 = 1000;
    const VK_FENCE_WAIT_TIMEOUT_NS: u64 = 1_000_000_000;

    /// 供 [`Win32DCompVisualController`] 持有的 COM visual 绑定句柄。
    pub(crate) struct DCompVisualBinding {
        device: IDCompositionDevice,
        visual: IDCompositionVisual,
        effect_group: IDCompositionEffectGroup,
    }

    // SAFETY: 访问均受 `Win32DCompVisualController::state` 互斥锁串行化；
    // DirectComposition COM 对象支持跨线程提交事务（Commit），且 `Swapchain::destroy` 会先 `detach`。
    unsafe impl Send for DCompVisualBinding {}
    unsafe impl Sync for DCompVisualBinding {}

    impl DCompVisualBinding {
        #[cfg(test)]
        pub(super) fn new(
            device: IDCompositionDevice,
            visual: IDCompositionVisual,
            effect_group: IDCompositionEffectGroup,
        ) -> Self {
            Self {
                device,
                visual,
                effect_group,
            }
        }

        pub(crate) fn set_offset(&self, dx: f32, dy: f32) -> bool {
            // SAFETY: COM 指针在绑定期间存活且外部持锁串行化。
            unsafe { self.visual.SetOffsetX2(dx).is_ok() && self.visual.SetOffsetY2(dy).is_ok() }
        }

        pub(crate) fn set_offset_and_commit(&self, dx: f32, dy: f32) -> bool {
            if !self.set_offset(dx, dy) {
                return false;
            }
            self.commit()
        }

        pub(crate) fn set_opacity(&self, opacity: f32) -> bool {
            // SAFETY: COM 指针在绑定期间存活且外部持锁串行化。
            unsafe { self.effect_group.SetOpacity2(opacity).is_ok() }
        }

        pub(crate) fn set_opacity_and_commit(&self, opacity: f32) -> bool {
            if !self.set_opacity(opacity) {
                return false;
            }
            self.commit()
        }

        pub(crate) fn commit(&self) -> bool {
            // SAFETY: COM 指针在绑定期间存活且外部持锁串行化。
            unsafe { self.device.Commit().is_ok() }
        }
    }

    /// 单个尺寸的 D3D11 + Vulkan 离屏共享纹理与本地渲染目标资源组。
    struct SharedTargetResources {
        shared_texture: ID3D11Texture2D,
        keyed_mutex: IDXGIKeyedMutex,
        shared_handle: HANDLE,
        vk_shared_image: vk::Image,
        vk_shared_memory: vk::DeviceMemory,
        vk_render_image: vk::Image,
        vk_render_memory: vk::DeviceMemory,
        vk_render_view: vk::ImageView,
    }

    impl SharedTargetResources {
        fn destroy(self, gpu: &Gpu) {
            // SAFETY: 调用方已等待 `copy_fence` 与本交换链关联提交完成。
            unsafe {
                gpu.device.destroy_image_view(self.vk_render_view, None);
                gpu.device.destroy_image(self.vk_render_image, None);
                gpu.device.free_memory(self.vk_render_memory, None);
                gpu.device.destroy_image(self.vk_shared_image, None);
                gpu.device.free_memory(self.vk_shared_memory, None);
                if !self.shared_handle.is_invalid() {
                    let _ = CloseHandle(self.shared_handle);
                }
            }
            drop(self.keyed_mutex);
            drop(self.shared_texture);
        }
    }

    /// `Win32DComp` 交换链后端运行时状态。
    pub(crate) struct Win32DCompBackend {
        controller: Arc<Win32DCompVisualController>,
        d3d_device: ID3D11Device,
        d3d_context: ID3D11DeviceContext,
        dxgi_swapchain: IDXGISwapChain1,
        dcomp_device: IDCompositionDevice,
        #[allow(dead_code)]
        dcomp_target: IDCompositionTarget,
        #[allow(dead_code)]
        dcomp_visual: IDCompositionVisual,
        #[allow(dead_code)]
        dcomp_effect_group: IDCompositionEffectGroup,
        resources: Option<SharedTargetResources>,
        copy_pool: vk::CommandPool,
        copy_cmd: vk::CommandBuffer,
        copy_fence: vk::Fence,
        fence_in_flight: bool,
        vk_device: ash::Device,
        graphics_queue: vk::Queue,
        graphics_queue_lock: Arc<std::sync::Mutex<()>>,
        extent: (u32, u32),
        composite_alpha: CompositeAlphaMode,
    }

    impl Win32DCompBackend {
        /// 初始化硬件 D3D11 + DXGI Composition SwapChain + DirectComposition 树 + 共享纹理。
        pub(crate) fn new(
            gpu: &Gpu,
            hwnd: isize,
            width: u32,
            height: u32,
            composite_alpha: CompositeAlphaMode,
            controller: Option<Arc<Win32DCompVisualController>>,
        ) -> Result<Self, GpuError> {
            let width = width.max(1);
            let height = height.max(1);
            let hwnd_handle = HWND(hwnd as *mut core::ffi::c_void);
            if hwnd_handle.is_invalid() {
                return Err(GpuError::InvalidArgument(
                    "invalid HWND for Win32DComp swapchain".into(),
                ));
            }

            let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let mut d3d_device: Option<ID3D11Device> = None;
            let mut d3d_context: Option<ID3D11DeviceContext> = None;
            // SAFETY: 调用系统 D3D11CreateDevice，输出参数为栈上局部变量。
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    Some(&mut d3d_context),
                )
            }
            .map_err(|err| GpuError::Allocation(format!("D3D11CreateDevice failed: {err}")))?;

            let d3d_device = d3d_device.ok_or_else(|| {
                GpuError::Allocation("D3D11CreateDevice returned null device".into())
            })?;
            let d3d_context = d3d_context.ok_or_else(|| {
                GpuError::Allocation("D3D11CreateDevice returned null context".into())
            })?;

            let dxgi_device: IDXGIDevice = d3d_device
                .cast()
                .map_err(|err| GpuError::Allocation(format!("cast IDXGIDevice failed: {err}")))?;
            // SAFETY: 创建 DXGI 工厂与 Composition 交换链。
            let dxgi_factory: IDXGIFactory2 = unsafe { CreateDXGIFactory1() }
                .map_err(|err| GpuError::Allocation(format!("CreateDXGIFactory1 failed: {err}")))?;

            let alpha_mode = DXGI_ALPHA_MODE(dxgi_alpha_mode_value(composite_alpha) as i32);
            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: alpha_mode,
                Flags: 0,
            };
            // SAFETY: `d3d_device` 有效，描述结构体完全初始化。
            let dxgi_swapchain =
                unsafe { dxgi_factory.CreateSwapChainForComposition(&d3d_device, &sc_desc, None) }
                    .map_err(|err| {
                        GpuError::Allocation(format!("CreateSwapChainForComposition failed: {err}"))
                    })?;

            // SAFETY: 使用已创建的 DXGI 设备构建 DirectComposition 设备、目标与视觉节点。
            let dcomp_device: IDCompositionDevice =
                unsafe { DCompositionCreateDevice(&dxgi_device) }.map_err(|err| {
                    GpuError::Allocation(format!("DCompositionCreateDevice failed: {err}"))
                })?;
            let dcomp_target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd_handle, true) }
                .map_err(|err| {
                    GpuError::Allocation(format!("CreateTargetForHwnd failed: {err}"))
                })?;
            let dcomp_visual = unsafe { dcomp_device.CreateVisual() }
                .map_err(|err| GpuError::Allocation(format!("DComp CreateVisual failed: {err}")))?;
            let dcomp_effect_group =
                unsafe { dcomp_device.CreateEffectGroup() }.map_err(|err| {
                    GpuError::Allocation(format!("DComp CreateEffectGroup failed: {err}"))
                })?;
            unsafe {
                dcomp_visual.SetEffect(&dcomp_effect_group).map_err(|err| {
                    GpuError::Allocation(format!("DComp SetEffect failed: {err}"))
                })?;
                dcomp_visual.SetContent(&dxgi_swapchain).map_err(|err| {
                    GpuError::Allocation(format!("DComp SetContent failed: {err}"))
                })?;
                dcomp_target
                    .SetRoot(&dcomp_visual)
                    .map_err(|err| GpuError::Allocation(format!("DComp SetRoot failed: {err}")))?;
                dcomp_device
                    .Commit()
                    .map_err(|err| GpuError::Allocation(format!("DComp Commit failed: {err}")))?;
            }

            let resources = create_shared_target_resources(gpu, &d3d_device, width, height)?;

            // SAFETY: 为 `Win32DComp` 拷贝提交建立独立命令池、命令缓冲与围栏，避免依赖全局 `wait_idle`。
            let (copy_pool, copy_cmd, copy_fence) = unsafe {
                let pool = gpu
                    .device
                    .create_command_pool(
                        &vk::CommandPoolCreateInfo::default()
                            .queue_family_index(gpu.families.graphics)
                            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                        None,
                    )
                    .map_err(GpuError::from)?;
                let cmds = gpu
                    .device
                    .allocate_command_buffers(
                        &vk::CommandBufferAllocateInfo::default()
                            .command_pool(pool)
                            .level(vk::CommandBufferLevel::PRIMARY)
                            .command_buffer_count(1),
                    )
                    .map_err(|err| {
                        gpu.device.destroy_command_pool(pool, None);
                        GpuError::from(err)
                    })?;
                let fence = gpu
                    .device
                    .create_fence(&vk::FenceCreateInfo::default(), None)
                    .map_err(|err| {
                        gpu.device.destroy_command_pool(pool, None);
                        GpuError::from(err)
                    })?;
                (pool, cmds[0], fence)
            };

            let controller = controller.unwrap_or_else(Win32DCompVisualController::new_shared);
            controller.attach(DCompVisualBinding {
                device: dcomp_device.clone(),
                visual: dcomp_visual.clone(),
                effect_group: dcomp_effect_group.clone(),
            });

            Ok(Self {
                controller,
                d3d_device,
                d3d_context,
                dxgi_swapchain,
                dcomp_device,
                dcomp_target,
                dcomp_visual,
                dcomp_effect_group,
                resources: Some(resources),
                copy_pool,
                copy_cmd,
                copy_fence,
                fence_in_flight: false,
                vk_device: gpu.device.clone(),
                graphics_queue: gpu.graphics_queue,
                graphics_queue_lock: gpu.clone_graphics_queue_lock(),
                extent: (width, height),
                composite_alpha,
            })
        }

        pub(crate) fn controller(&self) -> Arc<Win32DCompVisualController> {
            Arc::clone(&self.controller)
        }

        pub(crate) const fn extent(&self) -> (u32, u32) {
            self.extent
        }

        pub(crate) const fn composite_alpha(&self) -> CompositeAlphaMode {
            self.composite_alpha
        }

        pub(crate) fn render_image_and_view(&self) -> Result<(vk::Image, vk::ImageView), GpuError> {
            let res = self.resources.as_ref().ok_or_else(|| {
                GpuError::Allocation("Win32DComp shared target resources missing".into())
            })?;
            Ok((res.vk_render_image, res.vk_render_view))
        }

        /// 等待本交换链自身上一帧拷贝围栏（不调用全局 `gpu.wait_idle()`）。
        fn wait_copy_fence(&mut self, gpu: &Gpu) -> Result<(), GpuError> {
            if !self.fence_in_flight {
                return Ok(());
            }
            // SAFETY: `copy_fence` 属于本后端且已提交。
            unsafe {
                gpu.device
                    .wait_for_fences(&[self.copy_fence], true, VK_FENCE_WAIT_TIMEOUT_NS)
                    .map_err(GpuError::from)?;
                gpu.device
                    .reset_fences(&[self.copy_fence])
                    .map_err(GpuError::from)?;
            }
            self.fence_in_flight = false;
            Ok(())
        }

        /// 通过 `ResizeBuffers` 与离屏共享纹理重建完成缩放（不调用全局 `gpu.wait_idle()`）。
        pub(crate) fn resize(
            &mut self,
            gpu: &Gpu,
            width: u32,
            height: u32,
        ) -> Result<(), GpuError> {
            let width = width.max(1);
            let height = height.max(1);
            self.wait_copy_fence(gpu)?;
            if let Some(old_res) = self.resources.take() {
                old_res.destroy(gpu);
            }
            // SAFETY: 共享纹理已释放且无活跃拷贝批次，执行原地 `ResizeBuffers`。
            unsafe {
                self.dxgi_swapchain.ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0),
                )
            }
            .map_err(|err| GpuError::Allocation(format!("DXGI ResizeBuffers failed: {err}")))?;

            let new_res = create_shared_target_resources(gpu, &self.d3d_device, width, height)?;
            self.resources = Some(new_res);
            self.extent = (width, height);
            Ok(())
        }

        /// 触发 `available` 信号量以便既有渲染管线按标准 `acquire -> render -> present` 契约衔接。
        pub(crate) fn signal_acquire_semaphore(
            &mut self,
            available: vk::Semaphore,
        ) -> Result<(), GpuError> {
            let _queue_guard = self
                .graphics_queue_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            // SAFETY: `available` 属于当前交换链且未处于待消费态，且已持图形队列互斥锁。
            unsafe {
                let signal = [available];
                let submit = vk::SubmitInfo::default().signal_semaphores(&signal);
                self.vk_device
                    .queue_submit(self.graphics_queue, &[submit], vk::Fence::null())
                    .map_err(GpuError::from)
            }
        }

        /// raw-byte 拷贝 Vulkan 渲染图至共享纹理，经 `KeyedMutex` 移交 D3D11 `CopyResource`，
        /// 调用 `Present(0, 0)` 并原子归零 DComp Visual 偏移后 `Commit()`。
        pub(crate) fn present(
            &mut self,
            gpu: &Gpu,
            render_finished: vk::Semaphore,
        ) -> Result<PresentOutcome, GpuError> {
            self.wait_copy_fence(gpu)?;
            let (width, height) = self.extent;
            let res = self
                .resources
                .as_ref()
                .ok_or_else(|| GpuError::Allocation("Win32DComp resources missing".into()))?;

            // SAFETY: 录制单次 raw-byte 图像拷贝并在同一次 `queue_submit` 中成对 acquire/release KeyedMutex。
            unsafe {
                gpu.device
                    .reset_command_buffer(self.copy_cmd, vk::CommandBufferResetFlags::empty())
                    .map_err(GpuError::from)?;
                gpu.device
                    .begin_command_buffer(
                        self.copy_cmd,
                        &vk::CommandBufferBeginInfo::default()
                            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                    )
                    .map_err(GpuError::from)?;

                let subresource = vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .base_mip_level(0)
                    .level_count(1)
                    .base_array_layer(0)
                    .layer_count(1);

                let pre_barriers = [
                    vk::ImageMemoryBarrier::default()
                        .image(res.vk_render_image)
                        .subresource_range(subresource)
                        .old_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                        .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                        .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                        .dst_access_mask(vk::AccessFlags::TRANSFER_READ),
                    vk::ImageMemoryBarrier::default()
                        .image(res.vk_shared_image)
                        .subresource_range(subresource)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .src_access_mask(vk::AccessFlags::empty())
                        .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE),
                ];
                gpu.device.cmd_pipeline_barrier(
                    self.copy_cmd,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &pre_barriers,
                );

                let copy_region = vk::ImageCopy::default()
                    .src_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .mip_level(0)
                            .base_array_layer(0)
                            .layer_count(1),
                    )
                    .dst_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .mip_level(0)
                            .base_array_layer(0)
                            .layer_count(1),
                    )
                    .extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    });
                gpu.device.cmd_copy_image(
                    self.copy_cmd,
                    res.vk_render_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    res.vk_shared_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[copy_region],
                );

                let post_barriers = [vk::ImageMemoryBarrier::default()
                    .image(res.vk_shared_image)
                    .subresource_range(subresource)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::MEMORY_READ)];
                gpu.device.cmd_pipeline_barrier(
                    self.copy_cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &post_barriers,
                );
                let render_restore_barrier = [vk::ImageMemoryBarrier::default()
                    .image(res.vk_render_image)
                    .subresource_range(subresource)
                    .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                    .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .dst_access_mask(
                        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                            | vk::AccessFlags::COLOR_ATTACHMENT_READ,
                    )];
                gpu.device.cmd_pipeline_barrier(
                    self.copy_cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &render_restore_barrier,
                );
                gpu.device
                    .end_command_buffer(self.copy_cmd)
                    .map_err(GpuError::from)?;

                let wait_sems = [render_finished];
                let wait_stages = [vk::PipelineStageFlags::TRANSFER];
                let cmds = [self.copy_cmd];
                let syncs = [res.vk_shared_memory];
                let acquire_keys = [KEYED_MUTEX_VULKAN_ACQUIRE_KEY];
                let release_keys = [KEYED_MUTEX_VULKAN_RELEASE_KEY];
                let timeouts = [D3D11_KEYED_MUTEX_TIMEOUT_MS];
                let mut km_info = vk::Win32KeyedMutexAcquireReleaseInfoKHR::default()
                    .acquire_syncs(&syncs)
                    .acquire_keys(&acquire_keys)
                    .acquire_timeouts(&timeouts)
                    .release_syncs(&syncs)
                    .release_keys(&release_keys);
                let submit = vk::SubmitInfo::default()
                    .wait_semaphores(&wait_sems)
                    .wait_dst_stage_mask(&wait_stages)
                    .command_buffers(&cmds)
                    .push_next(&mut km_info);
                let _queue_guard = gpu.lock_graphics_queue();
                gpu.device
                    .queue_submit(gpu.graphics_queue, &[submit], self.copy_fence)
                    .map_err(GpuError::from)?;
            }
            self.fence_in_flight = true;

            // 仅等待本帧拷贝批次完成，不调用全局 `gpu.wait_idle()`。
            self.wait_copy_fence(gpu)?;

            let res = self
                .resources
                .as_ref()
                .ok_or_else(|| GpuError::Allocation("Win32DComp resources missing".into()))?;
            // SAFETY: KeyedMutex 严格按 `1 -> 0` 交接给 D3D11，raw-byte CopyResource 写入背缓冲。
            unsafe {
                res.keyed_mutex
                    .AcquireSync(KEYED_MUTEX_D3D11_ACQUIRE_KEY, D3D11_KEYED_MUTEX_TIMEOUT_MS)
                    .map_err(|err| {
                        GpuError::Allocation(format!("IDXGIKeyedMutex::AcquireSync failed: {err}"))
                    })?;
                let copy_result = (|| -> Result<(), GpuError> {
                    let backbuffer: ID3D11Texture2D =
                        self.dxgi_swapchain.GetBuffer(0).map_err(|err| {
                            GpuError::Allocation(format!("DXGI GetBuffer(0) failed: {err}"))
                        })?;
                    self.d3d_context
                        .CopyResource(&backbuffer, &res.shared_texture);
                    Ok(())
                })();
                let _ = res.keyed_mutex.ReleaseSync(KEYED_MUTEX_D3D11_RELEASE_KEY);
                copy_result?;

                let hr = self
                    .dxgi_swapchain
                    .Present(0, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(GpuError::Allocation(format!(
                        "IDXGISwapChain1::Present(0, 0) failed: {hr:?}"
                    )));
                }
            }

            // 与 Present 同一同步点将 visual 偏移原子归零并 Commit（严禁 DwmFlush / WaitForCommitCompletion）。
            // `reset_offset()` 内部已调用 `set_offset_and_commit(0.0, 0.0)`，仅在返回 false 时兜底 Commit。
            if !self.controller.reset_offset() {
                let _ = unsafe { self.dcomp_device.Commit() };
            }
            Ok(PresentOutcome::Optimal)
        }

        /// 销毁 `Win32DComp` 后端与关联 Vulkan 资源，并解除控制器绑定。
        pub(crate) fn destroy(mut self, gpu: &Gpu) {
            self.controller.detach();
            let _ = self.wait_copy_fence(gpu);
            if let Some(res) = self.resources.take() {
                res.destroy(gpu);
            }
            // SAFETY: 拷贝围栏已完成，可安全销毁本后端独享的命令缓冲/池/围栏。
            unsafe {
                gpu.device.destroy_fence(self.copy_fence, None);
                gpu.device.destroy_command_pool(self.copy_pool, None);
            }
        }
    }

    fn create_shared_target_resources(
        gpu: &Gpu,
        d3d_device: &ID3D11Device,
        width: u32,
        height: u32,
    ) -> Result<SharedTargetResources, GpuError> {
        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_TYPELESS,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0
                | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0) as u32,
        };
        let mut shared_texture: Option<ID3D11Texture2D> = None;
        // SAFETY: `d3d_device` 有效，描述结构体完整。
        unsafe { d3d_device.CreateTexture2D(&tex_desc, None, Some(&mut shared_texture)) }.map_err(
            |err| GpuError::Allocation(format!("D3D11 CreateTexture2D shared failed: {err}")),
        )?;
        let shared_texture = shared_texture.ok_or_else(|| {
            GpuError::Allocation("D3D11 CreateTexture2D returned null texture".into())
        })?;
        let keyed_mutex: IDXGIKeyedMutex = shared_texture
            .cast()
            .map_err(|err| GpuError::Allocation(format!("cast IDXGIKeyedMutex failed: {err}")))?;
        let dxgi_resource: IDXGIResource1 = shared_texture
            .cast()
            .map_err(|err| GpuError::Allocation(format!("cast IDXGIResource1 failed: {err}")))?;
        // SAFETY: 导出 NT 句柄供 Vulkan `VK_KHR_external_memory_win32` 零拷贝导入。
        let shared_handle = unsafe {
            dxgi_resource.CreateSharedHandle(
                None,
                DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
                None,
            )
        }
        .map_err(|err| {
            GpuError::Allocation(format!("IDXGIResource1::CreateSharedHandle failed: {err}"))
        })?;

        let imported = unsafe { import_shared_d3d11_image(gpu, shared_handle, width, height) }
            .inspect_err(|_| unsafe {
                let _ = CloseHandle(shared_handle);
            })?;

        let (vk_render_image, vk_render_memory, vk_render_view) =
            create_local_render_target(gpu, width, height).inspect_err(|_| unsafe {
                gpu.device.destroy_image(imported.0, None);
                gpu.device.free_memory(imported.1, None);
                let _ = CloseHandle(shared_handle);
            })?;

        Ok(SharedTargetResources {
            shared_texture,
            keyed_mutex,
            shared_handle,
            vk_shared_image: imported.0,
            vk_shared_memory: imported.1,
            vk_render_image,
            vk_render_memory,
            vk_render_view,
        })
    }

    unsafe fn import_shared_d3d11_image(
        gpu: &Gpu,
        shared_handle: HANDLE,
        width: u32,
        height: u32,
    ) -> Result<(vk::Image, vk::DeviceMemory), GpuError> {
        let handle_type = vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE;
        let mut ext_image_info =
            vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);
        let image = unsafe {
            gpu.device.create_image(
                &vk::ImageCreateInfo::default()
                    .flags(vk::ImageCreateFlags::MUTABLE_FORMAT)
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::B8G8R8A8_SRGB)
                    .extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(
                        vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::COLOR_ATTACHMENT,
                    )
                    .initial_layout(vk::ImageLayout::UNDEFINED)
                    .push_next(&mut ext_image_info),
                None,
            )
        }
        .map_err(GpuError::from)?;

        let requirements = unsafe { gpu.device.get_image_memory_requirements(image) };
        let ext_win32 = ash::khr::external_memory_win32::Device::new(&gpu.instance, &gpu.device);
        let mut handle_props = vk::MemoryWin32HandlePropertiesKHR::default();
        if let Err(err) = unsafe {
            ext_win32.get_memory_win32_handle_properties(
                handle_type,
                shared_handle.0 as vk::HANDLE,
                &mut handle_props,
            )
        } {
            unsafe { gpu.device.destroy_image(image, None) };
            return Err(GpuError::from(err));
        }

        let allowed_bits = requirements.memory_type_bits & handle_props.memory_type_bits;
        let Some(type_index) = gpu.external_memory_type_index_for_bits(allowed_bits) else {
            unsafe { gpu.device.destroy_image(image, None) };
            return Err(GpuError::Allocation(
                "no compatible memory type for Win32DComp shared texture".into(),
            ));
        };

        let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
            .handle_type(handle_type)
            .handle(shared_handle.0 as vk::HANDLE);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(type_index)
            .push_next(&mut import_win32)
            .push_next(&mut dedicated);
        let memory = match unsafe { gpu.device.allocate_memory(&alloc_info, None) } {
            Ok(mem) => mem,
            Err(err) => {
                unsafe { gpu.device.destroy_image(image, None) };
                return Err(GpuError::from(err));
            }
        };

        if let Err(err) = unsafe { gpu.device.bind_image_memory(image, memory, 0) } {
            unsafe {
                gpu.device.destroy_image(image, None);
                gpu.device.free_memory(memory, None);
            }
            return Err(GpuError::from(err));
        }
        Ok((image, memory))
    }

    fn create_local_render_target(
        gpu: &Gpu,
        width: u32,
        height: u32,
    ) -> Result<(vk::Image, vk::DeviceMemory, vk::ImageView), GpuError> {
        let format = crate::pipeline::COLOR_FORMAT;
        // SAFETY: 在本设备创建供 `Renderer` 直接渲染的 `B8G8R8A8_SRGB` 图像。
        unsafe {
            let image = gpu
                .device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(
                            vk::ImageUsageFlags::COLOR_ATTACHMENT
                                | vk::ImageUsageFlags::TRANSFER_SRC
                                | vk::ImageUsageFlags::TRANSFER_DST,
                        )
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(GpuError::from)?;
            let req = gpu.device.get_image_memory_requirements(image);
            let Some(mem_type) = gpu.external_memory_type_index_for_bits(req.memory_type_bits)
            else {
                gpu.device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no memory type for Win32DComp local render image".into(),
                ));
            };
            let memory = gpu
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(mem_type),
                    None,
                )
                .map_err(|err| {
                    gpu.device.destroy_image(image, None);
                    GpuError::from(err)
                })?;
            if let Err(err) = gpu.device.bind_image_memory(image, memory, 0) {
                gpu.device.destroy_image(image, None);
                gpu.device.free_memory(memory, None);
                return Err(GpuError::from(err));
            }
            let view = gpu
                .device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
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
                .map_err(|err| {
                    gpu.device.destroy_image(image, None);
                    gpu.device.free_memory(memory, None);
                    GpuError::from(err)
                })?;
            Ok((image, memory, view))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_swapchain_backend_requires_hardware_win32_and_interop_extensions() {
        let full_hw = SwapchainBackendInputs {
            is_windows: true,
            is_software_rasterizer: false,
            has_external_memory_win32: true,
            has_win32_keyed_mutex: true,
            allow_win32_dcomp: true,
        };
        assert_eq!(
            select_swapchain_backend(full_hw),
            SwapchainBackend::Win32DComp
        );
        assert!(select_swapchain_backend(full_hw).is_win32_dcomp());

        // 非 Windows 一律回退 VulkanKhr
        assert_eq!(
            select_swapchain_backend(SwapchainBackendInputs {
                is_windows: false,
                ..full_hw
            }),
            SwapchainBackend::VulkanKhr
        );
        // 软光栅（Lavapipe）一律回退 VulkanKhr
        assert_eq!(
            select_swapchain_backend(SwapchainBackendInputs {
                is_software_rasterizer: true,
                ..full_hw
            }),
            SwapchainBackend::VulkanKhr
        );
        // 缺失 VK_KHR_external_memory_win32 回退 VulkanKhr
        assert_eq!(
            select_swapchain_backend(SwapchainBackendInputs {
                has_external_memory_win32: false,
                ..full_hw
            }),
            SwapchainBackend::VulkanKhr
        );
        // 缺失 VK_KHR_win32_keyed_mutex 回退 VulkanKhr
        assert_eq!(
            select_swapchain_backend(SwapchainBackendInputs {
                has_win32_keyed_mutex: false,
                ..full_hw
            }),
            SwapchainBackend::VulkanKhr
        );
        // 窗口策略未启用（如幽灵窗/纯穿透浮窗）回退 VulkanKhr
        assert_eq!(
            select_swapchain_backend(SwapchainBackendInputs {
                allow_win32_dcomp: false,
                ..full_hw
            }),
            SwapchainBackend::VulkanKhr
        );
    }

    #[test]
    fn compute_dcomp_anchor_offset_tracks_top_left_edge_delta_and_saturates() {
        assert_eq!(compute_dcomp_anchor_offset(100, 200, 80, 170), (20.0, 30.0));
        assert_eq!(
            compute_dcomp_anchor_offset(100, 200, 120, 250),
            (-20.0, -50.0)
        );
        assert_eq!(compute_dcomp_anchor_offset(100, 200, 100, 200), (0.0, 0.0));
        // 极值饱和防溢出
        assert_eq!(
            compute_dcomp_anchor_offset(i32::MIN, i32::MAX, 1, -1),
            (i32::MIN as f32, i32::MAX as f32)
        );
    }

    #[test]
    fn dxgi_alpha_mode_matches_adr_0128_contract() {
        assert_eq!(dxgi_alpha_mode_value(CompositeAlphaMode::PreMultiplied), 1);
        assert_eq!(dxgi_alpha_mode_value(CompositeAlphaMode::Opaque), 3);
    }

    #[test]
    fn keyed_mutex_keys_alternate_between_vulkan_and_d3d11() {
        assert_eq!(KEYED_MUTEX_VULKAN_ACQUIRE_KEY, 0);
        assert_eq!(KEYED_MUTEX_VULKAN_RELEASE_KEY, 1);
        assert_eq!(
            KEYED_MUTEX_D3D11_ACQUIRE_KEY,
            KEYED_MUTEX_VULKAN_RELEASE_KEY
        );
        assert_eq!(
            KEYED_MUTEX_D3D11_RELEASE_KEY,
            KEYED_MUTEX_VULKAN_ACQUIRE_KEY
        );
    }

    #[test]
    fn controller_tracks_offset_and_clamps_opacity_without_binding() {
        let ctrl = Win32DCompVisualController::new_shared();
        assert!(!ctrl.is_attached());
        assert_eq!(ctrl.current_offset(), (0.0, 0.0));
        assert_eq!(ctrl.current_opacity(), 1.0);

        assert!(!ctrl.set_offset(12.5, -8.0));
        assert_eq!(ctrl.current_offset(), (12.5, -8.0));

        assert!(!ctrl.set_offset(f32::NAN, f32::INFINITY));
        assert_eq!(ctrl.current_offset(), (0.0, 0.0));

        assert!(!ctrl.set_opacity(-0.5));
        assert_eq!(ctrl.current_opacity(), 0.0);
        assert!(!ctrl.set_opacity(1.5));
        assert_eq!(ctrl.current_opacity(), 1.0);
        assert!(!ctrl.set_opacity(f32::NAN));
        assert_eq!(ctrl.current_opacity(), 1.0);
    }
}

#[cfg(all(test, windows))]
mod dcomp_warp_tests {
    use super::platform::DCompVisualBinding;
    use super::*;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
        ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionCreateDevice, IDCompositionDevice,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
        DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
        IDXGIDevice, IDXGIFactory2,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, HDC, ReleaseDC,
        SelectObject,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOREDIRECTIONBITMAP, WS_POPUP,
    };
    use windows::core::{BOOL, Interface, s, w};

    type PrintWindowFn = unsafe extern "system" fn(HWND, HDC, u32) -> BOOL;
    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

    struct ScopedHwnd(HWND);

    impl Drop for ScopedHwnd {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: 由本测试创建的隐藏顶层窗口，退出作用域时销毁。
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
    }

    fn resolve_print_window() -> Option<PrintWindowFn> {
        // SAFETY: `user32.dll` 为进程必载系统库，函数签名与 Win32 `PrintWindow` 严格一致。
        unsafe {
            let module = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc = GetProcAddress(module, s!("PrintWindow"))?;
            Some(core::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                PrintWindowFn,
            >(proc))
        }
    }

    #[test]
    fn win32_dcomp_warp_lifecycle_offset_opacity_resize_and_print_window() {
        // 1. 创建真实隐藏顶层 HWND（带 WS_EX_NOREDIRECTIONBITMAP）。
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                w!("STATIC"),
                w!("unbound-gpu-dcomp-warp-test"),
                WS_POPUP,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
        }
        .expect("CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP) failed");
        let _scoped_hwnd = ScopedHwnd(hwnd);

        // 2. 使用 D3D_DRIVER_TYPE_WARP 创建真实 ID3D11Device 与上下文。
        let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut d3d_device: Option<ID3D11Device> = None;
        let mut d3d_context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                Some(&mut d3d_context),
            )
        }
        .expect("D3D11CreateDevice(WARP) failed");
        let d3d_device = d3d_device.expect("WARP d3d_device is null");
        let d3d_context = d3d_context.expect("WARP d3d_context is null");

        // 3. 创建 IDCompositionDevice、Target、Visual、EffectGroup 与 Composition SwapChain。
        let dxgi_device: IDXGIDevice = d3d_device.cast().expect("cast IDXGIDevice failed");
        let dxgi_factory: IDXGIFactory2 =
            unsafe { CreateDXGIFactory1() }.expect("CreateDXGIFactory1 failed");

        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: 320,
            Height: 240,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let dxgi_swapchain =
            unsafe { dxgi_factory.CreateSwapChainForComposition(&d3d_device, &sc_desc, None) }
                .expect("CreateSwapChainForComposition failed");

        let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device) }
            .expect("DCompositionCreateDevice failed");
        let dcomp_target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd, true) }
            .expect("CreateTargetForHwnd failed");
        let dcomp_visual = unsafe { dcomp_device.CreateVisual() }.expect("CreateVisual failed");
        let dcomp_effect_group =
            unsafe { dcomp_device.CreateEffectGroup() }.expect("CreateEffectGroup failed");
        unsafe {
            dcomp_visual
                .SetEffect(&dcomp_effect_group)
                .expect("SetEffect failed");
            dcomp_visual
                .SetContent(&dxgi_swapchain)
                .expect("SetContent failed");
            dcomp_target.SetRoot(&dcomp_visual).expect("SetRoot failed");
            dcomp_device.Commit().expect("initial DComp Commit failed");
        }

        // 4. 绑定 Win32DCompVisualController，实测偏移锚定与视觉隐身。
        let controller = Win32DCompVisualController::new_shared();
        controller.attach(DCompVisualBinding::new(
            dcomp_device.clone(),
            dcomp_visual.clone(),
            dcomp_effect_group.clone(),
        ));
        assert!(controller.is_attached());

        let (dx, dy) = compute_dcomp_anchor_offset(100, 200, 80, 170);
        assert_eq!((dx, dy), (20.0, 30.0));
        assert!(controller.set_offset(dx, dy));
        assert_eq!(controller.current_offset(), (20.0, 30.0));
        assert!(controller.commit());

        assert!(controller.set_opacity(0.0));
        assert_eq!(controller.current_opacity(), 0.0);
        assert!(controller.set_opacity(1.0));
        assert_eq!(controller.current_opacity(), 1.0);
        assert!(controller.commit());

        // 5. 实测 ResizeBuffers + 清屏渲染 + Present(0, 0) + 同批次归零 offset & Commit。
        unsafe {
            dxgi_swapchain
                .ResizeBuffers(
                    0,
                    480,
                    360,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .expect("ResizeBuffers failed");
            let backbuffer: ID3D11Texture2D =
                dxgi_swapchain.GetBuffer(0).expect("GetBuffer(0) failed");
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            d3d_device
                .CreateRenderTargetView(&backbuffer, None, Some(&mut rtv))
                .expect("CreateRenderTargetView failed");
            let rtv = rtv.expect("RTV is null");
            let clear_color = [0.15_f32, 0.45_f32, 0.85_f32, 1.0_f32];
            d3d_context.ClearRenderTargetView(&rtv, &clear_color);
            drop(rtv);
            drop(backbuffer);

            let hr = dxgi_swapchain.Present(0, DXGI_PRESENT(0));
            assert!(hr.is_ok(), "Present(0, 0) failed: {hr:?}");
        }
        assert!(controller.reset_offset());
        assert_eq!(controller.current_offset(), (0.0, 0.0));
        assert!(controller.commit());

        // 6. 实测 PrintWindow(PW_RENDERFULLCONTENT) 调用安全无崩溃且返回有效 BOOL。
        let print_window = resolve_print_window().expect("resolve PrintWindow failed");
        unsafe {
            let screen_dc = GetDC(Some(hwnd));
            assert!(!screen_dc.is_invalid(), "GetDC returned invalid HDC");
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            assert!(!mem_dc.is_invalid(), "CreateCompatibleDC failed");
            let bitmap = CreateCompatibleBitmap(screen_dc, 480, 360);
            assert!(!bitmap.is_invalid(), "CreateCompatibleBitmap failed");
            let prev_obj = SelectObject(mem_dc, bitmap.into());
            let _pw_ok = print_window(hwnd, mem_dc, PW_RENDERFULLCONTENT);
            let _ = SelectObject(mem_dc, prev_obj);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(Some(hwnd), screen_dc);
        }

        // 7. 解除绑定并有序销毁 COM 对象与 HWND（由 _scoped_hwnd 自动 DestroyWindow）。
        controller.detach();
        assert!(!controller.is_attached());
        drop(dcomp_effect_group);
        drop(dcomp_visual);
        drop(dcomp_target);
        drop(dcomp_device);
        drop(dxgi_swapchain);
        drop(dxgi_factory);
        drop(dxgi_device);
        drop(d3d_context);
        drop(d3d_device);
    }
}
