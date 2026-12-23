//! Vulkan 1.3 设备初始化。
//!
//! 渲染器所需的全部能力在此一次性请求并校验：
//!
//! * `bufferDeviceAddress` — Push Constant 直接携带设备物理地址（BDA）；
//! * `descriptorIndexing`（Bindless）— 全局单个描述符集管理所有纹理；
//! * `dynamicRendering` — 免去 `VkRenderPass`/`VkFramebuffer` 样板代码；
//! * `synchronization2` + `timelineSemaphore` — 队列族屏障与多帧完成度追踪；
//! * `multiDrawIndirect` + `drawIndirectCount` — GPU 生成并驱动间接绘制命令。
//!
//! 不满足上述能力的设备会被直接拒绝，而非静默退化到慢速路径。
//!
//! 本模块是 crate 中唯一不可避免包含大量 `unsafe` 的地方：它是对 Vulkan C API 的
//! 薄封装。每个 `unsafe` 块前均注明其安全性不变量，所有句柄归 [`Gpu`] 所有，
//! 并在 [`Gpu::destroy`] 中严格释放一次。
#![allow(unsafe_op_in_unsafe_fn)]

use core::ffi::{CStr, c_char};
use std::sync::atomic::{AtomicU64, Ordering};

use ash::vk;

/// 缓冲区内存的分配来源策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MemoryKind {
    /// 高速显存（CPU 不可见），上传需经暂存缓冲区。
    DeviceLocal,
    /// CPU 可见且一致的内存，适用于频繁重写的小型数据。
    HostVisible,
    /// CPU 可见且优先设备本地的内存（ReBAR / Smart Access Memory）。
    HostVisibleDeviceLocal,
}

/// 从设备的 `memory_types` 中为 `kind` 挑选合适的内存类型。
///
/// `bits` 为资源的 `memoryTypeBits`：不在该掩码内的类型无论属性如何均不可用。
///
/// 优先级阶梯非常关键：独显通常报告三类堆——纯显存（`DEVICE_LOCAL`）、
/// 系统内存（`HOST_VISIBLE`）以及 CPU 可映射的小块显存窗口（NVIDIA 上约两百 MB，
/// 同时具备设备本地与宿主可见属性）。若将 [`MemoryKind::DeviceLocal`] 优先分配到
/// 该窗口，会把所有内存池、排序键缓冲区和图集限制在该窗口大小内，导致显存明明充足
/// 却报 `ERROR_OUT_OF_DEVICE_MEMORY`。因此纯 `DEVICE_LOCAL` 始终优先，仅在无其他
/// 选择时才回退到可映射显存窗口。
fn choose_memory_type(types: &[vk::MemoryType], bits: u32, kind: MemoryKind) -> Option<u32> {
    use vk::MemoryPropertyFlags as Flags;

    let coherent = Flags::HOST_VISIBLE | Flags::HOST_COHERENT;
    let local = Flags::DEVICE_LOCAL;

    let find = |test: &dyn Fn(Flags) -> bool| {
        types.iter().enumerate().find_map(|(index, ty)| {
            let allowed = bits & (1 << index) != 0;
            (allowed && test(ty.property_flags)).then_some(index as u32)
        })
    };

    match kind {
        // 高速纯显存，不在宿主端映射。
        MemoryKind::DeviceLocal => {
            find(&|flags| flags.contains(local) && !flags.contains(coherent))
                .or_else(|| find(&|flags| flags.contains(local)))
        }
        // ReBAR / SAM：CPU 可直接写入的显存。
        MemoryKind::HostVisibleDeviceLocal => {
            find(&|flags| flags.contains(local) && flags.contains(coherent))
                .or_else(|| find(&|flags| flags.contains(coherent)))
        }
        // 暂存区：优先系统内存，避免占用有限的 ReBAR 显存映射窗口。
        MemoryKind::HostVisible => {
            find(&|flags| flags.contains(coherent) && !flags.contains(local))
                .or_else(|| find(&|flags| flags.contains(coherent)))
        }
    }
}

/// 为跨 API / 外部显存句柄选择驱动兼容的内存类型索引（带多级回退探测）。
///
/// 优先选择设备本地内存（`DEVICE_LOCAL`）；若外部句柄的 `memoryTypeBits` 仅允许宿主可见
/// 或其他驱动特定堆，则依次回退至 `HOST_VISIBLE | HOST_COHERENT` 与首个被允许的合法位索引。
#[must_use]
pub fn choose_external_memory_type(types: &[vk::MemoryType], bits: u32) -> Option<u32> {
    choose_memory_type(types, bits, MemoryKind::DeviceLocal)
        .or_else(|| choose_memory_type(types, bits, MemoryKind::HostVisible))
        .or_else(|| {
            (0..types.len())
                .find(|&index| index < 32 && (bits & (1u32 << index)) != 0)
                .map(|index| index as u32)
        })
}

/// 渲染器与驱动协商启用的全部能力快照。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuFeatures {
    pub buffer_device_address: bool,
    pub descriptor_indexing: bool,
    pub runtime_descriptor_array: bool,
    pub partially_bound_descriptors: bool,
    pub update_after_bind: bool,
    pub dynamic_rendering: bool,
    pub synchronization2: bool,
    pub timeline_semaphore: bool,
    pub multi_draw_indirect: bool,
    pub draw_indirect_count: bool,
    /// `drawIndirectFirstInstance`：允许间接绘制命令使用非零 `firstInstance`。
    ///
    /// 若未启用，驱动可忽略 `firstInstance`，导致首个批次之后的每个绘制批次
    /// 都重复绘制第一批的图元。MDI 压缩为每个 `(layer, barrier, variant)` 组
    /// 生成独立批次，因此该特性为硬性必需。
    pub draw_indirect_first_instance: bool,
    pub shader_int64: bool,
    pub shader_float64: bool,
    pub independent_blend: bool,
    /// `shaderDemoteToHelperInvocation`：在 `--target-env=vulkan1.3` 下，
    /// 片元着色器中的 `discard` 会编译为 `OpDemoteToHelperInvocation`。
    /// 未启用该特性就创建此类模块属于非法用法
    /// （`VUID-VkShaderModuleCreateInfo-pCode-08740`）。
    ///
    /// Vulkan 1.2 设备上该特性来自
    /// `VK_EXT_shader_demote_to_helper_invocation`，而非 1.3 核心。
    pub shader_demote_to_helper_invocation: bool,
    /// `hostQueryReset`：允许宿主端在帧间直接重置查询池。
    pub host_query_reset: bool,
    pub sampler_anisotropy: bool,
    /// `swapchainMaintenance1`：允许向操作系统提交呈现围栏并指定呈现缩放行为。
    ///
    /// 仅当扩展与特性同时启用时为 true——仅有扩展名并不代表特性已开启。
    pub swapchain_maintenance1: bool,
    pub present_wait: bool,
    /// `presentId`：允许为每次呈现标记递增 ID。
    ///
    /// 低延迟呈现路径 `VK_KHR_present_wait` 依赖此特性。
    pub present_id: bool,
    /// `presentModeFifoLatestReady`：允许交换链使用 `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT`。
    ///
    /// 仅当 `VK_KHR/EXT_present_mode_fifo_latest_ready` 扩展与其特性同时启用时为 true。
    pub present_mode_fifo_latest_ready: bool,
    /// `textureCompressionBC`：可选硬件特性，启用原生 BC7 等块压缩纹理采样。
    pub texture_compression_bc: bool,
    /// 当持久化池位于 ReBAR 宿主可见显存时为 true。
    pub rebar: bool,
    /// `VK_KHR_external_memory_win32` 已启用，支持 Windows DXGI / D3D11/D3D12 外部显存零拷贝导入。
    pub external_memory_win32: bool,
    /// `VK_KHR_external_semaphore_win32` 已启用，支持 Windows 跨 API 外部信号量同步。
    pub external_semaphore_win32: bool,
    /// `VK_KHR_win32_keyed_mutex` 已启用，支持 D3D11 KeyedMutex 跨 API 显存互斥同步。
    pub win32_keyed_mutex: bool,
}

/// 物理设备的 Windows DXGI 适配器本地唯一标识符（LUID）与节点掩码快照。
///
/// 对应 Vulkan 1.1+ 核心结构体 `VkPhysicalDeviceIDProperties` 中的
/// `deviceLUID`、`deviceLUIDValid` 与 `deviceNodeMask`，供上层匹配
/// D3D11 / DXGI `IDXGIAdapter`（`DXGI_ADAPTER_DESC::AdapterLuid`），避免跨显卡导入共享纹理失败。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PhysicalDeviceLuid {
    /// 8 字节原始 LUID（小端序：前 4 字节为 `LowPart`，后 4 字节为 `HighPart`）。
    pub bytes: [u8; 8],
    /// 物理设备在多 GPU 节点掩码中的位置（`deviceNodeMask`）。
    pub node_mask: u32,
}

impl PhysicalDeviceLuid {
    /// 从原始 `VkPhysicalDeviceIDProperties` 字段构造；当 `valid` 为 false 或全零字节时返回 `None`。
    #[must_use]
    pub const fn from_vk_raw(bytes: [u8; 8], valid: bool, node_mask: u32) -> Option<Self> {
        if !valid || u64::from_le_bytes(bytes) == 0 {
            return None;
        }
        Some(Self { bytes, node_mask })
    }

    /// 转换为 Windows `LUID` 的 `(LowPart, HighPart)` 整数对，便于直接与
    /// `DXGI_ADAPTER_DESC::AdapterLuid` 逐字段比对。
    #[must_use]
    pub const fn as_win32_parts(self) -> (u32, i32) {
        let low = u32::from_le_bytes([self.bytes[0], self.bytes[1], self.bytes[2], self.bytes[3]]);
        let high = i32::from_le_bytes([self.bytes[4], self.bytes[5], self.bytes[6], self.bytes[7]]);
        (low, high)
    }

    /// 以 64 位无符号整数形式返回（小端序）。
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        u64::from_le_bytes(self.bytes)
    }

    /// 判断是否与指定的 Windows `(LowPart, HighPart)` 适配器 LUID 一致。
    #[must_use]
    pub const fn matches_win32_luid(self, low_part: u32, high_part: i32) -> bool {
        let (low, high) = self.as_win32_parts();
        low == low_part && high == high_part
    }
}

/// Windows 跨 API 外部显存与同步扩展能力快照。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Win32ExternalSyncCapabilities {
    /// 是否已启用 `VK_KHR_external_memory_win32`（共享显存句柄导入基础）。
    pub external_memory_win32: bool,
    /// 是否已启用 `VK_KHR_external_semaphore_win32`（跨 API 信号量同步）。
    pub external_semaphore_win32: bool,
    /// 是否已启用 `VK_KHR_win32_keyed_mutex`（D3D11 KeyedMutex 同步）。
    pub win32_keyed_mutex: bool,
}

impl Win32ExternalSyncCapabilities {
    /// 当前设备是否至少支持一种 Win32 跨 API 同步扩展。
    #[must_use]
    pub const fn supports_any_sync(self) -> bool {
        self.external_semaphore_win32 || self.win32_keyed_mutex
    }

    /// 当前设备是否同时具备共享显存导入与至少一种跨 API 同步能力。
    #[must_use]
    pub const fn supports_synced_zero_copy(self) -> bool {
        self.external_memory_win32 && self.supports_any_sync()
    }

    /// 校验所需的 Win32 外部显存与同步扩展是否已启用；缺失时返回结构化 [`GpuError::UnsupportedFeatures`]。
    ///
    /// # Errors
    /// 当一项或多项请求的扩展未启用时返回 [`GpuError::UnsupportedFeatures`]，列表按固定顺序包含缺失扩展名。
    pub fn validate_requirements(
        self,
        require_memory: bool,
        require_keyed_mutex: bool,
        require_external_semaphore: bool,
    ) -> Result<(), GpuError> {
        let mut missing = Vec::new();
        if require_memory && !self.external_memory_win32 {
            missing.push("VK_KHR_external_memory_win32");
        }
        if require_keyed_mutex && !self.win32_keyed_mutex {
            missing.push("VK_KHR_win32_keyed_mutex");
        }
        if require_external_semaphore && !self.external_semaphore_win32 {
            missing.push("VK_KHR_external_semaphore_win32");
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(GpuError::UnsupportedFeatures(missing))
        }
    }
}

/// 压缩纹理当前激活的渲染后端路径。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CompressedTextureBackend {
    /// 硬件原生 `VK_FORMAT_BC7_UNORM_BLOCK` 采样路径。
    NativeBc7,
    /// 设备不支持 BC7 时透明回退至 RGBA8 纹理路径。
    Rgba8Fallback,
}

/// 设备压缩纹理硬件能力与当前生效后端快照。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CompressedTextureCapabilities {
    /// 是否同时支持 `textureCompressionBC` 特性与 `BC7_UNORM_BLOCK` 线性采样/传输格式能力。
    pub supports_bc7: bool,
    /// 当前生效的压缩纹理后端路径。
    pub active_backend: CompressedTextureBackend,
}

/// GPU 显存预算遥测的显式可用性状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum VramBudgetAvailability {
    /// 硬件 GPU 且驱动已启用 `VK_EXT_memory_budget`，预算与占用来自真实驱动查询。
    Available,
    /// 驱动不支持 `VK_EXT_memory_budget` 扩展（或尚未附着有效 GPU 设备）。
    #[default]
    ExtensionUnsupported,
    /// 当前设备为 CPU 软光栅实现（如 Mesa Lavapipe / SwiftShader），其堆由系统内存模拟。
    SoftwareRasterizer,
}

/// GPU 设备本地显存预算、实际占用与单张 2D 纹理尺寸上限遥测快照。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuVramTelemetry {
    /// 所有 `DEVICE_LOCAL` 显存堆的总容量（字节）。
    pub device_local_total_bytes: u64,
    /// 驱动报告的当前可用显存预算（字节，已按单堆 `heap_budget.min(heap.size)` 钳位）；
    /// 不支持 `VK_EXT_memory_budget` 时回退为 `device_local_total_bytes`。
    pub budget_bytes: u64,
    /// 驱动报告的当前进程显存占用（字节）；不支持 `VK_EXT_memory_budget` 时回退为调用方传入的 `tracked_vram_bytes`。
    pub usage_bytes: u64,
    /// 当前设备是否已协商启用 `VK_EXT_memory_budget` 扩展。
    pub supports_memory_budget_ext: bool,
    /// 物理设备支持的单张 2D 纹理最大边长（`limits.maxImageDimension2D`，像素）。
    pub max_image_dimension_2d: u32,
    /// 当前设备是否为 CPU 软光栅实现（如 Lavapipe / SwiftShader）。
    pub is_software_rasterizer: bool,
    /// 驱动显存预算遥测的显式可用性状态（绝不将不可用静默伪造为真实硬件 `0`）。
    pub availability: VramBudgetAvailability,
}

impl GpuVramTelemetry {
    /// 计算剩余可用显存预算（字节），采用饱和减法避免 `usage_bytes > budget_bytes` 时下溢。
    #[must_use]
    pub const fn remaining_budget_bytes(&self) -> u64 {
        self.budget_bytes.saturating_sub(self.usage_bytes)
    }

    /// 仅当硬件设备启用 `VK_EXT_memory_budget` 且可用时返回驱动实时预算字节数。
    #[must_use]
    pub const fn driver_budget_bytes(&self) -> Option<u64> {
        if matches!(self.availability, VramBudgetAvailability::Available) {
            Some(self.budget_bytes)
        } else {
            None
        }
    }

    /// 仅当硬件设备启用 `VK_EXT_memory_budget` 且可用时返回驱动实时占用字节数。
    #[must_use]
    pub const fn driver_usage_bytes(&self) -> Option<u64> {
        if matches!(self.availability, VramBudgetAvailability::Available) {
            Some(self.usage_bytes)
        } else {
            None
        }
    }
}

/// 统计物理设备内存属性中所有 `DEVICE_LOCAL` 显存堆的总容量（字节）。
#[must_use]
pub fn sum_device_local_heap_bytes(memory_properties: &vk::PhysicalDeviceMemoryProperties) -> u64 {
    let heap_count =
        (memory_properties.memory_heap_count as usize).min(memory_properties.memory_heaps.len());
    let mut total = 0u64;
    for heap in &memory_properties.memory_heaps[..heap_count] {
        if heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL) {
            total = total.saturating_add(heap.size);
        }
    }
    total
}

/// 依据显存堆属性与可选的 `VK_EXT_memory_budget` 原始数组构建 [`GpuVramTelemetry`]。
///
/// 当 `heap_budget` 与 `heap_usage` 均提供时，仅累加 `DEVICE_LOCAL` 堆对应的预算与占用，
/// 并对单堆预算执行 `heap_budget.min(heap.size)` 钳位以防范驱动违约上报；
/// 否则回退为 `budget_bytes = device_local_total_bytes` 与 `usage_bytes = tracked_vram_bytes`。
#[must_use]
pub fn build_gpu_vram_telemetry(
    memory_properties: &vk::PhysicalDeviceMemoryProperties,
    heap_budget: Option<&[u64]>,
    heap_usage: Option<&[u64]>,
    tracked_vram_bytes: u64,
    max_image_dimension_2d: u32,
) -> GpuVramTelemetry {
    build_gpu_vram_telemetry_with_device_kind(
        memory_properties,
        heap_budget,
        heap_usage,
        tracked_vram_bytes,
        max_image_dimension_2d,
        false,
    )
}

/// 带软光栅设备标记的 [`GpuVramTelemetry`] 构建入口。
///
/// 对每个 `DEVICE_LOCAL` 堆执行 `heap_budget.min(heap.size)` 钳位，并根据设备类型与扩展状态
/// 显式填写 [`VramBudgetAvailability`]。
#[must_use]
pub fn build_gpu_vram_telemetry_with_device_kind(
    memory_properties: &vk::PhysicalDeviceMemoryProperties,
    heap_budget: Option<&[u64]>,
    heap_usage: Option<&[u64]>,
    tracked_vram_bytes: u64,
    max_image_dimension_2d: u32,
    is_software_rasterizer: bool,
) -> GpuVramTelemetry {
    let device_local_total_bytes = sum_device_local_heap_bytes(memory_properties);
    let Some((budgets, usages)) = heap_budget.zip(heap_usage) else {
        let availability = if is_software_rasterizer {
            VramBudgetAvailability::SoftwareRasterizer
        } else {
            VramBudgetAvailability::ExtensionUnsupported
        };
        return GpuVramTelemetry {
            device_local_total_bytes,
            budget_bytes: device_local_total_bytes,
            usage_bytes: tracked_vram_bytes,
            supports_memory_budget_ext: false,
            max_image_dimension_2d,
            is_software_rasterizer,
            availability,
        };
    };

    let heap_count = (memory_properties.memory_heap_count as usize)
        .min(memory_properties.memory_heaps.len())
        .min(budgets.len())
        .min(usages.len());
    let mut budget_bytes = 0u64;
    let mut usage_bytes = 0u64;
    for (index, heap) in memory_properties.memory_heaps[..heap_count]
        .iter()
        .enumerate()
    {
        if heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL) {
            // 防范驱动违约上报 `heapBudget > heap.size` 导致预算大于物理堆容量。
            let clamped_budget = budgets[index].min(heap.size);
            budget_bytes = budget_bytes.saturating_add(clamped_budget);
            usage_bytes = usage_bytes.saturating_add(usages[index]);
        }
    }

    let availability = if is_software_rasterizer {
        VramBudgetAvailability::SoftwareRasterizer
    } else {
        VramBudgetAvailability::Available
    };

    GpuVramTelemetry {
        device_local_total_bytes,
        budget_bytes,
        usage_bytes,
        supports_memory_budget_ext: true,
        max_image_dimension_2d,
        is_software_rasterizer,
        availability,
    }
}

impl GpuFeatures {
    /// 架构正常运行不可或缺的核心特性集合。
    #[must_use]
    pub fn missing_required(&self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if !self.buffer_device_address {
            missing.push("bufferDeviceAddress");
        }
        if !self.descriptor_indexing {
            missing.push("descriptorIndexing");
        }
        if !self.dynamic_rendering {
            missing.push("dynamicRendering");
        }
        if !self.synchronization2 {
            missing.push("synchronization2");
        }
        if !self.timeline_semaphore {
            missing.push("timelineSemaphore");
        }
        if !self.draw_indirect_first_instance {
            missing.push("drawIndirectFirstInstance");
        }
        if !self.multi_draw_indirect {
            missing.push("multiDrawIndirect");
        }
        if !self.draw_indirect_count {
            missing.push("drawIndirectCount");
        }
        if !self.shader_demote_to_helper_invocation {
            missing.push("shaderDemoteToHelperInvocation");
        }
        missing
    }
}

/// Vulkan 初始化与资源创建阶段的详细诊断快照。
///
/// 当 Windows 10 旧驱动、缺失 Vulkan Runtime 或特性不满足导致初始化失败时，
/// 该结构记录精确的失败阶段、加载器版本、实例/设备扩展协商结果与候选物理设备详情，
/// 供 [`GpuError::diagnostic_report`] 输出完整的定位信息。
#[derive(Clone, Debug, Default)]
pub struct GpuInitDiagnostics {
    /// 当前执行或失败所处的阶段名称（如 `"vkCreateInstance"`、`"vkCreateDevice"`）。
    pub stage: &'static str,
    /// Vulkan 加载器报告的最高实例 API 版本 `(major, minor, patch)`。
    pub loader_api_version: Option<(u32, u32, u32)>,
    /// 实际请求创建的实例 API 版本 `(major, minor, patch)`。
    pub requested_api_version: Option<(u32, u32, u32)>,
    /// 调用方与依赖链推导出的目标实例扩展。
    pub requested_instance_extensions: Vec<String>,
    /// 经 `vkEnumerateInstanceExtensionProperties` 过滤后实际启用的实例扩展。
    pub enabled_instance_extensions: Vec<String>,
    /// 因加载器或驱动不支持而被安全跳过的可选实例扩展。
    pub skipped_instance_extensions: Vec<String>,
    /// 缺失的必需实例扩展。
    pub missing_required_instance_extensions: Vec<String>,
    /// 选中的物理设备名称。
    pub selected_device_name: Option<String>,
    /// 选中的物理设备类型（如 `DISCRETE_GPU`、`INTEGRATED_GPU`）。
    pub selected_device_type: Option<String>,
    /// 选中的物理设备 API 版本 `(major, minor, patch)`。
    pub selected_device_api_version: Option<(u32, u32, u32)>,
    /// 选中的物理设备驱动原始版本号。
    pub selected_device_driver_version: Option<u32>,
    /// 选中的物理设备厂商 ID 与设备 ID `(vendor_id, device_id)`。
    pub selected_device_ids: Option<(u32, u32)>,
    /// 调用方请求的设备扩展。
    pub requested_device_extensions: Vec<String>,
    /// 最终协商启用的设备扩展。
    pub enabled_device_extensions: Vec<String>,
    /// 因驱动或实例不支持而被安全跳过的可选设备扩展（含原因说明）。
    pub skipped_device_extensions: Vec<String>,
    /// 被淘汰的候选设备及其详细原因。
    pub rejected_devices: Vec<String>,
    /// 缺失的必需硬件特性。
    pub missing_required_features: Vec<&'static str>,
    /// `vkCreateInstance` 之后是否检测到 RTSS Vulkan 隐式层已加载至当前进程。
    pub rtss_vulkan_layer_loaded: bool,
    /// 是否因检测到 RTSS Vulkan 隐式层而在启动期自动剥离了可选呈现扩展。
    pub rtss_optional_present_extensions_stripped: bool,
}

static LAST_INIT_DIAGNOSTICS: std::sync::Mutex<Option<GpuInitDiagnostics>> =
    std::sync::Mutex::new(None);

fn store_init_diagnostics(diag: &GpuInitDiagnostics) {
    if let Ok(mut guard) = LAST_INIT_DIAGNOSTICS.lock() {
        *guard = Some(diag.clone());
    }
}

/// 获取最近一次 Vulkan 设备初始化记录的诊断快照。
#[must_use]
pub fn last_init_diagnostics() -> Option<GpuInitDiagnostics> {
    LAST_INIT_DIAGNOSTICS
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
}

/// 将 `vk::Result` 转换为通俗易懂的故障原因说明。
#[must_use]
pub fn explain_vk_result(result: vk::Result) -> &'static str {
    match result {
        vk::Result::ERROR_EXTENSION_NOT_PRESENT => {
            "a requested Vulkan extension is missing from the system loader (vulkan-1.dll) or the graphics driver (common with outdated Windows 10 drivers)"
        }
        vk::Result::ERROR_FEATURE_NOT_PRESENT => {
            "the graphics driver does not support one of the requested Vulkan hardware features"
        }
        vk::Result::ERROR_INCOMPATIBLE_DRIVER => {
            "the graphics driver is incompatible with the requested Vulkan API version (a driver supporting Vulkan 1.2+ is required)"
        }
        vk::Result::ERROR_INITIALIZATION_FAILED => {
            "low-level Vulkan initialization failed (corrupt driver install, restricted virtual GPU, or security software blocking it)"
        }
        vk::Result::ERROR_LAYER_NOT_PRESENT => {
            "the requested Vulkan validation layer (e.g. VK_LAYER_KHRONOS_validation) is not installed"
        }
        vk::Result::ERROR_OUT_OF_HOST_MEMORY => {
            "not enough system RAM to complete the Vulkan allocation"
        }
        vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
            "not enough VRAM to complete the Vulkan allocation"
        }
        vk::Result::ERROR_DEVICE_LOST => {
            "the GPU device was lost (driver reset, TDR timeout, or the card dropped off the bus)"
        }
        vk::Result::ERROR_SURFACE_LOST_KHR => {
            "the window surface (VkSurfaceKHR) is no longer valid"
        }
        vk::Result::ERROR_NATIVE_WINDOW_IN_USE_KHR => {
            "the native window handle (HWND) is already owned by another live VkSurfaceKHR"
        }
        vk::Result::ERROR_OUT_OF_DATE_KHR => {
            "the swapchain no longer matches the window size and must be recreated"
        }
        _ => "a low-level Vulkan call returned an unexpected error code",
    }
}

/// 设备创建与操作错误类型。
#[derive(Debug)]
pub enum GpuError {
    /// 缺少 Vulkan 加载器。
    Loader(String),
    /// `vkCreateInstance` 或 `vkCreateDevice` 调用失败。
    Vulkan(vk::Result),
    /// 没有满足要求的物理设备。
    NoSuitableDevice(String),
    /// 缺少必需的特性或扩展。
    UnsupportedFeatures(Vec<&'static str>),
    /// `VkBuffer` 或 `VkDeviceMemory` 分配失败。
    Allocation(String),
    /// 调用方传入了渲染器无法接受的非法参数。
    InvalidArgument(String),
    /// 设备已丢失（`VK_ERROR_DEVICE_LOST`）。
    DeviceLost,
}

impl GpuError {
    /// 当错误为 [`Self::DeviceLost`] 时，无锁捕获最新的 GPU 阶段面包屑与几何/DevTools 上下文报告。
    #[must_use]
    pub fn device_lost_report(&self) -> Option<crate::breadcrumb::DeviceLostReport> {
        matches!(self, Self::DeviceLost).then(crate::breadcrumb::DeviceLostReport::capture)
    }

    /// 生成包含失败阶段、驱动/扩展协商详情与排障建议的结构化诊断报告。
    #[must_use]
    pub fn diagnostic_report(&self) -> String {
        use core::fmt::Write as _;

        let mut out = String::new();
        let _ = writeln!(out, "=== Unbound UI Vulkan diagnostic report ===");
        let _ = writeln!(out, "Error summary: {self}");

        if let Some(dl_report) = self.device_lost_report() {
            let _ = writeln!(out, "{dl_report}");
        }

        if let Self::Vulkan(res) = self {
            let _ = writeln!(
                out,
                "Result: {res:?} (code = {}) — {}",
                res.as_raw(),
                explain_vk_result(*res)
            );
        }

        if let Some(diag) = last_init_diagnostics() {
            if !diag.stage.is_empty() {
                let _ = writeln!(out, "Failing stage: {}", diag.stage);
            }
            if let Some((maj, min, pat)) = diag.loader_api_version {
                let req = diag
                    .requested_api_version
                    .map(|(rmaj, rmin, rpat)| format!("{rmaj}.{rmin}.{rpat}"))
                    .unwrap_or_else(|| "unknown".into());
                let _ = writeln!(
                    out,
                    "Vulkan loader version: {maj}.{min}.{pat} (requested instance version: {req})"
                );
            }
            if !diag.requested_instance_extensions.is_empty() {
                let _ = writeln!(
                    out,
                    "Requested instance extensions: [{}]",
                    diag.requested_instance_extensions.join(", ")
                );
                let _ = writeln!(
                    out,
                    "Enabled instance extensions: [{}]",
                    diag.enabled_instance_extensions.join(", ")
                );
            }
            if !diag.skipped_instance_extensions.is_empty() {
                let _ = writeln!(
                    out,
                    "Skipped optional instance extensions: [{}]",
                    diag.skipped_instance_extensions.join(", ")
                );
            }
            if !diag.missing_required_instance_extensions.is_empty() {
                let _ = writeln!(
                    out,
                    "Missing required instance extensions: [{}]",
                    diag.missing_required_instance_extensions.join(", ")
                );
            }
            if let Some(name) = &diag.selected_device_name {
                let dev_type = diag.selected_device_type.as_deref().unwrap_or("UNKNOWN");
                let api = diag
                    .selected_device_api_version
                    .map(|(a, b, c)| format!("{a}.{b}.{c}"))
                    .unwrap_or_else(|| "unknown".into());
                let drv = diag
                    .selected_device_driver_version
                    .map(|d| format!("0x{d:08X}"))
                    .unwrap_or_else(|| "unknown".into());
                let ids = diag
                    .selected_device_ids
                    .map(|(v, d)| format!("vendor=0x{v:04X}, device=0x{d:04X}"))
                    .unwrap_or_default();
                let _ = writeln!(
                    out,
                    "Target physical device: {name} (type={dev_type}, api={api}, driver={drv}, {ids})"
                );
            }
            if !diag.requested_device_extensions.is_empty() {
                let _ = writeln!(
                    out,
                    "Requested device extensions: [{}]",
                    diag.requested_device_extensions.join(", ")
                );
                let _ = writeln!(
                    out,
                    "Enabled device extensions: [{}]",
                    diag.enabled_device_extensions.join(", ")
                );
            }
            if !diag.skipped_device_extensions.is_empty() {
                let _ = writeln!(
                    out,
                    "Skipped optional device extensions: [{}]",
                    diag.skipped_device_extensions.join("; ")
                );
            }
            if diag.rtss_vulkan_layer_loaded {
                let _ = writeln!(
                    out,
                    "RTSS Vulkan layer ({RTSS_VULKAN_LAYER_MODULE}): loaded (optional_present_extensions_stripped={})",
                    diag.rtss_optional_present_extensions_stripped
                );
            }
            if !diag.missing_required_features.is_empty() {
                let _ = writeln!(
                    out,
                    "Missing required hardware features: [{}]",
                    diag.missing_required_features.join(", ")
                );
            }
            if !diag.rejected_devices.is_empty() {
                let _ = writeln!(out, "Rejected candidate devices:");
                for item in &diag.rejected_devices {
                    let _ = writeln!(out, "  - {item}");
                }
            }
        }

        let _ = writeln!(out, "Troubleshooting:");
        match self {
            Self::Loader(_) => {
                let _ = writeln!(
                    out,
                    "  1. Make sure a graphics driver and the Vulkan runtime (vulkan-1.dll) are installed."
                );
                let _ = writeln!(
                    out,
                    "  2. Install the latest runtime from your GPU vendor (NVIDIA / AMD / Intel) or https://vulkan.lunarg.com."
                );
            }
            Self::NoSuitableDevice(_) => {
                let _ = writeln!(
                    out,
                    "  1. The renderer needs Vulkan 1.3, or Vulkan 1.2 with the VK_KHR_dynamic_rendering and VK_KHR_synchronization2 extensions."
                );
                let _ = writeln!(
                    out,
                    "  2. On Windows 10, update the discrete/integrated GPU driver to a recent build with Vulkan 1.2+ support."
                );
            }
            Self::UnsupportedFeatures(missing) => {
                let _ = writeln!(
                    out,
                    "  1. The current graphics driver lacks key rendering features: {}.",
                    missing.join(", ")
                );
                let _ = writeln!(
                    out,
                    "  2. Update the GPU driver; on dual-GPU laptops, assign this program to the high-performance discrete GPU in Windows graphics settings."
                );
            }
            Self::Vulkan(vk::Result::ERROR_EXTENSION_NOT_PRESENT) => {
                let _ = writeln!(
                    out,
                    "  1. The driver or Vulkan loader rejected an extension request. Check the missing-extension and enabled-extension lists above."
                );
                let _ = writeln!(
                    out,
                    "  2. On old Windows 10 drivers, update the GPU driver and check for stale third-party Vulkan overlays (e.g. old RTSS / OBS Vulkan hooks)."
                );
            }
            Self::Vulkan(_) => {
                let _ = writeln!(
                    out,
                    "  1. Inspect the failing stage and result above, and set UNBOUND_VALIDATION=1 for detailed validation-layer output if needed."
                );
            }
            Self::Allocation(_) => {
                let _ = writeln!(
                    out,
                    "  1. VRAM or host memory allocation failed; close other large 3D programs or lower GpuConfig::{{pool_capacity, ring_capacity}}."
                );
            }
            Self::InvalidArgument(_) => {
                let _ = writeln!(
                    out,
                    "  1. Check the slot indices and buffer arguments passed to the renderer API."
                );
            }
            Self::DeviceLost => {
                let _ = writeln!(
                    out,
                    "  1. The GPU device was reset (VK_ERROR_DEVICE_LOST); the framework will attempt automatic device recovery."
                );
            }
        }
        out
    }
}

impl core::fmt::Display for GpuError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Loader(e) => write!(f, "Vulkan loader unavailable: {e}"),
            Self::Vulkan(r) => write!(f, "Vulkan call failed: {r:?}"),
            Self::NoSuitableDevice(e) => write!(f, "no suitable GPU: {e}"),
            Self::UnsupportedFeatures(list) => {
                write!(f, "GPU lacks required features: {}", list.join(", "))
            }
            Self::Allocation(e) => write!(f, "GPU allocation failed: {e}"),
            Self::InvalidArgument(e) => write!(f, "invalid argument: {e}"),
            Self::DeviceLost => {
                let report = crate::breadcrumb::DeviceLostReport::capture();
                write!(
                    f,
                    "VK_ERROR_DEVICE_LOST (phase={}, extent={}x{}, effective_scale={:.2}, devtools={})",
                    report.phase.as_str(),
                    report.extent_width,
                    report.extent_height,
                    report.effective_scale,
                    report.devtools_window_state.as_str(),
                )
            }
        }
    }
}

impl std::error::Error for GpuError {}

impl From<vk::Result> for GpuError {
    fn from(r: vk::Result) -> Self {
        if r == vk::Result::ERROR_DEVICE_LOST {
            Self::DeviceLost
        } else {
            Self::Vulkan(r)
        }
    }
}

/// 无头测试与离屏渲染的 Vulkan 设备路由策略。
///
/// 由环境变量 `UNBOUND_TEST_GPU` 控制，支持 `auto`（默认，硬件 GPU 优先、缺失时回退 CPU 软光栅）、
/// `hardware`（强制物理 GPU，严禁静默降级）与 `cpu`（强制 `VK_PHYSICAL_DEVICE_TYPE_CPU` 软光栅）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TestGpuMode {
    /// 优先硬件 GPU，不可用时自动回退至 `VK_PHYSICAL_DEVICE_TYPE_CPU` 软光栅驱动。
    #[default]
    Auto,
    /// 仅允许硬件 GPU（独显/核显/虚拟 GPU）；若无物理 GPU 则明确失败。
    Hardware,
    /// 仅允许 `VK_PHYSICAL_DEVICE_TYPE_CPU` 软光栅驱动（Lavapipe / SwiftShader）。
    Cpu,
}

impl TestGpuMode {
    /// 解析环境变量值字符串（大小写不敏感）。
    ///
    /// # Errors
    /// 当值不属于 `auto`、`hardware` 或 `cpu` 时返回 [`GpuError::NoSuitableDevice`]。
    pub fn parse(raw: &str) -> Result<Self, GpuError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Ok(Self::Auto),
            "hardware" | "hw" | "gpu" => Ok(Self::Hardware),
            "cpu" | "sw" | "software" | "lavapipe" => Ok(Self::Cpu),
            other => Err(GpuError::NoSuitableDevice(format!(
                "invalid UNBOUND_TEST_GPU value '{other}'; expected one of: auto, hardware, cpu"
            ))),
        }
    }

    /// 从环境变量 `UNBOUND_TEST_GPU` 读取设备路由模式；未设置时返回 [`TestGpuMode::Auto`]。
    ///
    /// # Errors
    /// 当环境变量包含非法值时返回 [`GpuError::NoSuitableDevice`]。
    pub fn from_env() -> Result<Self, GpuError> {
        match std::env::var("UNBOUND_TEST_GPU") {
            Ok(raw) => Self::parse(&raw),
            Err(std::env::VarError::NotPresent) => Ok(Self::Auto),
            Err(std::env::VarError::NotUnicode(_)) => Err(GpuError::NoSuitableDevice(
                "UNBOUND_TEST_GPU contains non-UTF-8 characters".into(),
            )),
        }
    }
}

/// 判断环境变量 `UNBOUND_L3_REQUIRED` 是否开启了防假绿强制门禁。
///
/// 当设置为 `1` 或 `true`（大小写不敏感）时，缺失可用 Vulkan 设备将直接失败而非跳过。
#[must_use]
pub fn is_l3_required_from_env() -> bool {
    std::env::var("UNBOUND_L3_REQUIRED")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// [`Gpu::new`] 的初始化配置。
#[derive(Clone, Debug)]
pub struct GpuConfig {
    pub app_name: String,
    /// 若存在则启用 `VK_LAYER_KHRONOS_validation` 校验层。
    pub validation: bool,
    /// 额外的实例扩展（如平台表面扩展）。
    pub instance_extensions: Vec<String>,
    /// 额外的设备扩展（如 `VK_KHR_swapchain`）。
    pub device_extensions: Vec<String>,
    /// 最大在飞帧数：2 可压低输入延迟，3 可平滑帧间抖动。
    pub frames_in_flight: u32,
    /// 持久化池大小（字节）。
    pub pool_capacity: u64,
    /// 逐帧瞬态环形缓冲区大小（字节）。
    pub ring_capacity: u64,
    /// 为 true 时强制选用首个独立 GPU；否则按评分择优。
    pub prefer_discrete: bool,
    /// 开启校验层时同步启用 GPU 辅助校验。
    pub gpu_assisted_validation: bool,
    /// 物理设备路由模式（默认 `Auto`，可由 `UNBOUND_TEST_GPU` 覆盖）。
    pub test_gpu_mode: TestGpuMode,
    /// 磁盘 `VkPipelineCache` 持久化路径；为 `None` 时默认落盘至操作系统标准本地缓存目录下的 `unbound-ui` 专属路径。
    pub pipeline_cache_path: Option<std::path::PathBuf>,
}

/// 解析 `UNBOUND_VK_VALIDATION` 环境变量覆盖值。
///
/// 忽略首尾空白与 ASCII 大小写：`1`/`true`/`yes`/`on` 返回 `true`，
/// `0`/`false`/`no`/`off` 返回 `false`，未设置或无法识别的值回退至 `default`。
#[must_use]
pub(crate) fn parse_vk_validation_override(val: Option<&str>, default: bool) -> bool {
    let Some(raw) = val else {
        return default;
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

impl Default for GpuConfig {
    fn default() -> Self {
        Self {
            app_name: "unbound-ui".into(),
            validation: parse_vk_validation_override(
                std::env::var("UNBOUND_VK_VALIDATION").ok().as_deref(),
                cfg!(debug_assertions),
            ),
            instance_extensions: Vec::new(),
            device_extensions: Vec::new(),
            frames_in_flight: 2,
            pool_capacity: 2 << 20,
            ring_capacity: 1 << 20,
            prefer_discrete: true,
            gpu_assisted_validation: false,
            test_gpu_mode: TestGpuMode::Auto,
            pipeline_cache_path: None,
        }
    }
}

/// 保守 GPU 恢复路径剥离的非必需呈现扩展列表。
///
/// 发生 `VK_ERROR_DEVICE_LOST` 后重建设备时移除这 4 项扩展，避免再次触发
/// 驱动侧呈现步调或交换链维护扩展的兼容问题。
pub const CONSERVATIVE_RECOVERY_STRIPPED_PRESENT_EXTENSIONS: &[&str] = &[
    "VK_EXT_present_mode_fifo_latest_ready",
    "VK_KHR_present_mode_fifo_latest_ready",
    "VK_KHR_present_wait",
    "VK_EXT_swapchain_maintenance1",
];

/// 从设备扩展请求列表中就地剥离保守 GPU 恢复禁用的非必需呈现扩展。
pub fn strip_optional_present_extensions(device_extensions: &mut Vec<String>) {
    device_extensions.retain(|ext| {
        !CONSERVATIVE_RECOVERY_STRIPPED_PRESENT_EXTENSIONS
            .iter()
            .any(|stripped| ext == stripped)
    });
}

/// RivaTuner Statistics Server（RTSS）Vulkan 隐式层模块文件名。
pub const RTSS_VULKAN_LAYER_MODULE: &str = "RTSSVkLayer64.dll";

/// Windows 下通过 `GetModuleHandleW("RTSSVkLayer64.dll")` 探测进程是否被注入 RTSS Vulkan 隐式层。
///
/// 零额外 crate 依赖，直接声明 `kernel32` 的只读查询接口，不改变模块引用计数。
#[cfg(windows)]
#[must_use]
pub fn detect_rtss_vulkan_layer_loaded() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> *mut core::ffi::c_void;
    }

    const RTSS_MODULE_UTF16: &[u16] = &[
        b'R' as u16,
        b'T' as u16,
        b'S' as u16,
        b'S' as u16,
        b'V' as u16,
        b'k' as u16,
        b'L' as u16,
        b'a' as u16,
        b'y' as u16,
        b'e' as u16,
        b'r' as u16,
        b'6' as u16,
        b'4' as u16,
        b'.' as u16,
        b'd' as u16,
        b'l' as u16,
        b'l' as u16,
        0,
    ];

    // SAFETY: `RTSS_MODULE_UTF16` 为以 NUL 结尾的静态 UTF-16 字符串；
    // `GetModuleHandleW` 只读查询当前进程已加载模块表，不改变模块引用计数。
    let handle = unsafe { GetModuleHandleW(RTSS_MODULE_UTF16.as_ptr()) };
    !handle.is_null()
}

/// 非 Windows 平台不存在 `RTSSVkLayer64.dll`，恒返回 `false`。
#[cfg(not(windows))]
#[must_use]
pub const fn detect_rtss_vulkan_layer_loaded() -> bool {
    false
}

/// 在 `vkCreateInstance` 之后按 RTSS 隐式层加载状态决定是否剥离高风险可选呈现扩展。
///
/// 当 `rtss_loaded == true` 时，就地剥离 [`CONSERVATIVE_RECOVERY_STRIPPED_PRESENT_EXTENSIONS`]
/// 中的全部可选呈现扩展，并同步更新 `diag` 中的 RTSS 探测/剥离标记与请求扩展快照；
/// 当 `rtss_loaded == false` 时仅记录探测结果为 `false`，对请求扩展列表零改动。
///
/// 返回本次是否实际剥离了至少一项可选呈现扩展。
pub fn apply_rtss_startup_present_extension_demotion(
    rtss_loaded: bool,
    requested_device_extensions: &mut Vec<String>,
    diag: &mut GpuInitDiagnostics,
) -> bool {
    diag.rtss_vulkan_layer_loaded = rtss_loaded;
    if !rtss_loaded {
        diag.rtss_optional_present_extensions_stripped = false;
        return false;
    }
    let before_len = requested_device_extensions.len();
    strip_optional_present_extensions(requested_device_extensions);
    let stripped = requested_device_extensions.len() < before_len;
    diag.rtss_optional_present_extensions_stripped = stripped;
    if stripped {
        diag.requested_device_extensions = requested_device_extensions.clone();
    }
    stripped
}

impl GpuConfig {
    /// 返回剥离全部非必需呈现扩展后的保守恢复配置。
    #[must_use]
    pub fn without_optional_present_extensions(mut self) -> Self {
        strip_optional_present_extensions(&mut self.device_extensions);
        self
    }
}

/// Vulkan 设备的共享句柄，使生命周期长于 [`Gpu`] 的对象仍能安全释放自身。
///
/// Vulkan 要求所有子对象必须在设备之前销毁。图集以 `Arc` 形式交给应用层，
/// 可能比拥有 `Gpu` 的渲染器存活更久。共享该句柄可让图集在最后一个引用释放时
/// 自行销毁图像，或感知设备已被销毁而避免触碰悬空句柄。
#[derive(Clone)]
pub struct DeviceLifetime {
    device: ash::Device,
    /// 当所属 [`Gpu`] 销毁设备时置为 false。
    ///
    /// 图集在释放前检查该标志：在 `Gpu::destroy` 之后设备句柄已失效，严禁再使用。
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// 共享的块式显存子分配器，使长于 [`Gpu`] 存活的对象（如 `AtlasSet`、`TextureReadbackJob`）
    /// 在销毁通过 `Gpu::create_buffer` 创建的缓冲区时仍能正确归还子分配，避免误调用 `vkFreeMemory`。
    suballocator:
        std::sync::Arc<std::sync::Mutex<crate::suballocator::SubAllocator<vk::DeviceMemory>>>,
}

impl DeviceLifetime {
    /// 底层 Vulkan 设备句柄。
    #[must_use]
    pub fn device(&self) -> &ash::Device {
        &self.device
    }

    /// 当设备仍处于存活状态时为 true。
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::Acquire)
    }

    /// 销毁通过 `Gpu::create_buffer` 创建的缓冲区，并经共享子分配器归还其底层显存块
    /// （非子分配缓冲回退至直接解除映射并释放）。
    ///
    /// # Safety
    /// 调用方须确保已无任何命令缓冲区仍引用该缓冲区，且设备仍处于存活状态（`is_alive() == true`）。
    pub unsafe fn destroy_buffer(&self, buffer: &Buffer) {
        use ash::vk::Handle as _;

        let tracked = self
            .suballocator
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take_buffer(buffer.raw.as_raw());
        self.device.destroy_buffer(buffer.raw, None);
        if let Some(alloc) = tracked {
            let mut backend = VkMemoryBackend {
                device: &self.device,
            };
            self.suballocator
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .free(&mut backend, alloc);
        } else {
            if !buffer.mapped.is_null() {
                self.device.unmap_memory(buffer.memory);
            }
            self.device.free_memory(buffer.memory, None);
        }
    }

    /// 标记设备已销毁（由 `Gpu::destroy` 调用）。
    fn invalidate(&self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

impl core::fmt::Debug for DeviceLifetime {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeviceLifetime")
            .field("alive", &self.is_alive())
            .finish_non_exhaustive()
    }
}

/// `VkBuffer` 及其绑定的设备内存与可选的持久映射指针。
#[derive(Debug)]
pub struct Buffer {
    pub raw: vk::Buffer,
    pub memory: vk::DeviceMemory,
    pub size: u64,
    /// 绑定的 `VkDeviceMemory` 实际分配字节数。
    ///
    /// 分配器可能会向上取整，故此值不一定等于 `size`；映射范围边界检查须以此为准。
    pub allocation_size: u64,
    /// 设备物理地址（未请求 `bufferDeviceAddress` 时为 0）。
    pub address: u64,
    /// 当内存宿主可见且已持久映射时非空。
    pub mapped: *mut u8,
    pub host_visible: bool,
    /// 当绑定的内存类型具备 `HOST_COHERENT` 属性时为 true。
    ///
    /// 一致性内存无需刷写，热路径可跳过对应驱动调用。
    pub host_coherent: bool,
}

// SAFETY: 内部指针为不透明 Vulkan 句柄；由唯一持有 `Gpu` 的渲染器负责外部同步。
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

impl Buffer {
    /// 若缓冲区已映射，返回指向 `offset` 处的宿主指针。
    #[must_use]
    pub fn host_ptr(&self, offset: u64) -> Option<*mut u8> {
        if self.mapped.is_null() || offset > self.size {
            None
        } else {
            // SAFETY: 在已映射内存分配范围内的指针算术。
            Some(unsafe { self.mapped.add(offset as usize) })
        }
    }
}

/// 时间线信号量封装。
#[derive(Debug)]
pub struct Timeline {
    pub semaphore: vk::Semaphore,
    value: AtomicU64,
}

impl Timeline {
    #[must_use]
    pub fn value(&self) -> u64 {
        self.value.load(Ordering::Acquire)
    }

    /// 预留下一个待触发的时间线值。
    pub fn next(&self) -> u64 {
        self.value.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// 记录 `value` 已完成。
    pub fn completed(&self, value: u64) {
        let mut cur = self.value.load(Ordering::Acquire);
        while value > cur {
            match self
                .value
                .compare_exchange(cur, value, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(observed) => cur = observed,
            }
        }
    }
}

/// 逐帧同步原语。
#[derive(Debug)]
pub struct FrameSync {
    pub in_flight: vk::Fence,
    pub command_buffer: vk::CommandBuffer,
    /// 标记本帧完成的时间线值。
    pub timeline_value: u64,
}

/// 队列族分配结果。
#[derive(Copy, Clone, Debug, Default)]
pub struct QueueFamilies {
    pub graphics: u32,
    pub transfer: u32,
    /// 当传输队列属于独立队列族（真实 DMA 引擎）时为 true。
    pub dedicated_transfer: bool,
    /// 图形队列族支持的 GPU 时间戳有效位宽（0 表示该队列族不支持时间戳查询）。
    pub timestamp_valid_bits: u32,
}

/// 完整设备集合：实例、物理设备、逻辑设备、队列与逐帧同步原语。
pub struct Gpu {
    pub entry: ash::Entry,
    pub instance: ash::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pub physical: vk::PhysicalDevice,
    pub device: ash::Device,
    pub properties: vk::PhysicalDeviceProperties,
    pub memory_properties: vk::PhysicalDeviceMemoryProperties,
    pub families: QueueFamilies,
    pub graphics_queue: vk::Queue,
    pub transfer_queue: vk::Queue,
    pub features: GpuFeatures,
    /// 设备压缩纹理（BC7）能力探测结果。
    compressed_textures: CompressedTextureCapabilities,
    /// 物理设备是否支持 `VK_FORMAT_R32_SFLOAT` 的最优平铺线性过滤采样（`SAMPLED_IMAGE_FILTER_LINEAR`）。
    r32_float_filter_linear: bool,
    /// 物理设备是否支持 `VK_FORMAT_R16G16B16A16_SFLOAT` 的最优平铺线性过滤采样（`SAMPLED_IMAGE_FILTER_LINEAR`）。
    rgba16_float_filter_linear: bool,
    /// 缓存的物理设备单张 2D 纹理最大边长（`properties.limits.max_image_dimension2_d`）。
    max_image_dimension_2d: u32,
    /// 当前逻辑设备是否已启用 `VK_EXT_memory_budget` 扩展。
    supports_memory_budget_ext: bool,
    /// 物理设备导出的 Windows DXGI LUID（非 Windows 或驱动不支持时为 `None`）。
    device_luid: Option<PhysicalDeviceLuid>,
    pub enabled_device_extensions: Vec<String>,
    /// 实际启用的实例扩展列表。
    ///
    /// 这是解析依赖链并按系统实际支持情况过滤后的最终列表。
    pub enabled_instance_extensions: Vec<String>,
    /// 动态渲染函数表（`vkCmdBeginRendering`）。
    pub khr_dynamic_rendering: ash::khr::dynamic_rendering::Device,
    /// Synchronization2 函数表（`vkCmdPipelineBarrier2`）。
    pub khr_synchronization2: ash::khr::synchronization2::Device,
    /// 间接计数绘制函数表（`vkCmdDrawIndirectCount`）。
    pub khr_draw_indirect_count: ash::khr::draw_indirect_count::Device,
    pub timeline: Timeline,
    pub frames: Vec<FrameSync>,
    command_pool: vk::CommandPool,
    /// 保护共享图形队列提交与呈现的互斥锁（满足 Vulkan 队列外部同步契约）。
    graphics_queue_lock: std::sync::Arc<std::sync::Mutex<()>>,
    /// 保护设备级一次性命令池分配与释放的互斥锁。
    single_time_lock: std::sync::Mutex<()>,
    /// 进程级磁盘持久化 `VkPipelineCache` 句柄，供所有 Tier 0 / Tier 1 管线共享。
    pipeline_cache: vk::PipelineCache,
    /// 当前物理设备与编译期着色器对应的五元组管线缓存失效键。
    pipeline_cache_key: crate::pipeline_cache::PipelineCacheKey,
    /// 磁盘管线缓存落盘路径（`None` 表示跳过磁盘持久化）。
    pipeline_cache_path: Option<std::path::PathBuf>,
    /// 启动阶段是否成功命中有效的磁盘管线缓存。
    pipeline_cache_hit: bool,
    /// 串行化 `flush_pipeline_cache` 原子写盘，避免后台预热与退出路径并发写盘冲突。
    pipeline_cache_save_lock: std::sync::Mutex<()>,
    /// 标记磁盘管线缓存是否已作废；置位后 `flush_pipeline_cache` 与销毁路径严格跳过写盘，
    /// 阻断运行期删除缓存文件后退出阶段把内存旧缓存重新写回磁盘的竞态。
    pipeline_cache_skip_flush: std::sync::atomic::AtomicBool,
    /// 标记设备是否已执行销毁，保证显式 `destroy` 与 `Drop` 路径均幂等。
    destroyed: std::sync::atomic::AtomicBool,
    /// 标记设备是否已进入 `VK_ERROR_DEVICE_LOST` 失活态；失活后跳过全部同步等待与管线缓存落盘。
    device_lost: std::sync::atomic::AtomicBool,
    pub config: GpuConfig,
    /// 轻量块式显存子分配器（按内存类型索引、BDA 标志与资源类别分桶，与 `lifetime` 共享同一实例）。
    suballocator:
        std::sync::Arc<std::sync::Mutex<crate::suballocator::SubAllocator<vk::DeviceMemory>>>,
    /// 设备的共享句柄，传递给生命周期可能长于 `Gpu` 的对象（如图集）。
    pub lifetime: DeviceLifetime,
}

impl core::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Gpu")
            .field("device", &self.device_name())
            .field("api", &self.api_version())
            .field("features", &self.features)
            .field("compressed_textures", &self.compressed_textures)
            .field("r32_float_filter_linear", &self.r32_float_filter_linear)
            .field(
                "rgba16_float_filter_linear",
                &self.rgba16_float_filter_linear,
            )
            .field("frames_in_flight", &self.frames.len())
            .finish_non_exhaustive()
    }
}

fn push_unique(extensions: &mut Vec<String>, name: &str) {
    if !extensions.iter().any(|e| e == name) {
        extensions.push(name.to_string());
    }
}

/// 解析所请求设备扩展对应的*实例*扩展依赖。
///
/// 两条依赖链都以 `VK_KHR_surface` 为根：
///
/// ```text
/// VK_KHR_swapchain              -> VK_KHR_surface（实例）
/// VK_EXT_swapchain_maintenance1 -> VK_EXT_surface_maintenance1（实例）
///                              -> VK_KHR_get_surface_capabilities2（实例）
///                              -> VK_KHR_surface（实例）
/// ```
///
/// 启用设备扩展却缺少其实例依赖会使 `vkCreateDevice` 成为非法用法
/// （`VUID-vkCreateDevice-ppEnabledExtensionNames-01387`）；启用实例扩展却缺少
/// 其自身依赖会使 `vkCreateInstance` 非法
/// （`VUID-vkCreateInstance-ppEnabledExtensionNames-01388`）。实例必须先于设备
/// 创建，因此两条链都在此依据请求推导，而非要求每个调用方自行记住。
///
/// 平台对应的扩展（Windows 上的 `VK_KHR_win32_surface` 等）无法从设备扩展反推，
/// 只能通过窗口显示句柄由
/// [`crate::surface_extensions::required_instance_extensions`] 得到。
fn resolve_instance_extension_dependencies(
    instance_exts: &mut Vec<String>,
    device_exts: &[String],
) {
    let wants_swapchain = device_exts.iter().any(|e| e == "VK_KHR_swapchain");
    let wants_maintenance = device_exts
        .iter()
        .any(|e| e == "VK_EXT_swapchain_maintenance1");
    let has_surface_query = instance_exts
        .iter()
        .any(|e| e == "VK_KHR_get_surface_capabilities2" || e == "VK_EXT_surface_maintenance1");
    if !wants_swapchain && !wants_maintenance && !has_surface_query {
        return;
    }
    // 两条依赖链的共同根；surface 模块要求它位于列表首位。
    if !instance_exts.iter().any(|e| e == "VK_KHR_surface") {
        instance_exts.insert(0, "VK_KHR_surface".to_string());
    }
    if wants_maintenance || has_surface_query {
        push_unique(instance_exts, "VK_KHR_get_surface_capabilities2");
    }
    if wants_maintenance {
        push_unique(instance_exts, "VK_EXT_surface_maintenance1");
    }
}

/// 渲染器在缺失时仍可运行的可选实例扩展。
///
/// 在 Windows 10 旧版加载器或旧显卡驱动上，`VK_EXT_surface_maintenance1`、
/// `VK_KHR_get_surface_capabilities2` 或 `VK_EXT_debug_utils` 可能不存在；
/// 必须在调用 `vkCreateInstance` 前依据 `vkEnumerateInstanceExtensionProperties`
/// 过滤掉不支持的可选实例扩展，否则 `vkCreateInstance` 会直接因
/// `VK_ERROR_EXTENSION_NOT_PRESENT` 失败。
#[must_use]
pub fn is_optional_instance_extension(name: &str) -> bool {
    matches!(
        name,
        "VK_EXT_surface_maintenance1" | "VK_KHR_get_surface_capabilities2" | "VK_EXT_debug_utils"
    )
}

/// 实例扩展协商结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstanceExtensionResolution {
    /// 最终传给 `vkCreateInstance` 的实例扩展列表。
    pub enabled: Vec<String>,
    /// 因当前机器不支持而被安全跳过的可选实例扩展。
    pub skipped: Vec<String>,
    /// 当前机器缺失的必需实例扩展（非空时无法创建窗口表面）。
    pub missing_required: Vec<String>,
}

/// 根据加载器实际支持的实例扩展列表 `available` 过滤目标实例扩展 `desired`。
///
/// 保持依赖链合法性：若 `VK_KHR_get_surface_capabilities2` 不可用，则依赖它的
/// `VK_EXT_surface_maintenance1` 也会一并降级跳过。
#[must_use]
pub fn filter_instance_extensions(
    desired: &[String],
    available: &[String],
) -> InstanceExtensionResolution {
    let is_avail = |name: &str| available.iter().any(|a| a == name);
    let mut enabled = Vec::new();
    let mut skipped = Vec::new();
    let mut missing_required = Vec::new();

    for ext in desired {
        if is_avail(ext) {
            push_unique(&mut enabled, ext);
        } else if is_optional_instance_extension(ext) {
            push_unique(&mut skipped, ext);
        } else {
            push_unique(&mut missing_required, ext);
        }
    }

    // `VK_EXT_surface_maintenance1` 强依赖 `VK_KHR_get_surface_capabilities2`；
    // 若后者未启用，必须同步移除前者以避免触发 VUID-vkCreateInstance-ppEnabledExtensionNames-01388。
    if enabled.iter().any(|e| e == "VK_EXT_surface_maintenance1")
        && !enabled
            .iter()
            .any(|e| e == "VK_KHR_get_surface_capabilities2")
    {
        enabled.retain(|e| e != "VK_EXT_surface_maintenance1");
        push_unique(&mut skipped, "VK_EXT_surface_maintenance1");
    }

    InstanceExtensionResolution {
        enabled,
        skipped,
        missing_required,
    }
}

/// 渲染器在缺失时仍可运行的可选设备扩展。
///
/// 它们仅用于改善呈现体验（帧步调、撕裂控制、呈现围栏），缺失时不视为失败。
#[must_use]
pub fn is_optional_device_extension(name: &str) -> bool {
    matches!(
        name,
        "VK_EXT_swapchain_maintenance1"
            | "VK_KHR_present_mode_fifo_latest_ready"
            | "VK_EXT_present_mode_fifo_latest_ready"
            | "VK_KHR_present_wait"
            | "VK_KHR_present_id"
            | "VK_KHR_external_memory_win32"
            | "VK_KHR_external_semaphore_win32"
            | "VK_KHR_win32_keyed_mutex"
            | "VK_EXT_memory_budget"
            | "VK_KHR_incremental_present"
    )
}

/// Vulkan 1.2 向后移植的 1.3 核心特性扩展。
///
/// 在 Vulkan 1.3+ 驱动上这些特性已晋升为核心 `VkPhysicalDeviceVulkan13Features`；
/// 在 Vulkan 1.2 驱动上则作为必需扩展由 `needs_13_backports` 分支统一启用。
#[must_use]
pub fn is_13_backport_device_extension(name: &str) -> bool {
    matches!(
        name,
        "VK_KHR_dynamic_rendering"
            | "VK_KHR_synchronization2"
            | "VK_EXT_shader_demote_to_helper_invocation"
    )
}

/// 设备扩展协商结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceExtensionResolution {
    /// 最终启用并传给 `vkCreateDevice` 的设备扩展列表。
    pub enabled: Vec<String>,
    /// 被安全跳过的可选设备扩展及原因。
    pub skipped: Vec<String>,
    /// 缺失的必需设备扩展。
    pub missing_required: Vec<String>,
}

/// 结合设备自身暴露的扩展 `available_device_exts`、实例已启用的扩展 `enabled_instance_exts`
/// 与物理设备 API 版本，解析最终要启用的设备扩展集合。
///
/// 严格执行跨层依赖守卫：
/// 1. `VK_EXT_swapchain_maintenance1` 仅在设备支持该扩展**且**实例已启用
///    `VK_EXT_surface_maintenance1` + `VK_KHR_get_surface_capabilities2` 时启用；
/// 2. `VK_KHR_present_wait` 仅在设备同时支持 `VK_KHR_present_wait` 与 `VK_KHR_present_id` 时启用；
/// 3. Vulkan 1.3+ 设备通过 `VkPhysicalDeviceVulkan13Features` 开启核心特性，不重复挂载 1.2 KHR 向后移植扩展。
#[must_use]
pub fn resolve_device_extensions(
    requested_device_exts: &[String],
    available_device_exts: &[String],
    enabled_instance_exts: &[String],
    device_api_version: u32,
) -> DeviceExtensionResolution {
    let has_dev_ext = |name: &str| available_device_exts.iter().any(|n| n == name);
    let has_inst_ext = |name: &str| enabled_instance_exts.iter().any(|n| n == name);
    let needs_13_backports = device_api_version < vk::make_api_version(0, 1, 3, 0);

    let mut enabled = Vec::new();
    let mut skipped = Vec::new();
    let mut missing_required = Vec::new();

    for extension in requested_device_exts {
        let name = extension.as_str();
        if is_13_backport_device_extension(name) {
            if needs_13_backports {
                if has_dev_ext(name) {
                    push_unique(&mut enabled, name);
                } else {
                    push_unique(&mut missing_required, name);
                }
            }
            continue;
        }

        if name == "VK_EXT_swapchain_maintenance1" {
            let inst_ready = has_inst_ext("VK_EXT_surface_maintenance1")
                && has_inst_ext("VK_KHR_get_surface_capabilities2");
            if !has_dev_ext(name) {
                skipped.push(format!("{name} (driver does not expose extension)"));
            } else if !inst_ready {
                skipped.push(format!(
                    "{name} (instance lacks VK_EXT_surface_maintenance1)"
                ));
            } else {
                push_unique(&mut enabled, name);
            }
            continue;
        }

        if name == "VK_KHR_present_wait" {
            if !has_dev_ext("VK_KHR_present_wait") {
                skipped.push("VK_KHR_present_wait (driver does not expose extension)".to_string());
            } else if !has_dev_ext("VK_KHR_present_id") {
                skipped.push(
                    "VK_KHR_present_wait (driver lacks dependency VK_KHR_present_id)".to_string(),
                );
            } else {
                push_unique(&mut enabled, "VK_KHR_present_wait");
                push_unique(&mut enabled, "VK_KHR_present_id");
            }
            continue;
        }

        if name == "VK_KHR_present_id" {
            if has_dev_ext("VK_KHR_present_id") {
                push_unique(&mut enabled, "VK_KHR_present_id");
            } else {
                skipped.push("VK_KHR_present_id (driver does not expose extension)".to_string());
            }
            continue;
        }

        if name == "VK_KHR_present_mode_fifo_latest_ready" {
            if has_dev_ext("VK_KHR_present_mode_fifo_latest_ready") {
                push_unique(&mut enabled, "VK_KHR_present_mode_fifo_latest_ready");
            } else {
                skipped.push(
                    "VK_KHR_present_mode_fifo_latest_ready (driver does not expose extension)"
                        .to_string(),
                );
            }
            continue;
        }

        if name == "VK_EXT_present_mode_fifo_latest_ready" {
            if enabled
                .iter()
                .any(|e| e == "VK_KHR_present_mode_fifo_latest_ready")
            {
                skipped.push(
                    "VK_EXT_present_mode_fifo_latest_ready (superseded by KHR promotion)"
                        .to_string(),
                );
            } else if has_dev_ext("VK_EXT_present_mode_fifo_latest_ready") {
                push_unique(&mut enabled, "VK_EXT_present_mode_fifo_latest_ready");
            } else {
                skipped.push(
                    "VK_EXT_present_mode_fifo_latest_ready (driver does not expose extension)"
                        .to_string(),
                );
            }
            continue;
        }

        if name == "VK_KHR_win32_keyed_mutex" {
            if !has_dev_ext("VK_KHR_win32_keyed_mutex") {
                skipped.push(
                    "VK_KHR_win32_keyed_mutex (driver does not expose extension)".to_string(),
                );
            } else if !has_dev_ext("VK_KHR_external_memory_win32") {
                skipped.push(
                    "VK_KHR_win32_keyed_mutex (driver lacks dependency VK_KHR_external_memory_win32)"
                        .to_string(),
                );
            } else {
                push_unique(&mut enabled, "VK_KHR_external_memory_win32");
                push_unique(&mut enabled, "VK_KHR_win32_keyed_mutex");
            }
            continue;
        }

        if has_dev_ext(name) {
            push_unique(&mut enabled, name);
        } else if is_optional_device_extension(name) {
            skipped.push(format!("{name} (not supported by driver)"));
        } else {
            push_unique(&mut missing_required, name);
        }
    }

    if needs_13_backports {
        for req_backport in ["VK_KHR_dynamic_rendering", "VK_KHR_synchronization2"] {
            if has_dev_ext(req_backport) {
                push_unique(&mut enabled, req_backport);
            } else {
                push_unique(&mut missing_required, req_backport);
            }
        }
        if has_dev_ext("VK_EXT_shader_demote_to_helper_invocation") {
            push_unique(&mut enabled, "VK_EXT_shader_demote_to_helper_invocation");
        }
    }

    DeviceExtensionResolution {
        enabled,
        skipped,
        missing_required,
    }
}

/// 查询 Vulkan 加载器暴露的所有实例扩展名称。
fn instance_extension_names(entry: &ash::Entry) -> Vec<String> {
    // SAFETY: `entry` 为有效加载的 Vulkan 函数入口。
    let properties =
        unsafe { entry.enumerate_instance_extension_properties(None) }.unwrap_or_default();
    properties
        .iter()
        .filter_map(|e| {
            e.extension_name_as_c_str()
                .ok()
                .map(|c| c.to_string_lossy().into_owned())
        })
        .collect()
}

/// 查询物理设备暴露的所有设备扩展名称。
fn device_extension_names(instance: &ash::Instance, device: vk::PhysicalDevice) -> Vec<String> {
    // SAFETY: `instance` 存活且 `device` 由其枚举得到。
    let properties =
        unsafe { instance.enumerate_device_extension_properties(device) }.unwrap_or_default();
    properties
        .iter()
        .filter_map(|e| {
            e.extension_name_as_c_str()
                .ok()
                .map(|c| c.to_string_lossy().into_owned())
        })
        .collect()
}

fn cstrings(list: &[String]) -> Vec<std::ffi::CString> {
    list.iter()
        .filter_map(|s| std::ffi::CString::new(s.as_str()).ok())
        .collect()
}

fn raw_ptrs(strings: &[std::ffi::CString]) -> Vec<*const c_char> {
    strings.iter().map(|c| c.as_ptr()).collect()
}

/// 将请求的 `offset..offset+len` 调整为满足 `VUID-VkMappedMemoryRange-size-00685` 的范围。
///
/// 返回 `(offset, size)`，其中 `offset` 按原子粒度对齐，`size` 要么对齐原子粒度，
/// 要么恰好到达 `allocation` 末尾；返回 `None` 表示无需刷写。
#[must_use]
pub fn align_mapped_range(offset: u64, len: u64, atom: u64, allocation: u64) -> Option<(u64, u64)> {
    if len == 0 || allocation == 0 {
        return None;
    }
    let atom = atom.max(1);
    let aligned_offset = offset & !(atom - 1);
    if aligned_offset >= allocation {
        return None;
    }
    // 记录未舍入的结束位置，避免起始地址向下对齐时丢失尾部字节。
    let end = offset.saturating_add(len).min(allocation);
    if end <= aligned_offset {
        return None;
    }
    let aligned_end = end.div_ceil(atom) * atom;
    let size = if aligned_end <= allocation {
        aligned_end - aligned_offset
    } else {
        allocation - aligned_offset
    };
    (size > 0).then_some((aligned_offset, size))
}

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// 对接 `ash::Device` 的块式显存子分配器后端适配器。
///
/// 宿主可见块在分配时一次性建立覆盖整块的持久映射，在整块归还时统一解除映射，
/// 满足 `VUID-vkMapMemory-memory-00678`（同一 `VkDeviceMemory` 不得重复并发映射）。
struct VkMemoryBackend<'a> {
    device: &'a ash::Device,
}

impl crate::suballocator::MemoryBackend for VkMemoryBackend<'_> {
    type Handle = vk::DeviceMemory;
    type Error = vk::Result;

    fn allocate(
        &mut self,
        size: u64,
        memory_type_index: u32,
        device_address: bool,
        host_visible: bool,
    ) -> Result<(Self::Handle, *mut u8), Self::Error> {
        let mut flags_info =
            vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
        let mut alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(size)
            .memory_type_index(memory_type_index);
        if device_address {
            alloc_info = alloc_info.push_next(&mut flags_info);
        }
        // SAFETY: `alloc_info` 字段均来自已校验的 `VkMemoryRequirements` 与块容量策略。
        let memory = unsafe { self.device.allocate_memory(&alloc_info, None)? };
        let mapped = if host_visible {
            // SAFETY: 新分配的块尚未被映射，`size` 等于其完整容量。
            match unsafe {
                self.device
                    .map_memory(memory, 0, size, vk::MemoryMapFlags::empty())
            } {
                Ok(ptr) => ptr as *mut u8,
                Err(err) => {
                    // SAFETY: 映射失败，内存尚未对外返回，立即释放避免泄漏。
                    unsafe { self.device.free_memory(memory, None) };
                    return Err(err);
                }
            }
        } else {
            core::ptr::null_mut()
        };
        Ok((memory, mapped))
    }

    fn free(&mut self, handle: Self::Handle, _size: u64, host_visible: bool) {
        // SAFETY: 子分配器保证块内所有子分配已归还且无在飞命令缓冲区引用。
        unsafe {
            if host_visible {
                self.device.unmap_memory(handle);
            }
            self.device.free_memory(handle, None);
        }
    }
}

impl Gpu {
    /// 创建 Vulkan 实例、挑选物理设备并启用渲染器所需的全部特性。
    ///
    /// # Errors
    /// 当加载器/实例/设备创建失败或 GPU 缺少必需特性时返回 [`GpuError`]。
    pub fn new(config: GpuConfig) -> Result<Self, GpuError> {
        // SAFETY: 下方均为标准 Vulkan 对象创建调用且逐一检查返回值；所有对象归 `Self` 所有。
        unsafe { Self::new_inner(config) }
    }

    unsafe fn new_inner(config: GpuConfig) -> Result<Self, GpuError> {
        let mut requested_device_extensions = {
            let mut exts = config.device_extensions.clone();
            push_unique(&mut exts, "VK_EXT_memory_budget");
            if exts.iter().any(|e| e == "VK_KHR_swapchain") {
                push_unique(&mut exts, "VK_KHR_incremental_present");
            }
            #[cfg(windows)]
            {
                push_unique(&mut exts, "VK_KHR_external_memory_win32");
                push_unique(&mut exts, "VK_KHR_external_semaphore_win32");
                push_unique(&mut exts, "VK_KHR_win32_keyed_mutex");
            }
            exts
        };
        let mut diag = GpuInitDiagnostics {
            stage: "Entry::load",
            requested_device_extensions: requested_device_extensions.clone(),
            ..Default::default()
        };
        store_init_diagnostics(&diag);

        disable_rtss_vulkan_layer_by_default();

        let entry = ash::Entry::load().map_err(|e| {
            let msg = format!("{e} (failed to load vulkan-1.dll / libvulkan)");
            store_init_diagnostics(&diag);
            GpuError::Loader(msg)
        })?;

        // ---- 加载器版本与实例扩展探测 ---------------------------------------
        let max_api = entry
            .try_enumerate_instance_version()
            .ok()
            .flatten()
            .unwrap_or(vk::make_api_version(0, 1, 0, 0));
        let api_version = max_api.min(vk::make_api_version(0, 1, 3, 0));
        diag.loader_api_version = Some((
            vk::api_version_major(max_api),
            vk::api_version_minor(max_api),
            vk::api_version_patch(max_api),
        ));
        diag.requested_api_version = Some((
            vk::api_version_major(api_version),
            vk::api_version_minor(api_version),
            vk::api_version_patch(api_version),
        ));

        let available_layers = entry
            .enumerate_instance_layer_properties()
            .unwrap_or_default();
        let validation_available = available_layers.iter().any(|l| {
            l.layer_name_as_c_str()
                .map(|n| n == VALIDATION_LAYER)
                .unwrap_or(false)
        });
        let want_validation = config.validation && validation_available;

        let mut desired_instance_exts = config.instance_extensions.clone();
        if want_validation {
            push_unique(&mut desired_instance_exts, "VK_EXT_debug_utils");
        }
        resolve_instance_extension_dependencies(
            &mut desired_instance_exts,
            &config.device_extensions,
        );
        diag.requested_instance_extensions = desired_instance_exts.clone();

        let available_instance_exts = instance_extension_names(&entry);
        let inst_resolution =
            filter_instance_extensions(&desired_instance_exts, &available_instance_exts);
        diag.enabled_instance_extensions = inst_resolution.enabled.clone();
        diag.skipped_instance_extensions = inst_resolution.skipped.clone();
        diag.missing_required_instance_extensions = inst_resolution.missing_required.clone();
        diag.stage = "vkCreateInstance";
        store_init_diagnostics(&diag);

        for skipped_ext in &inst_resolution.skipped {
            eprintln!(
                "[unbound-gpu] Instance extension {skipped_ext} is not supported by this system; continuing without it"
            );
        }

        if !inst_resolution.missing_required.is_empty() {
            return Err(GpuError::NoSuitableDevice(format!(
                "Vulkan instance lacks required surface extension(s): {} (available: [{}])",
                inst_resolution.missing_required.join(", "),
                available_instance_exts.join(", ")
            )));
        }

        let instance_exts = inst_resolution.enabled;
        let enable_validation =
            want_validation && instance_exts.iter().any(|e| e == "VK_EXT_debug_utils");
        let layer_names = if enable_validation {
            vec![VALIDATION_LAYER.as_ptr()]
        } else {
            Vec::new()
        };

        let ext_cstrings = cstrings(&instance_exts);
        let ext_ptrs = raw_ptrs(&ext_cstrings);

        let app_info = vk::ApplicationInfo::default()
            .application_name(c"unbound-ui")
            .application_version(vk::make_api_version(0, 0, 1, 0))
            .engine_name(c"unbound")
            .engine_version(vk::make_api_version(0, 1, 0, 0))
            .api_version(api_version);

        let instance = entry
            .create_instance(
                &vk::InstanceCreateInfo::default()
                    .application_info(&app_info)
                    .enabled_layer_names(&layer_names)
                    .enabled_extension_names(&ext_ptrs),
                None,
            )
            .map_err(|err| {
                store_init_diagnostics(&diag);
                GpuError::Vulkan(err)
            })?;

        // ---- RTSS 隐式层启动期探测与高风险呈现扩展自动降级 ------------------
        //
        // `RTSSVkLayer64.dll` 作为 Vulkan 隐式层，由加载器在 `vkCreateInstance` 阶段动态
        // 载入进程；在物理设备选择与 `resolve_device_extensions` 之前探测命中时自动剥离
        // 4 项可选呈现扩展，降低 RTSS 注入态下触发 `VK_ERROR_DEVICE_LOST` 的概率。
        let rtss_loaded = detect_rtss_vulkan_layer_loaded();
        if apply_rtss_startup_present_extension_demotion(
            rtss_loaded,
            &mut requested_device_extensions,
            &mut diag,
        ) {
            eprintln!(
                "[unbound-gpu] Detected {RTSS_VULKAN_LAYER_MODULE} after vkCreateInstance; stripped optional present extensions for startup stability"
            );
        }
        store_init_diagnostics(&diag);

        // ---- 调试信使 -------------------------------------------------------
        let debug = if enable_validation {
            let utils = ash::ext::debug_utils::Instance::new(&entry, &instance);
            match utils.create_debug_utils_messenger(&debug_messenger_info(), None) {
                Ok(messenger) => Some((utils, messenger)),
                Err(err) => {
                    eprintln!(
                        "[unbound-gpu] Could not create debug messenger ({err:?}); continuing without it"
                    );
                    None
                }
            }
        } else {
            None
        };

        // ---- 物理设备选择 ---------------------------------------------------
        //
        // 候选设备必须在选中前完整探测：Windows 10 驱动常仅暴露 Vulkan 1.2，
        // 若具备 `VK_KHR_dynamic_rendering` 与 `VK_KHR_synchronization2` 扩展，
        // 1.2 设备依然可用；仅按设备类型选择会导致选中不可用的 1.2 GPU。
        diag.stage = "vkEnumeratePhysicalDevices";
        store_init_diagnostics(&diag);
        let devices = match instance.enumerate_physical_devices() {
            Ok(list) => list,
            Err(err) => {
                if let Some((utils, messenger)) = debug {
                    utils.destroy_debug_utils_messenger(messenger, None);
                }
                instance.destroy_instance(None);
                store_init_diagnostics(&diag);
                return Err(GpuError::Vulkan(err));
            }
        };

        diag.stage = "PhysicalDeviceSelection";
        let mut best: Option<(
            vk::PhysicalDevice,
            i32,
            vk::PhysicalDeviceProperties,
            Vec<String>,
        )> = None;
        let mut rejected: Vec<String> = Vec::new();
        for pd in devices {
            let props = instance.get_physical_device_properties(pd);
            let name = props
                .device_name_as_c_str()
                .map(|c| c.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "unnamed".into());
            let dev_api = format!(
                "{}.{}.{}",
                vk::api_version_major(props.api_version),
                vk::api_version_minor(props.api_version),
                vk::api_version_patch(props.api_version)
            );
            let ext_names = device_extension_names(&instance, pd);
            let missing: Vec<&str> = requested_device_extensions
                .iter()
                .filter(|extension| {
                    !is_optional_device_extension(extension)
                        && !is_13_backport_device_extension(extension)
                })
                .map(String::as_str)
                .filter(|extension| !ext_names.iter().any(|n| n == extension))
                .collect();
            if !missing.is_empty() {
                rejected.push(format!(
                    "{name} (api={dev_api}, type={:?}): missing required device extension(s) [{}]",
                    props.device_type,
                    missing.join(", ")
                ));
                continue;
            }
            if props.api_version < vk::make_api_version(0, 1, 2, 0) {
                rejected.push(format!(
                    "{name} (api={dev_api}, type={:?}): Vulkan API < 1.2 is not supported",
                    props.device_type
                ));
                continue;
            }
            let has_12_extensions = ext_names.iter().any(|n| n == "VK_KHR_dynamic_rendering")
                && ext_names.iter().any(|n| n == "VK_KHR_synchronization2");
            if props.api_version < vk::make_api_version(0, 1, 3, 0) && !has_12_extensions {
                rejected.push(format!(
                    "{name} (api={dev_api}, type={:?}): Vulkan 1.2 driver without VK_KHR_dynamic_rendering / VK_KHR_synchronization2",
                    props.device_type
                ));
                continue;
            }
            match config.test_gpu_mode {
                TestGpuMode::Auto => {}
                TestGpuMode::Hardware => {
                    if props.device_type == vk::PhysicalDeviceType::CPU {
                        rejected.push(format!(
                            "{name} (api={dev_api}, type={:?}): rejected by UNBOUND_TEST_GPU=hardware (software rasterizer disabled)",
                            props.device_type
                        ));
                        continue;
                    }
                }
                TestGpuMode::Cpu => {
                    if props.device_type != vk::PhysicalDeviceType::CPU {
                        rejected.push(format!(
                            "{name} (api={dev_api}, type={:?}): skipped by UNBOUND_TEST_GPU=cpu (hardware GPU excluded)",
                            props.device_type
                        ));
                        continue;
                    }
                }
            }
            let mut score = match props.device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 1000,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 500,
                vk::PhysicalDeviceType::VIRTUAL_GPU => 250,
                _ => 100,
            };
            // 优先选择原生支持 Vulkan 1.3 的驱动，其次优先支持可选呈现扩展的设备。
            if props.api_version >= vk::make_api_version(0, 1, 3, 0) {
                score += 400;
            }
            score += requested_device_extensions
                .iter()
                .filter(|extension| is_optional_device_extension(extension))
                .filter(|extension| ext_names.iter().any(|n| *n == **extension))
                .count() as i32
                * 10;
            if config.prefer_discrete
                && config.test_gpu_mode != TestGpuMode::Cpu
                && props.device_type != vk::PhysicalDeviceType::DISCRETE_GPU
            {
                score -= 100;
            }
            if best.as_ref().map(|(_, s, _, _)| score > *s).unwrap_or(true) {
                best = Some((pd, score, props, ext_names));
            }
        }
        diag.rejected_devices = rejected.clone();
        let Some((physical, _, properties, dev_ext_names)) = best else {
            if let Some((utils, messenger)) = debug {
                utils.destroy_debug_utils_messenger(messenger, None);
            }
            instance.destroy_instance(None);
            store_init_diagnostics(&diag);
            return Err(GpuError::NoSuitableDevice(if rejected.is_empty() {
                "no Vulkan physical device found on this system".into()
            } else {
                rejected.join("; ")
            }));
        };

        let selected_name = properties
            .device_name_as_c_str()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "<unnamed>".into());
        diag.selected_device_name = Some(selected_name);
        diag.selected_device_type = Some(format!("{:?}", properties.device_type));
        diag.selected_device_api_version = Some((
            vk::api_version_major(properties.api_version),
            vk::api_version_minor(properties.api_version),
            vk::api_version_patch(properties.api_version),
        ));
        diag.selected_device_driver_version = Some(properties.driver_version);
        diag.selected_device_ids = Some((properties.vendor_id, properties.device_id));

        // ---- 扩展依赖解析 ---------------------------------------------------
        let dev_resolution = resolve_device_extensions(
            &requested_device_extensions,
            &dev_ext_names,
            &instance_exts,
            properties.api_version,
        );
        let mut device_exts = dev_resolution.enabled;
        diag.enabled_device_extensions = device_exts.clone();
        diag.skipped_device_extensions = dev_resolution.skipped.clone();
        store_init_diagnostics(&diag);

        for skipped_reason in &dev_resolution.skipped {
            eprintln!("[unbound-gpu] Optional device extension skipped: {skipped_reason}");
        }
        if !dev_resolution.missing_required.is_empty() {
            if let Some((utils, messenger)) = debug {
                utils.destroy_debug_utils_messenger(messenger, None);
            }
            instance.destroy_instance(None);
            return Err(GpuError::UnsupportedFeatures(vec!["device extension"]));
        }

        let needs_13_backports = properties.api_version < vk::make_api_version(0, 1, 3, 0);
        let has_enabled_dev_ext = |name: &str| device_exts.iter().any(|e| e == name);

        // ---- 特性探测 -------------------------------------------------------
        diag.stage = "FeatureVerification";
        let mut f12 = vk::PhysicalDeviceVulkan12Features::default();
        // 两者仅挂载其一：API 1.3 以下挂载 `VkPhysicalDeviceVulkan13Features` 属于未定义行为。
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
        let mut f_dynamic_rendering = vk::PhysicalDeviceDynamicRenderingFeatures::default();
        let mut f_synchronization2 = vk::PhysicalDeviceSynchronization2Features::default();
        // 呈现相关特性位于独立结构体中，仅在对应扩展已通过跨层校验后再链入查询。
        let mut present_wait_query = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
        let mut present_id_query = vk::PhysicalDevicePresentIdFeaturesKHR::default();
        /// `VK_EXT/KHR_present_mode_fifo_latest_ready` 特性查询/启用结构体。
        ///
        /// `ash` 0.38 早于该扩展，按 Vulkan 注册表规范（`sType = 1000361000`）手工对齐声明。
        #[repr(C)]
        struct PhysicalDevicePresentModeFifoLatestReadyFeatures {
            s_type: vk::StructureType,
            p_next: *mut core::ffi::c_void,
            present_mode_fifo_latest_ready: vk::Bool32,
        }
        const FIFO_LATEST_READY_FEATURES_STYPE: vk::StructureType =
            vk::StructureType::from_raw(1_000_361_000);

        let mut maintenance1_query = vk::PhysicalDeviceSwapchainMaintenance1FeaturesEXT::default();
        let mut demote_query =
            vk::PhysicalDeviceShaderDemoteToHelperInvocationFeaturesEXT::default();
        let mut latest_ready_query = PhysicalDevicePresentModeFifoLatestReadyFeatures {
            s_type: FIFO_LATEST_READY_FEATURES_STYPE,
            p_next: core::ptr::null_mut(),
            present_mode_fifo_latest_ready: vk::FALSE,
        };
        let has_latest_ready_ext = has_enabled_dev_ext("VK_KHR_present_mode_fifo_latest_ready")
            || has_enabled_dev_ext("VK_EXT_present_mode_fifo_latest_ready");
        let core;
        {
            let mut query = vk::PhysicalDeviceFeatures2::default().push_next(&mut f12);
            if needs_13_backports {
                query = query
                    .push_next(&mut f_dynamic_rendering)
                    .push_next(&mut f_synchronization2);
                if has_enabled_dev_ext("VK_EXT_shader_demote_to_helper_invocation") {
                    query = query.push_next(&mut demote_query);
                }
            } else {
                query = query.push_next(&mut f13);
            }
            if has_enabled_dev_ext("VK_KHR_present_id") {
                query = query.push_next(&mut present_id_query);
            }
            if has_enabled_dev_ext("VK_KHR_present_wait") {
                query = query.push_next(&mut present_wait_query);
            }
            if has_enabled_dev_ext("VK_EXT_swapchain_maintenance1") {
                query = query.push_next(&mut maintenance1_query);
            }
            if has_latest_ready_ext {
                latest_ready_query.p_next = query.p_next;
                query.p_next = (&raw mut latest_ready_query).cast::<core::ffi::c_void>();
            }
            instance.get_physical_device_features2(physical, &mut query);
            core = query.features;
        }
        let dynamic_rendering = if needs_13_backports {
            f_dynamic_rendering.dynamic_rendering == vk::TRUE
        } else {
            f13.dynamic_rendering == vk::TRUE
        };
        let synchronization2 = if needs_13_backports {
            f_synchronization2.synchronization2 == vk::TRUE
        } else {
            f13.synchronization2 == vk::TRUE
        };

        // 仅当 `VK_KHR_present_wait` 与 `VK_KHR_present_id` 的扩展与特性位同时为 TRUE 时才启用，
        // 否则从启用扩展列表中剔除，防止向 `vkCreateDevice` 传入未启用特性的扩展。
        let present_wait_supported = has_enabled_dev_ext("VK_KHR_present_wait")
            && has_enabled_dev_ext("VK_KHR_present_id")
            && present_wait_query.present_wait == vk::TRUE
            && present_id_query.present_id == vk::TRUE;
        // 先完成所有基于 `device_exts` 的只读判定，再执行 `retain` 剔除：
        // 闭包 `has_enabled_dev_ext` 持有不可变借用，需在其最后一次调用结束后才能可变借用。
        let swapchain_maintenance1_supported = has_enabled_dev_ext("VK_EXT_swapchain_maintenance1")
            && maintenance1_query.swapchain_maintenance1 == vk::TRUE;
        let fifo_latest_ready_supported =
            has_latest_ready_ext && latest_ready_query.present_mode_fifo_latest_ready == vk::TRUE;
        let external_memory_win32_supported = has_enabled_dev_ext("VK_KHR_external_memory_win32");
        let external_semaphore_win32_supported =
            has_enabled_dev_ext("VK_KHR_external_semaphore_win32");
        let win32_keyed_mutex_supported = has_enabled_dev_ext("VK_KHR_win32_keyed_mutex");
        if !present_wait_supported {
            device_exts.retain(|e| e != "VK_KHR_present_wait" && e != "VK_KHR_present_id");
        }

        if !swapchain_maintenance1_supported {
            device_exts.retain(|e| e != "VK_EXT_swapchain_maintenance1");
        }

        if !fifo_latest_ready_supported {
            device_exts.retain(|e| {
                e != "VK_KHR_present_mode_fifo_latest_ready"
                    && e != "VK_EXT_present_mode_fifo_latest_ready"
            });
        }
        diag.enabled_device_extensions = device_exts.clone();

        // Vulkan 1.2 的 `descriptorIndexing` 汇总位要求全部 20 余项子特性同时为 true；
        // Mesa Lavapipe 等软光栅驱动仅开启实际用到的 Bindless 子特性，因此按实际子集判定。
        let bindless_descriptor_indexing = f12.descriptor_indexing == vk::TRUE
            || (f12.runtime_descriptor_array == vk::TRUE
                && f12.descriptor_binding_partially_bound == vk::TRUE
                && f12.descriptor_binding_sampled_image_update_after_bind == vk::TRUE
                && f12.shader_sampled_image_array_non_uniform_indexing == vk::TRUE);
        let features = GpuFeatures {
            buffer_device_address: f12.buffer_device_address == vk::TRUE,
            descriptor_indexing: bindless_descriptor_indexing,
            runtime_descriptor_array: f12.runtime_descriptor_array == vk::TRUE,
            partially_bound_descriptors: f12.descriptor_binding_partially_bound == vk::TRUE,
            update_after_bind: f12.descriptor_binding_sampled_image_update_after_bind == vk::TRUE,
            dynamic_rendering,
            synchronization2,
            timeline_semaphore: f12.timeline_semaphore == vk::TRUE,
            host_query_reset: f12.host_query_reset == vk::TRUE,
            multi_draw_indirect: core.multi_draw_indirect == vk::TRUE,
            draw_indirect_count: f12.draw_indirect_count == vk::TRUE,
            draw_indirect_first_instance: core.draw_indirect_first_instance == vk::TRUE,
            shader_int64: core.shader_int64 == vk::TRUE,
            shader_float64: core.shader_float64 == vk::TRUE,
            independent_blend: core.independent_blend == vk::TRUE,
            sampler_anisotropy: core.sampler_anisotropy == vk::TRUE,
            shader_demote_to_helper_invocation: if needs_13_backports {
                demote_query.shader_demote_to_helper_invocation == vk::TRUE
            } else {
                f13.shader_demote_to_helper_invocation == vk::TRUE
            },
            swapchain_maintenance1: swapchain_maintenance1_supported,
            present_wait: present_wait_supported,
            present_id: present_wait_supported,
            present_mode_fifo_latest_ready: fifo_latest_ready_supported,
            texture_compression_bc: core.texture_compression_bc == vk::TRUE,
            rebar: false,
            external_memory_win32: external_memory_win32_supported,
            external_semaphore_win32: external_semaphore_win32_supported,
            win32_keyed_mutex: win32_keyed_mutex_supported,
        };

        let missing = features.missing_required();
        if !missing.is_empty() {
            diag.missing_required_features = missing.clone();
            store_init_diagnostics(&diag);
            if let Some((utils, messenger)) = debug {
                utils.destroy_debug_utils_messenger(messenger, None);
            }
            instance.destroy_instance(None);
            return Err(GpuError::UnsupportedFeatures(missing));
        }

        // ---- 队列族选择 -----------------------------------------------------
        diag.stage = "QueueFamilySelection";
        store_init_diagnostics(&diag);
        let families_props = instance.get_physical_device_queue_family_properties(physical);
        let mut graphics = None;
        let mut transfer = None;
        for (i, p) in families_props.iter().enumerate() {
            let f = p.queue_flags;
            if f.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE) {
                graphics.get_or_insert(i as u32);
            }
            // 优先选择仅支持传输能力的队列族：即专用 DMA 引擎。
            if f.contains(vk::QueueFlags::TRANSFER) && !f.contains(vk::QueueFlags::GRAPHICS) {
                transfer.get_or_insert(i as u32);
            }
        }
        let Some(graphics) = graphics else {
            if let Some((utils, messenger)) = debug {
                utils.destroy_debug_utils_messenger(messenger, None);
            }
            instance.destroy_instance(None);
            return Err(GpuError::NoSuitableDevice(
                "no graphics+compute queue family".into(),
            ));
        };
        let dedicated = transfer.is_some();
        let transfer = transfer.unwrap_or(graphics);
        let timestamp_valid_bits = families_props
            .get(graphics as usize)
            .map_or(0, |p| p.timestamp_valid_bits);
        let families = QueueFamilies {
            graphics,
            transfer,
            dedicated_transfer: dedicated,
            timestamp_valid_bits,
        };

        // ---- 逻辑设备创建 ---------------------------------------------------
        diag.stage = "vkCreateDevice";
        store_init_diagnostics(&diag);
        let mut used_families = vec![graphics];
        if transfer != graphics {
            used_families.push(transfer);
        }
        used_families.sort_unstable();
        used_families.dedup();
        let priorities = [1.0f32];
        let queue_infos: Vec<vk::DeviceQueueCreateInfo<'_>> = used_families
            .iter()
            .map(|f| {
                vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(*f)
                    .queue_priorities(&priorities)
            })
            .collect();

        let mut enabled_features12 = vk::PhysicalDeviceVulkan12Features::default()
            .buffer_device_address(features.buffer_device_address)
            .descriptor_indexing(f12.descriptor_indexing == vk::TRUE)
            .runtime_descriptor_array(features.runtime_descriptor_array)
            .descriptor_binding_partially_bound(features.partially_bound_descriptors)
            .descriptor_binding_sampled_image_update_after_bind(features.update_after_bind)
            .descriptor_binding_variable_descriptor_count(features.runtime_descriptor_array)
            .shader_sampled_image_array_non_uniform_indexing(features.runtime_descriptor_array)
            .timeline_semaphore(features.timeline_semaphore)
            .host_query_reset(features.host_query_reset)
            .draw_indirect_count(features.draw_indirect_count);
        let mut enabled_features13 = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(features.dynamic_rendering)
            .synchronization2(features.synchronization2)
            .shader_demote_to_helper_invocation(features.shader_demote_to_helper_invocation);
        let mut enabled_dynamic_rendering = vk::PhysicalDeviceDynamicRenderingFeatures::default()
            .dynamic_rendering(features.dynamic_rendering);
        let mut enabled_synchronization2 = vk::PhysicalDeviceSynchronization2Features::default()
            .synchronization2(features.synchronization2);
        let enabled_core = vk::PhysicalDeviceFeatures::default()
            .multi_draw_indirect(features.multi_draw_indirect)
            // MDI 压缩为每个 (layer, barrier, variant) 组生成一个批次，除首批次外均携带
            // 非零 `firstInstance`。若未启用该特性，驱动可能忽略它并重复绘制第一批图元。
            .draw_indirect_first_instance(features.draw_indirect_first_instance)
            .independent_blend(features.independent_blend)
            .sampler_anisotropy(features.sampler_anisotropy)
            .shader_int64(features.shader_int64)
            .shader_float64(features.shader_float64)
            .texture_compression_bc(features.texture_compression_bc);

        let dev_ext_cstrings = cstrings(&device_exts);
        let dev_ext_ptrs = raw_ptrs(&dev_ext_cstrings);

        // 严禁在未启用对应设备扩展时将 `present_id_features`、`present_wait_features` 或
        // `maintenance1_features` 链入 `VkDeviceCreateInfo::pNext`：Windows 10 旧驱动遇到
        // 未启用扩展的 pNext 结构体将直接报错 `VK_ERROR_EXTENSION_NOT_PRESENT` 或触发未定义行为。
        let mut present_wait_features =
            vk::PhysicalDevicePresentWaitFeaturesKHR::default().present_wait(features.present_wait);
        let mut present_id_features =
            vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(features.present_id);
        let mut maintenance1_features =
            vk::PhysicalDeviceSwapchainMaintenance1FeaturesEXT::default()
                .swapchain_maintenance1(features.swapchain_maintenance1);
        let mut demote_features =
            vk::PhysicalDeviceShaderDemoteToHelperInvocationFeaturesEXT::default()
                .shader_demote_to_helper_invocation(features.shader_demote_to_helper_invocation);

        let mut device_create = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_infos)
            .enabled_extension_names(&dev_ext_ptrs)
            .enabled_features(&enabled_core)
            .push_next(&mut enabled_features12);
        if needs_13_backports {
            // Vulkan 1.2 路径：特性来自 KHR 扩展结构体，严禁链入 1.3 核心结构体。
            device_create = device_create
                .push_next(&mut enabled_dynamic_rendering)
                .push_next(&mut enabled_synchronization2);
            if features.shader_demote_to_helper_invocation {
                device_create = device_create.push_next(&mut demote_features);
            }
        } else {
            device_create = device_create.push_next(&mut enabled_features13);
        }
        if features.present_id {
            device_create = device_create.push_next(&mut present_id_features);
        }
        if features.present_wait {
            device_create = device_create.push_next(&mut present_wait_features);
        }
        if features.swapchain_maintenance1 {
            device_create = device_create.push_next(&mut maintenance1_features);
        }
        let mut latest_ready_features = PhysicalDevicePresentModeFifoLatestReadyFeatures {
            s_type: FIFO_LATEST_READY_FEATURES_STYPE,
            p_next: core::ptr::null_mut(),
            present_mode_fifo_latest_ready: if features.present_mode_fifo_latest_ready {
                vk::TRUE
            } else {
                vk::FALSE
            },
        };
        if features.present_mode_fifo_latest_ready {
            latest_ready_features.p_next = device_create.p_next.cast_mut();
            device_create.p_next = (&raw const latest_ready_features).cast::<core::ffi::c_void>();
        }

        let device = match instance.create_device(physical, &device_create, None) {
            Ok(dev) => dev,
            Err(err) => {
                if let Some((utils, messenger)) = debug {
                    utils.destroy_debug_utils_messenger(messenger, None);
                }
                instance.destroy_instance(None);
                store_init_diagnostics(&diag);
                return Err(GpuError::Vulkan(err));
            }
        };

        Self::finish(
            entry,
            instance,
            debug,
            physical,
            device,
            properties,
            families,
            features,
            device_exts,
            instance_exts,
            config,
        )
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn finish(
        entry: ash::Entry,
        instance: ash::Instance,
        debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
        physical: vk::PhysicalDevice,
        device: ash::Device,
        properties: vk::PhysicalDeviceProperties,
        families: QueueFamilies,
        mut features: GpuFeatures,
        enabled_device_extensions: Vec<String>,
        enabled_instance_extensions: Vec<String>,
        config: GpuConfig,
    ) -> Result<Self, GpuError> {
        let graphics_queue = device.get_device_queue(families.graphics, 0);
        let transfer_queue = if families.dedicated_transfer {
            device.get_device_queue(families.transfer, 0)
        } else {
            graphics_queue
        };

        let memory_properties = instance.get_physical_device_memory_properties(physical);

        // ReBAR 检测：若同时具备设备本地与宿主可见属性的最大堆足够大，说明 CPU 可直接写入显存。
        features.rebar = (0..memory_properties.memory_type_count as usize).any(|i| {
            let t = memory_properties.memory_types[i];
            t.property_flags.contains(
                vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE,
            ) && memory_properties.memory_heaps[t.heap_index as usize].size > (256 << 20)
        });

        // 探测 `BC7_UNORM_BLOCK` 的最优平铺格式能力（采样 + 传输目标 + 线性过滤）。
        let bc7_format_props =
            instance.get_physical_device_format_properties(physical, vk::Format::BC7_UNORM_BLOCK);
        let required_bc7_features = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::TRANSFER_DST
            | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR;
        let supports_bc7 = features.texture_compression_bc
            && bc7_format_props
                .optimal_tiling_features
                .contains(required_bc7_features);
        let compressed_textures = CompressedTextureCapabilities {
            supports_bc7,
            active_backend: if supports_bc7 {
                CompressedTextureBackend::NativeBc7
            } else {
                CompressedTextureBackend::Rgba8Fallback
            },
        };

        // 探测浮点纹理格式（`R32_SFLOAT` / `R16G16B16A16_SFLOAT`）的最优平铺线性过滤能力。
        let r32_float_filter_linear = instance
            .get_physical_device_format_properties(physical, vk::Format::R32_SFLOAT)
            .optimal_tiling_features
            .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR);
        let rgba16_float_filter_linear = instance
            .get_physical_device_format_properties(physical, vk::Format::R16G16B16A16_SFLOAT)
            .optimal_tiling_features
            .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR);

        // 时间线信号量，供各子系统精确判断某帧何时在 GPU 上真正执行完毕。
        let sem_type = vk::SemaphoreTypeCreateInfo::default()
            .semaphore_type(vk::SemaphoreType::TIMELINE)
            .initial_value(0);
        let mut sem_type = sem_type;
        let timeline_semaphore = device
            .create_semaphore(
                &vk::SemaphoreCreateInfo::default().push_next(&mut sem_type),
                None,
            )
            .map_err(GpuError::Vulkan)?;
        let timeline = Timeline {
            semaphore: timeline_semaphore,
            value: AtomicU64::new(0),
        };

        let command_pool = device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(families.graphics)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .map_err(GpuError::Vulkan)?;

        let frame_count = config.frames_in_flight.max(1);
        let cmd_buffers = device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(command_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(frame_count),
            )
            .map_err(GpuError::Vulkan)?;

        let mut frames = Vec::with_capacity(frame_count as usize);
        for (i, cmd) in cmd_buffers.into_iter().enumerate() {
            let in_flight = device
                .create_fence(
                    &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                    None,
                )
                .map_err(GpuError::Vulkan)?;
            frames.push(FrameSync {
                in_flight,
                command_buffer: cmd,
                timeline_value: i as u64,
            });
        }

        let khr_dynamic_rendering = ash::khr::dynamic_rendering::Device::new(&instance, &device);
        let khr_synchronization2 = ash::khr::synchronization2::Device::new(&instance, &device);
        let khr_draw_indirect_count =
            ash::khr::draw_indirect_count::Device::new(&instance, &device);

        let max_image_dimension_2d = properties.limits.max_image_dimension2_d;
        let supports_memory_budget_ext = enabled_device_extensions
            .iter()
            .any(|ext| ext == "VK_EXT_memory_budget");

        // 探测物理设备 `deviceLUID`：仅在 Windows 上导出供上层匹配 DXGI Adapter，
        // 非 Windows 或驱动未声明 `deviceLUIDValid` 时一律返回 `None`。
        #[cfg(windows)]
        let device_luid = {
            let mut id_props = vk::PhysicalDeviceIDProperties::default();
            let mut props2 = vk::PhysicalDeviceProperties2::default().push_next(&mut id_props);
            instance.get_physical_device_properties2(physical, &mut props2);
            PhysicalDeviceLuid::from_vk_raw(
                id_props.device_luid,
                id_props.device_luid_valid == vk::TRUE,
                id_props.device_node_mask,
            )
        };
        #[cfg(not(windows))]
        let device_luid: Option<PhysicalDeviceLuid> = None;

        let pipeline_cache_key = crate::pipeline_cache::PipelineCacheKey::from_properties(
            &properties,
            crate::pipeline_cache::spirv_fingerprint(),
        );
        let pipeline_cache_path = config
            .pipeline_cache_path
            .clone()
            .or_else(crate::pipeline_cache::default_pipeline_cache_path);
        let loaded_cache = pipeline_cache_path
            .as_deref()
            .map_or(crate::pipeline_cache::CacheLoadOutcome::Miss, |path| {
                crate::pipeline_cache::load_pipeline_cache_blob(path, &pipeline_cache_key)
            });
        let (pipeline_cache, pipeline_cache_hit) = if loaded_cache.is_hit() {
            let create_info =
                vk::PipelineCacheCreateInfo::default().initial_data(loaded_cache.as_bytes());
            match device.create_pipeline_cache(&create_info, None) {
                Ok(cache) => (cache, true),
                // 驱动拒绝已加载数据时静默丢弃并重建空缓存，避免阻塞启动。
                Err(_) => {
                    let fallback = device
                        .create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None)
                        .map_err(GpuError::Vulkan)?;
                    (fallback, false)
                }
            }
        } else {
            let cache = device
                .create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None)
                .map_err(GpuError::Vulkan)?;
            (cache, false)
        };

        let suballocator = std::sync::Arc::new(std::sync::Mutex::new(
            crate::suballocator::SubAllocator::default(),
        ));
        let lifetime = DeviceLifetime {
            device: device.clone(),
            alive: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            suballocator: std::sync::Arc::clone(&suballocator),
        };

        Ok(Self {
            entry,
            instance,
            debug,
            physical,
            device,
            properties,
            memory_properties,
            families,
            graphics_queue,
            transfer_queue,
            features,
            compressed_textures,
            r32_float_filter_linear,
            rgba16_float_filter_linear,
            max_image_dimension_2d,
            supports_memory_budget_ext,
            device_luid,
            enabled_device_extensions,
            enabled_instance_extensions,
            khr_dynamic_rendering,
            khr_synchronization2,
            khr_draw_indirect_count,
            timeline,
            frames,
            command_pool,
            graphics_queue_lock: std::sync::Arc::new(std::sync::Mutex::new(())),
            single_time_lock: std::sync::Mutex::new(()),
            pipeline_cache,
            pipeline_cache_key,
            pipeline_cache_path,
            pipeline_cache_hit,
            pipeline_cache_save_lock: std::sync::Mutex::new(()),
            pipeline_cache_skip_flush: std::sync::atomic::AtomicBool::new(false),
            destroyed: std::sync::atomic::AtomicBool::new(false),
            device_lost: std::sync::atomic::AtomicBool::new(false),
            config,
            suballocator,
            lifetime,
        })
    }

    /// 返回物理设备类型（如 `DISCRETE_GPU`、`INTEGRATED_GPU`、`CPU`）。
    #[must_use]
    pub const fn device_type(&self) -> vk::PhysicalDeviceType {
        self.properties.device_type
    }

    /// 当选中设备为 CPU 软光栅实现（如 Mesa Lavapipe / SwiftShader）时返回 true。
    #[must_use]
    pub fn is_software_rasterizer(&self) -> bool {
        self.properties.device_type == vk::PhysicalDeviceType::CPU
    }

    /// 设备图形队列是否支持有效的 GPU 时间戳查询（需同时满足 `timestampPeriod > 0` 且 `timestampValidBits > 0`）。
    #[must_use]
    pub fn timestamp_supported(&self) -> bool {
        let period = self.properties.limits.timestamp_period;
        period > 0.0 && period.is_finite() && self.families.timestamp_valid_bits > 0
    }

    #[must_use]
    pub fn device_name(&self) -> String {
        self.properties
            .device_name_as_c_str()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "<unnamed>".into())
    }

    #[must_use]
    pub fn api_version(&self) -> (u32, u32, u32) {
        (
            vk::api_version_major(self.properties.api_version),
            vk::api_version_minor(self.properties.api_version),
            vk::api_version_patch(self.properties.api_version),
        )
    }

    #[must_use]
    pub fn frames_in_flight(&self) -> u32 {
        self.frames.len() as u32
    }

    /// 返回当前设备协商后的视频帧上传能力与层级画像。
    #[must_use]
    pub fn video_upload_capabilities(&self) -> crate::video::VideoUploadCapabilities {
        crate::video::VideoUploadCapabilities::from_device_extensions(
            self.features.external_memory_win32,
            self.frames_in_flight() as usize,
        )
    }

    /// 返回当前设备的 BC7 压缩纹理硬件能力与生效后端快照。
    #[must_use]
    pub const fn compressed_texture_capabilities(&self) -> CompressedTextureCapabilities {
        self.compressed_textures
    }

    /// 返回物理设备是否支持 `VK_FORMAT_R32_SFLOAT` 的线性过滤采样（`SAMPLED_IMAGE_FILTER_LINEAR`）。
    #[must_use]
    pub const fn r32_float_filter_linear(&self) -> bool {
        self.r32_float_filter_linear
    }

    /// 返回物理设备是否支持 `VK_FORMAT_R16G16B16A16_SFLOAT` 的线性过滤采样（`SAMPLED_IMAGE_FILTER_LINEAR`）。
    #[must_use]
    pub const fn rgba16_float_filter_linear(&self) -> bool {
        self.rgba16_float_filter_linear
    }

    /// 返回物理设备支持的单张 2D 纹理最大边长（`limits.maxImageDimension2D`，像素）。
    #[must_use]
    pub const fn max_image_dimension_2d(&self) -> u32 {
        self.max_image_dimension_2d
    }

    /// 返回当前逻辑设备是否已启用 `VK_EXT_memory_budget` 扩展。
    #[must_use]
    pub const fn supports_memory_budget_ext(&self) -> bool {
        self.supports_memory_budget_ext
    }

    /// 返回当前物理设备的 Windows DXGI `deviceLUID`（非 Windows 或驱动不支持时返回 `None`）。
    #[must_use]
    pub const fn device_luid(&self) -> Option<PhysicalDeviceLuid> {
        self.device_luid
    }

    /// 当前物理设备是否成功导出了有效的 Windows DXGI `deviceLUID`。
    #[must_use]
    pub const fn has_device_luid(&self) -> bool {
        self.device_luid.is_some()
    }

    /// 返回当前设备协商后的 Win32 外部显存与跨 API 同步扩展能力快照。
    #[must_use]
    pub const fn win32_external_sync_capabilities(&self) -> Win32ExternalSyncCapabilities {
        Win32ExternalSyncCapabilities {
            external_memory_win32: self.features.external_memory_win32,
            external_semaphore_win32: self.features.external_semaphore_win32,
            win32_keyed_mutex: self.features.win32_keyed_mutex,
        }
    }

    /// 查询当前 GPU 的设备本地显存预算、占用与单张 2D 纹理尺寸上限快照。
    ///
    /// * 当设备已启用 `VK_EXT_memory_budget` 时，通过 `vkGetPhysicalDeviceMemoryProperties2`
    ///   实时读取各 `DEVICE_LOCAL` 堆的 `heapBudget` 与 `heapUsage`；
    /// * 当驱动不支持该扩展时，安全回退为 `budget_bytes = device_local_total_bytes`
    ///   与 `usage_bytes = tracked_vram_bytes`。
    #[must_use]
    pub fn query_vram_telemetry(&self, tracked_vram_bytes: u64) -> GpuVramTelemetry {
        if self.supports_memory_budget_ext {
            let mut budget_props = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
            let memory_properties = {
                let mut mem_props2 =
                    vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget_props);
                // SAFETY: `self.instance` 与 `self.physical` 均有效，且已确认启用
                // `VK_EXT_memory_budget` 扩展，链入 `VkPhysicalDeviceMemoryBudgetPropertiesEXT` 合法。
                unsafe {
                    self.instance
                        .get_physical_device_memory_properties2(self.physical, &mut mem_props2);
                }
                mem_props2.memory_properties
            };
            build_gpu_vram_telemetry_with_device_kind(
                &memory_properties,
                Some(&budget_props.heap_budget),
                Some(&budget_props.heap_usage),
                tracked_vram_bytes,
                self.max_image_dimension_2d,
                self.is_software_rasterizer(),
            )
        } else {
            build_gpu_vram_telemetry_with_device_kind(
                &self.memory_properties,
                None,
                None,
                tracked_vram_bytes,
                self.max_image_dimension_2d,
                self.is_software_rasterizer(),
            )
        }
    }

    /// 内存类型查找的公开封装（供纹理池使用）。
    #[must_use]
    pub fn memory_type_index_public(&self, kind: MemoryKind) -> Option<u32> {
        choose_memory_type(self.memory_types(), u32::MAX, kind)
    }

    /// 返回设备实际报告的所有内存类型。
    fn memory_types(&self) -> &[vk::MemoryType] {
        &self.memory_properties.memory_types[..self.memory_properties.memory_type_count as usize]
    }

    /// 查找既匹配 `kind` 又满足资源 `memoryTypeBits` 掩码的内存类型。
    ///
    /// 若类型索引不在图像的掩码内，`vkBindImageMemory` 会直接失败。
    #[must_use]
    pub fn memory_type_index_for_bits(&self, bits: u32, kind: MemoryKind) -> Option<u32> {
        choose_memory_type(self.memory_types(), bits, kind)
    }

    /// 为外部显存导入句柄查找驱动兼容的内存类型索引（优先设备本地，缺失时安全回退）。
    #[must_use]
    pub fn external_memory_type_index_for_bits(&self, bits: u32) -> Option<u32> {
        choose_external_memory_type(self.memory_types(), bits)
    }

    /// 返回块式显存子分配器的当前可观测统计快照。
    #[must_use]
    pub fn suballocator_stats(&self) -> crate::suballocator::SubAllocatorStats {
        self.suballocator
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stats()
    }

    /// 为托管图像/外部纹理从块式显存子分配器申请设备本地显存。
    ///
    /// # Errors
    /// 当请求大小为 0 或底层驱动拒绝分配时返回 [`GpuError`]。
    pub(crate) fn allocate_image_memory(
        &self,
        requirements: vk::MemoryRequirements,
        type_index: u32,
    ) -> Result<crate::suballocator::SubAllocation<vk::DeviceMemory>, GpuError> {
        let mut backend = VkMemoryBackend {
            device: &self.device,
        };
        let key = crate::suballocator::SubAllocBucketKey {
            memory_type_index: type_index,
            device_address: false,
            resource_class: crate::suballocator::SubAllocResourceClass::Image,
        };
        let mut guard = self
            .suballocator
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .allocate(
                &mut backend,
                key,
                requirements.size,
                requirements.alignment,
                false,
            )
            .map_err(|err| match err {
                crate::suballocator::SubAllocError::ZeroSize => {
                    GpuError::Allocation("zero-sized image allocation".into())
                }
                crate::suballocator::SubAllocError::Backend(vk_err) => GpuError::from(vk_err),
            })
    }

    /// 将子分配句柄归还给块式显存子分配器；当所属块清空时自动调用 `vkFreeMemory`。
    pub(crate) fn free_suballocation(
        &self,
        alloc: crate::suballocator::SubAllocation<vk::DeviceMemory>,
    ) {
        let mut backend = VkMemoryBackend {
            device: &self.device,
        };
        let mut guard = self
            .suballocator
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.free(&mut backend, alloc);
    }

    /// 创建缓冲区并绑定其设备内存（经块式显存子分配器分桶复用）。
    ///
    /// # Errors
    /// 若无匹配内存类型或驱动拒绝分配则返回 [`GpuError::Allocation`]。
    pub fn create_buffer(
        &self,
        size: u64,
        usage: vk::BufferUsageFlags,
        kind: MemoryKind,
        name: &str,
    ) -> Result<Buffer, GpuError> {
        use ash::vk::Handle as _;

        if size == 0 {
            return Err(GpuError::Allocation(format!("{name}: zero-sized buffer")));
        }
        // SAFETY: 顺序创建 Vulkan 资源；任意步骤失败均会在返回前清理已创建对象。
        unsafe {
            let buffer = self
                .device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(size)
                        .usage(usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .map_err(GpuError::Vulkan)?;

            let requirements = self.device.get_buffer_memory_requirements(buffer);
            let Some(type_index) =
                self.memory_type_index_for_bits(requirements.memory_type_bits, kind)
            else {
                self.device.destroy_buffer(buffer, None);
                return Err(GpuError::Allocation(format!(
                    "{name}: no memory type for {kind:?}"
                )));
            };

            let mem_flags = self.memory_properties.memory_types[type_index as usize].property_flags;
            let host_visible = mem_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE);
            let host_coherent = mem_flags.contains(vk::MemoryPropertyFlags::HOST_COHERENT);
            let device_address = usage.contains(vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS);
            let key = crate::suballocator::SubAllocBucketKey {
                memory_type_index: type_index,
                device_address,
                resource_class: crate::suballocator::SubAllocResourceClass::Buffer,
            };

            let alloc = {
                let mut backend = VkMemoryBackend {
                    device: &self.device,
                };
                let mut guard = self
                    .suballocator
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.allocate(
                    &mut backend,
                    key,
                    requirements.size,
                    requirements.alignment,
                    host_visible,
                )
            };
            let alloc = match alloc {
                Ok(a) => a,
                Err(crate::suballocator::SubAllocError::ZeroSize) => {
                    self.device.destroy_buffer(buffer, None);
                    return Err(GpuError::Allocation(format!("{name}: zero-sized buffer")));
                }
                Err(crate::suballocator::SubAllocError::Backend(e)) => {
                    self.device.destroy_buffer(buffer, None);
                    return Err(GpuError::from(e));
                }
            };

            if let Err(e) = self
                .device
                .bind_buffer_memory(buffer, alloc.memory, alloc.offset)
            {
                self.device.destroy_buffer(buffer, None);
                self.free_suballocation(alloc);
                return Err(GpuError::from(e));
            }

            let mapped = if host_visible && !alloc.mapped.is_null() {
                alloc.mapped.add(alloc.offset as usize)
            } else {
                core::ptr::null_mut()
            };

            let address = if device_address {
                self.device.get_buffer_device_address(
                    &vk::BufferDeviceAddressInfo::default().buffer(buffer),
                )
            } else {
                0
            };

            self.suballocator
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .track_buffer(buffer.as_raw(), alloc);

            Ok(Buffer {
                raw: buffer,
                memory: alloc.memory,
                size,
                allocation_size: requirements.size,
                address,
                mapped,
                host_visible,
                host_coherent,
            })
        }
    }

    /// 销毁缓冲区及其绑定的内存（经子分配器归还；非子分配缓冲回退至直接释放）。
    ///
    /// # Safety
    /// 调用方须确保已无任何命令缓冲区仍引用该缓冲区。
    pub unsafe fn destroy_buffer(&self, buffer: &Buffer) {
        use ash::vk::Handle as _;

        let tracked = self
            .suballocator
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take_buffer(buffer.raw.as_raw());
        self.device.destroy_buffer(buffer.raw, None);
        if let Some(alloc) = tracked {
            self.free_suballocation(alloc);
        } else {
            if !buffer.mapped.is_null() {
                self.device.unmap_memory(buffer.memory);
            }
            self.device.free_memory(buffer.memory, None);
        }
    }

    /// 将 `data` 写入宿主可见缓冲区。
    ///
    /// # Safety
    /// `offset + data.len()` 必须位于缓冲区范围内，且不得与 GPU 读取该范围产生数据竞争。
    pub unsafe fn write_host<T: bytemuck::Pod>(
        &self,
        buffer: &Buffer,
        offset: u64,
        data: &[T],
    ) -> bool {
        let bytes = bytemuck::cast_slice(data);
        let Some(ptr) = buffer.host_ptr(offset) else {
            return false;
        };
        if offset as usize + bytes.len() > buffer.size as usize {
            return false;
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        // 所分配内存可能非宿主一致（首选类型不可用时驱动可能回退），
        // 不刷写会导致 GPU 读到陈旧数据；对一致性内存而言刷写为空操作。
        self.flush(buffer, offset, bytes.len() as u64);
        true
    }

    /// 刷写已映射内存范围（一致性内存为空操作，否则必需）。
    ///
    /// 遵循 `VUID-VkMappedMemoryRange-size-00685` 对 `nonCoherentAtomSize` 对齐的要求；
    /// 对经块式子分配器创建的缓冲区自动叠加块内基偏移并使用块容量作为边界。
    ///
    /// # Safety
    /// `offset..offset+len` 必须位于已映射缓冲区范围内。
    pub unsafe fn flush(&self, buffer: &Buffer, offset: u64, len: u64) {
        use ash::vk::Handle as _;

        if buffer.mapped.is_null() || buffer.host_coherent || len == 0 {
            return;
        }
        let (base_offset, allocation_cap) = self
            .suballocator
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .buffer_range(buffer.raw.as_raw())
            .unwrap_or((0, buffer.allocation_size));
        let atom = self.properties.limits.non_coherent_atom_size.max(1);
        let Some((aligned_offset, size)) = align_mapped_range(
            base_offset.saturating_add(offset),
            len,
            atom,
            allocation_cap,
        ) else {
            return;
        };
        let range = vk::MappedMemoryRange::default()
            .memory(buffer.memory)
            .offset(aligned_offset)
            .size(size);
        let _ = self.device.flush_mapped_memory_ranges(&[range]);
    }

    /// 获取图形队列提交与呈现的串行化互斥锁。
    ///
    /// 当多个 [`crate::frame::Renderer`] 共享同一 `Arc<Gpu>` 时，所有对
    /// [`Self::graphics_queue`] 的提交与呈现调用必须持锁执行，以满足 Vulkan
    /// 规范对队列外部同步的硬性要求。
    pub fn lock_graphics_queue(&self) -> std::sync::MutexGuard<'_, ()> {
        self.graphics_queue_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(windows)]
    pub(crate) fn clone_graphics_queue_lock(&self) -> std::sync::Arc<std::sync::Mutex<()>> {
        std::sync::Arc::clone(&self.graphics_queue_lock)
    }

    /// 在图形队列互斥锁保护下执行 `vkQueueSubmit`。
    ///
    /// # Errors
    /// 透传 Vulkan 提交错误（含设备丢失）。
    ///
    /// # Safety
    /// 调用方须保证 `submits` 中的命令缓冲区、信号量与 `fence` 均有效且未被并发访问。
    pub unsafe fn submit_graphics_queue(
        &self,
        submits: &[vk::SubmitInfo<'_>],
        fence: vk::Fence,
    ) -> Result<(), GpuError> {
        let _guard = self.lock_graphics_queue();
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
        );
        let res = self
            .device
            .queue_submit(self.graphics_queue, submits, fence)
            .map_err(GpuError::from);
        if res.is_ok() {
            crate::breadcrumb::GpuPhaseBreadcrumb::record(
                crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
            );
        }
        res
    }

    /// 在图形队列互斥锁保护下执行 `vkQueueSubmit2`。
    ///
    /// # Errors
    /// 透传 Vulkan 提交错误（含设备丢失）。
    ///
    /// # Safety
    /// 调用方须保证 `submits` 中的命令缓冲区、信号量与 `fence` 均有效且未被并发访问。
    pub unsafe fn submit_graphics_queue2(
        &self,
        submits: &[vk::SubmitInfo2<'_>],
        fence: vk::Fence,
    ) -> Result<(), GpuError> {
        let _guard = self.lock_graphics_queue();
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
        );
        let res = self
            .device
            .queue_submit2(self.graphics_queue, submits, fence)
            .map_err(GpuError::from);
        if res.is_ok() {
            crate::breadcrumb::GpuPhaseBreadcrumb::record(
                crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
            );
        }
        res
    }

    /// 在图形队列上开启一个持锁的一次性命令缓冲区守卫。
    ///
    /// 返回的 [`SingleTimeCommand`] 在整个“分配 → 录制 → 结束 → 提交等待 → 释放”生命周期内
    /// 持续持有 `single_time_lock`，严格满足 Vulkan 对 `VkCommandPool` 的外部同步契约；
    /// 若录制阶段提前返回错误，守卫在 `Drop` 时会自动释放命令缓冲区后再解锁。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn begin_single_time(&self) -> Result<SingleTimeCommand<'_>, GpuError> {
        let pool_guard = self
            .single_time_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // SAFETY: `pool_guard` 已独占 `self.command_pool`；分配与开始录制均在锁内完成。
        unsafe {
            let cmd = self.device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.command_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )?[0];
            if let Err(err) = self.device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            ) {
                self.device.free_command_buffers(self.command_pool, &[cmd]);
                return Err(GpuError::from(err));
            }
            Ok(SingleTimeCommand {
                gpu: self,
                cmd,
                _pool_guard: pool_guard,
                finished: false,
            })
        }
    }

    /// 提交一次性命令缓冲区守卫并等待执行完成，随后在持锁状态下释放命令缓冲区。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn end_single_time(&self, cmd: SingleTimeCommand<'_>) -> Result<(), GpuError> {
        cmd.finish()
    }

    /// 在 `single_time_lock` 保护下执行一次性命令缓冲区的分配、闭包录制、提交等待与释放。
    ///
    /// # Errors
    /// 透传闭包错误或 Vulkan 调用错误。
    pub fn with_single_time<R>(
        &self,
        record: impl FnOnce(vk::CommandBuffer) -> Result<R, GpuError>,
    ) -> Result<R, GpuError> {
        let cmd = self.begin_single_time()?;
        let out = record(*cmd)?;
        cmd.finish()?;
        Ok(out)
    }

    /// 通过暂存缓冲区将 `bytes` 上传到设备本地缓冲区。
    ///
    /// # Errors
    /// 透传分配与 Vulkan 调用错误。
    pub fn upload_buffer(&self, dst: &Buffer, offset: u64, bytes: &[u8]) -> Result<(), GpuError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let staging = self.create_buffer(
            bytes.len() as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryKind::HostVisible,
            "staging-upload",
        )?;
        // SAFETY: 暂存缓冲区由本调用独占。
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), staging.mapped, bytes.len());
            let cmd = self.begin_single_time()?;
            self.device.cmd_copy_buffer(
                *cmd,
                staging.raw,
                dst.raw,
                &[vk::BufferCopy::default()
                    .src_offset(0)
                    .dst_offset(offset)
                    .size(bytes.len() as u64)],
            );
            self.end_single_time(cmd)?;
            self.destroy_buffer(&staging);
        }
        Ok(())
    }

    /// 阻塞等待直至 GPU 在时间线上完成 `value`。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含设备丢失）。
    pub fn wait_timeline(&self, value: u64) -> Result<(), GpuError> {
        // SAFETY: 标准时间线信号量等待。
        unsafe {
            let semaphores = [self.timeline.semaphore];
            let values = [value];
            let info = vk::SemaphoreWaitInfo::default()
                .semaphores(&semaphores)
                .values(&values);
            self.device.wait_semaphores(&info, u64::MAX)?;
        }
        self.timeline.completed(value);
        Ok(())
    }

    /// 等待指定的一组围栏全部完成，不阻塞共享逻辑设备上其他窗口的提交队列。
    ///
    /// # Errors
    /// 透传 Vulkan 围栏等待错误（含设备丢失）。
    pub fn wait_for_fences(&self, fences: &[vk::Fence]) -> Result<(), GpuError> {
        if self.is_device_lost() || self.is_destroyed() {
            return Err(GpuError::DeviceLost);
        }
        if fences.is_empty() {
            return Ok(());
        }
        // SAFETY: 调用方保证 `fences` 均归属于本逻辑设备且当前有效。
        unsafe {
            self.device
                .wait_for_fences(fences, true, u64::MAX)
                .map_err(GpuError::from)
        }
    }

    /// 阻塞等待图形/呈现队列空闲（持队列互斥锁以满足 Vulkan 外部同步约束）。
    ///
    /// 用于多窗口共享设备上单窗销毁交换链与信号量前的最小作用域同步：
    /// 既确保 `vkQueuePresentKHR` 对 `render_finished` 信号量与 `VkSwapchainKHR`
    /// 的队列引用全部退役（避免 `VUID-vkDestroySemaphore-semaphore-05149` 与
    /// `VUID-vkDestroySwapchainKHR-swapchain-01282`），又避免阻塞专用传输队列。
    pub fn wait_graphics_queue_idle(&self) {
        if self.is_device_lost() || self.is_destroyed() {
            return;
        }
        let _queue_guard = self.lock_graphics_queue();
        // SAFETY: 持 `graphics_queue_lock` 满足 `vkQueueWaitIdle` 的队列外部同步要求。
        unsafe {
            let _ = self.device.queue_wait_idle(self.graphics_queue);
        }
    }

    /// 阻塞等待整个设备空闲。
    pub fn wait_idle(&self) {
        if self.is_device_lost() || self.is_destroyed() {
            return;
        }
        let _queue_guard = self.lock_graphics_queue();
        // SAFETY: 设备存活且已持图形队列互斥锁满足队列外部同步约束。
        unsafe {
            let _ = self.device.device_wait_idle();
        }
    }

    /// 返回设备共享的 `VkPipelineCache` 句柄，供所有图形与计算管线复用。
    #[must_use]
    pub const fn pipeline_cache(&self) -> vk::PipelineCache {
        self.pipeline_cache
    }

    /// 启动阶段是否成功命中有效的磁盘 `VkPipelineCache`（供 `StartupTrace` 记录）。
    #[must_use]
    pub const fn pipeline_cache_hit(&self) -> bool {
        self.pipeline_cache_hit
    }

    /// 返回当前设备对应的五元组管线缓存失效键。
    #[must_use]
    pub const fn pipeline_cache_key(&self) -> crate::pipeline_cache::PipelineCacheKey {
        self.pipeline_cache_key
    }

    /// 返回当前生效的磁盘管线缓存路径（若有）。
    #[must_use]
    pub fn pipeline_cache_path(&self) -> Option<&std::path::Path> {
        self.pipeline_cache_path.as_deref()
    }

    /// 返回磁盘管线缓存是否已被作废并启用跳过退出回写守卫。
    #[must_use]
    pub fn is_pipeline_cache_invalidated(&self) -> bool {
        self.pipeline_cache_skip_flush.load(Ordering::Acquire)
    }

    /// 作废磁盘 `VkPipelineCache` 并置位「跳过退出回写」守卫，阻断退出阶段旧缓存回写竞态。
    ///
    /// 在 `pipeline_cache_save_lock` 保护下先原子置位 `pipeline_cache_skip_flush = true`，
    /// 再安全删除磁盘缓存文件：
    /// - 返回 `Ok(true)` 表示已成功删除磁盘缓存文件；
    /// - 返回 `Ok(false)` 表示无有效路径或磁盘文件原本不存在（守卫仍保持置位）。
    ///
    /// # Errors
    /// 当磁盘缓存文件存在但删除失败时返回底层 [`std::io::Error`]。
    pub fn invalidate_pipeline_cache_and_skip_flush(&self) -> std::io::Result<bool> {
        crate::pipeline_cache::invalidate_pipeline_cache_with_guard(
            &self.pipeline_cache_save_lock,
            &self.pipeline_cache_skip_flush,
            self.pipeline_cache_path.as_deref(),
        )
    }

    /// 将当前驱动 `VkPipelineCache` 数据以原子写盘方式持久化到磁盘。
    ///
    /// 返回 `Ok(true)` 表示实际写盘，`Ok(false)` 表示设备失活、缓存已作废、无有效路径或驱动返回空缓存。
    ///
    /// # Errors
    /// 透传 Vulkan 读取或磁盘写入错误。
    pub fn flush_pipeline_cache(&self) -> Result<bool, GpuError> {
        if self.is_device_lost() || self.is_pipeline_cache_invalidated() {
            return Ok(false);
        }
        let Some(path) = self.pipeline_cache_path.as_deref() else {
            return Ok(false);
        };
        if self.pipeline_cache == vk::PipelineCache::null() || !self.lifetime.is_alive() {
            return Ok(false);
        }
        let _save_guard = self
            .pipeline_cache_save_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if self.pipeline_cache_skip_flush.load(Ordering::Acquire) {
            return Ok(false);
        }
        // SAFETY: 设备存活且 `self.pipeline_cache` 为有效管线缓存句柄。
        let data = unsafe { self.device.get_pipeline_cache_data(self.pipeline_cache) }
            .map_err(GpuError::Vulkan)?;
        if data.is_empty() {
            return Ok(false);
        }
        crate::pipeline_cache::save_pipeline_cache_blob(path, &self.pipeline_cache_key, &data)
            .map_err(|err| GpuError::Allocation(format!("failed to persist pipeline cache: {err}")))
    }

    /// 开启一次启动期合并上传批次，将多项初始化资源上传录制进同一命令缓冲区并单次提交。
    ///
    /// # Errors
    /// 透传一次性命令缓冲区分配与开始录制错误。
    pub fn begin_startup_upload_batch(&self) -> Result<StartupUploadBatch<'_>, GpuError> {
        let cmd = self.begin_single_time()?;
        Ok(StartupUploadBatch {
            gpu: self,
            cmd: Some(cmd),
            staging_buffers: Vec::new(),
            recorded_ops: 0,
        })
    }

    /// 内部幂等销毁逻辑：确保显式 [`Self::destroy`]、[`Self::destroy_after_device_lost`]
    /// 与 `Arc<Gpu>` 末尾 `Drop` 均只销毁一次。
    fn destroy_inner(&mut self, mode: GpuDestroyMode) {
        let destroyed = &self.destroyed;
        let device_lost = &self.device_lost;
        let pipeline_cache = self.pipeline_cache;
        let pipeline_cache_key = self.pipeline_cache_key;
        let pipeline_cache_path = self.pipeline_cache_path.as_deref();
        let pipeline_cache_save_lock = &self.pipeline_cache_save_lock;
        let pipeline_cache_skip_flush = &self.pipeline_cache_skip_flush;
        let lifetime = &self.lifetime;
        let device = &self.device;
        let frames = &self.frames;
        let timeline_semaphore = self.timeline.semaphore;
        let command_pool = self.command_pool;
        let debug = &mut self.debug;
        let instance = &self.instance;

        execute_gpu_destroy_sequence(
            destroyed,
            device_lost,
            mode,
            || {
                // 在使设备句柄失效前尝试将最新管线缓存原子落盘（已作废或磁盘 I/O 错误时跳过/静默忽略）。
                if let Some(path) = pipeline_cache_path
                    && pipeline_cache != vk::PipelineCache::null()
                    && lifetime.is_alive()
                    && !pipeline_cache_skip_flush.load(Ordering::Acquire)
                {
                    let _save_guard = pipeline_cache_save_lock
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if pipeline_cache_skip_flush.load(Ordering::Acquire) {
                        return;
                    }
                    // SAFETY: 设备存活且 `pipeline_cache` 为有效管线缓存句柄。
                    if let Ok(data) = unsafe { device.get_pipeline_cache_data(pipeline_cache) }
                        && !data.is_empty()
                    {
                        let _ = crate::pipeline_cache::save_pipeline_cache_blob(
                            path,
                            &pipeline_cache_key,
                            &data,
                        );
                    }
                }
            },
            || {
                // 生命周期可能长于 `Gpu` 的对象（如图集）在此之后不得再触碰设备，
                // 因此在销毁设备句柄前先使共享状态失效。
                lifetime.invalidate();
            },
            || {
                // SAFETY: 正常关闭路径中设备仍存活且无其他活跃提交。
                unsafe {
                    let _ = device.device_wait_idle();
                }
            },
            || {
                // SAFETY: 本方法至多执行一次，且在此前无其他存活引用或外部提交正在使用设备。
                unsafe {
                    if pipeline_cache != vk::PipelineCache::null() {
                        device.destroy_pipeline_cache(pipeline_cache, None);
                    }
                    for f in frames {
                        device.destroy_fence(f.in_flight, None);
                    }
                    device.destroy_semaphore(timeline_semaphore, None);
                    device.destroy_command_pool(command_pool, None);
                    device.destroy_device(None);
                    if let Some((utils, messenger)) = debug.take() {
                        utils.destroy_debug_utils_messenger(messenger, None);
                    }
                    instance.destroy_instance(None);
                }
            },
        );
    }

    /// 标记当前设备已进入 `VK_ERROR_DEVICE_LOST` 失活态。
    ///
    /// 标记后，所有同步等待（`wait_idle`、`wait_graphics_queue_idle`、`wait_for_fences`）
    /// 与管线缓存落盘（`flush_pipeline_cache`）均立即短路跳过，且后续销毁或 `Drop`
    /// 将按失活销毁契约执行，防止驱动对失活 `VkDevice` 触发同步阻塞。
    pub fn mark_device_lost(&self) {
        self.device_lost.store(true, Ordering::Release);
    }

    /// 返回当前设备是否已被标记为 `VK_ERROR_DEVICE_LOST` 失活态。
    #[must_use]
    pub fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::Acquire)
    }

    /// 在检测到不可安全销毁的设备丢失（如 `RTSSVkLayer64.dll` 注入态触发 `VK_ERROR_DEVICE_LOST`）后，
    /// 放弃对失活 Vulkan 设备与表面句柄的显式销毁，防止 `vkDestroySurfaceKHR`/`vkDestroyDevice`
    /// 经由驱动层在 `NtGdiDdDDIDestroyAllocation2` 陷入不可中断内核态死锁。
    ///
    /// 调用后会将 `destroyed` 与 `device_lost` 标记均置为 `true` 并失效 `lifetime`，
    /// 后续 `Drop` 将跳过全部 Vulkan 销毁调用，交由操作系统在进程退出时统一回收句柄。
    pub fn abandon_after_device_lost(&self) {
        self.device_lost.store(true, Ordering::Release);
        self.destroyed.store(true, Ordering::Release);
        self.lifetime.invalidate();
    }

    /// 返回当前设备是否已被标记为已销毁或放弃释放。
    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        self.destroyed.load(Ordering::Acquire)
    }

    /// 销毁全部设备资源（正常关闭路径）。可安全显式调用；若经 `Arc<Gpu>` 共享，则在最后引用释放时自动触发。
    pub fn destroy(mut self) {
        self.destroy_inner(GpuDestroyMode::Normal);
    }

    /// 在非 RTSS `VK_ERROR_DEVICE_LOST` 恢复路径下执行免等待失活销毁。
    ///
    /// 与正常关闭 [`Self::destroy`] 不同，本接口严格跳过 `flush_pipeline_cache()` 与
    /// `device_wait_idle()`，直接失效 `lifetime` 并释放底层 Vulkan 句柄，避免对失活
    /// `VkDevice` 触发驱动同步阻塞。
    pub fn destroy_after_device_lost(mut self) {
        self.destroy_inner(GpuDestroyMode::AfterDeviceLost);
    }
}

/// `Gpu` 设备销毁模式：区分正常关闭与非 RTSS `DeviceLost` 后的失活销毁路径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuDestroyMode {
    /// 正常关闭：执行 `flush_pipeline_cache()`、`device_wait_idle()` 与全量 Vulkan 资源销毁。
    Normal,
    /// 失活销毁：严格跳过 `flush_pipeline_cache()` 与 `device_wait_idle()`，直接释放 Vulkan 句柄。
    AfterDeviceLost,
}

/// 统一驱动 `Gpu` 销毁步骤的幂等状态机（供 `Gpu::destroy_inner` 与单元测试共用）。
fn execute_gpu_destroy_sequence(
    destroyed: &std::sync::atomic::AtomicBool,
    device_lost: &std::sync::atomic::AtomicBool,
    mode: GpuDestroyMode,
    flush_pipeline_cache: impl FnOnce(),
    invalidate_lifetime: impl FnOnce(),
    device_wait_idle: impl FnOnce(),
    destroy_handles: impl FnOnce(),
) -> bool {
    if mode == GpuDestroyMode::AfterDeviceLost {
        device_lost.store(true, Ordering::Release);
    }
    if destroyed.swap(true, Ordering::AcqRel) {
        return false;
    }
    let skip_sync_and_cache =
        mode == GpuDestroyMode::AfterDeviceLost || device_lost.load(Ordering::Acquire);
    if !skip_sync_and_cache {
        flush_pipeline_cache();
    }
    invalidate_lifetime();
    if !skip_sync_and_cache {
        device_wait_idle();
    }
    destroy_handles();
    true
}

/// Windows 上 RTSS Vulkan 隐式层（`RTSSVkLayer64.json`）声明的官方禁用环境变量名。
#[cfg(any(windows, test))]
pub const RTSS_LAYER_DISABLE_ENV_VAR: &str = "DISABLE_RTSS_LAYER";

/// Windows 上在加载 `vulkan-1.dll` 前默认写入 `DISABLE_RTSS_LAYER=1`（仅当外部未显式配置时），
/// 令 Khronos Vulkan Loader 跳过 `RTSSVkLayer64.dll` 隐式层加载，避免设备丢失销毁或重建时在
/// NVIDIA 驱动内核态（`NtGdiDdDDIDestroyAllocation2`）发生不可中断死锁。
///
/// 若调用方或用户已显式设置 `DISABLE_RTSS_LAYER`（例如 `0` 用于主动联调），则严格尊重外部配置。
#[cfg(windows)]
fn disable_rtss_vulkan_layer_by_default() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetEnvironmentVariableW(lp_name: *const u16, lp_buffer: *mut u16, n_size: u32) -> u32;
        fn SetEnvironmentVariableW(lp_name: *const u16, lp_value: *const u16) -> i32;
    }

    const NAME_UTF16: &[u16] = &[
        b'D' as u16,
        b'I' as u16,
        b'S' as u16,
        b'A' as u16,
        b'B' as u16,
        b'L' as u16,
        b'E' as u16,
        b'_' as u16,
        b'R' as u16,
        b'T' as u16,
        b'S' as u16,
        b'S' as u16,
        b'_' as u16,
        b'L' as u16,
        b'A' as u16,
        b'Y' as u16,
        b'E' as u16,
        b'R' as u16,
        0,
    ];
    const VALUE_ONE_UTF16: &[u16] = &[b'1' as u16, 0];

    // SAFETY: `NAME_UTF16` 与 `VALUE_ONE_UTF16` 均为静态 NUL 结尾 UTF-16 字符串；
    // Win32 `GetEnvironmentVariableW`/`SetEnvironmentVariableW` 由进程 PEB 锁保护，线程安全。
    unsafe {
        let existing_len = GetEnvironmentVariableW(NAME_UTF16.as_ptr(), core::ptr::null_mut(), 0);
        if existing_len == 0 {
            let _ = SetEnvironmentVariableW(NAME_UTF16.as_ptr(), VALUE_ONE_UTF16.as_ptr());
        }
    }
}

/// 非 Windows 平台不存在 `RTSSVkLayer64.dll` 隐式层，无需设置禁用环境变量。
#[cfg(not(windows))]
fn disable_rtss_vulkan_layer_by_default() {}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.destroy_inner(GpuDestroyMode::Normal);
    }
}

fn debug_messenger_info<'a>() -> vk::DebugUtilsMessengerCreateInfoEXT<'a> {
    vk::DebugUtilsMessengerCreateInfoEXT::default()
        .message_severity(
            vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
        )
        .message_type(
            vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
        )
        .pfn_user_callback(Some(vulkan_debug_callback))
}

unsafe extern "system" fn vulkan_debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    kind: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user: *mut core::ffi::c_void,
) -> vk::Bool32 {
    if data.is_null() {
        return vk::FALSE;
    }
    // SAFETY: 驱动保证指针在回调期间有效。
    let data = unsafe { &*data };
    let message = data
        .message_as_c_str()
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_default();
    // 校验层输出绝不能被未配置的日志器吞掉；同时统计计数以供 CI 门禁断言。
    if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        crate::debug::VALIDATION.record("ERROR", &message);
    } else if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
        crate::debug::VALIDATION.record("WARNING", &message);
    }
    match severity {
        vk::DebugUtilsMessageSeverityFlagsEXT::ERROR => {
            eprintln!("[vulkan-error:{kind:?}] {message}")
        }
        vk::DebugUtilsMessageSeverityFlagsEXT::WARNING => {
            eprintln!("[vulkan-warning:{kind:?}] {message}")
        }
        _ => eprintln!("[vulkan-info:{kind:?}] {message}"),
    }
    vk::FALSE
}

/// 串行化 GPU 测试。
///
/// 多个 `VkInstance` 并发创建设备容易触发开发者机器上的第三方覆盖层（如 RTSS）崩溃，
/// 因此集成测试通过此锁串行执行。
pub fn gpu_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 统一无头 Vulkan 设备工厂（无 `VK_KHR_surface` / `VK_KHR_swapchain` 依赖）。
///
/// 根据 `UNBOUND_TEST_GPU`（`auto` / `hardware` / `cpu`）选择物理设备，并在日志中打印实际
/// 选中的设备名称与类型，供 `OffscreenTestHarness`、自举展台离屏工具与测试套件共同复用。
///
/// # Errors
/// 当 `UNBOUND_TEST_GPU` 非法、加载器缺失或找不到符合路由策略的设备时返回 [`GpuError`]。
pub fn create_headless_gpu(pool_capacity: u64, ring_capacity: u64) -> Result<Gpu, GpuError> {
    let mode = TestGpuMode::from_env()?;
    let validation = std::env::var("UNBOUND_VALIDATION").is_ok();
    let gpu = Gpu::new(GpuConfig {
        validation,
        pool_capacity,
        ring_capacity,
        test_gpu_mode: mode,
        ..Default::default()
    })?;
    let (major, minor, patch) = gpu.api_version();
    eprintln!(
        "[unbound-gpu] headless Vulkan device: {} (type={:?}, api={}.{}.{}, mode={:?})",
        gpu.device_name(),
        gpu.device_type(),
        major,
        minor,
        patch,
        mode
    );
    Ok(gpu)
}

/// 尝试创建无头测试 Vulkan 设备；不可用时按 `UNBOUND_L3_REQUIRED` 决定跳过或失败。
///
/// - `UNBOUND_L3_REQUIRED=1` 时若无可用设备（或 `UNBOUND_TEST_GPU=hardware` 找不到物理 GPU），直接 panic 阻断假绿；
/// - 未设置 `UNBOUND_L3_REQUIRED` 时打印安装引导并返回 `None` 以显式跳过本地测试。
#[must_use]
pub fn try_headless_gpu(pool_capacity: u64, ring_capacity: u64) -> Option<Gpu> {
    match create_headless_gpu(pool_capacity, ring_capacity) {
        Ok(gpu) => Some(gpu),
        Err(err) => {
            if is_l3_required_from_env() {
                panic!(
                    "UNBOUND_L3_REQUIRED=1 is set, but headless Vulkan device initialization failed: {err}"
                );
            }
            eprintln!(
                "[unbound-gpu] skipping GPU/L3 test: {err}
[unbound-gpu] hint: install a Vulkan 1.3 GPU driver or Mesa Lavapipe (e.g. `sudo apt-get install mesa-vulkan-drivers`) and retry."
            );
            None
        }
    }
}

/// 测试辅助函数：创建默认容量（8 MiB 池 / 1 MiB 环）的无头 Vulkan 设备。
///
/// 复用 [`try_headless_gpu`]，支持 `UNBOUND_TEST_GPU` 与 `UNBOUND_L3_REQUIRED=1`。
#[must_use]
pub fn test_device() -> Option<Gpu> {
    try_headless_gpu(8 << 20, 1 << 20)
}

/// 持有 `Gpu::single_time_lock` 的一次性命令缓冲区 RAII 守卫。
///
/// 锁顺序固定为 `single_time_lock -> graphics_queue_lock`，确保多窗口/多线程场景下
/// `VkCommandPool` 的分配、录制、提交与释放全程满足 Vulkan 外部同步契约且无死锁风险。
#[allow(missing_debug_implementations)]
pub struct SingleTimeCommand<'a> {
    gpu: &'a Gpu,
    cmd: vk::CommandBuffer,
    _pool_guard: std::sync::MutexGuard<'a, ()>,
    finished: bool,
}

impl<'a> SingleTimeCommand<'a> {
    /// 获取底层 `vk::CommandBuffer` 句柄。
    #[must_use]
    pub const fn raw(&self) -> vk::CommandBuffer {
        self.cmd
    }

    /// 结束录制、在图形队列互斥锁下提交并等待空闲，随后在仍持有命令池锁时释放命令缓冲区。
    ///
    /// # Errors
    /// 透传 Vulkan 结束录制或队列提交等待错误。
    pub fn finish(mut self) -> Result<(), GpuError> {
        self.finished = true;
        // SAFETY: `self._pool_guard` 仍独占 `self.gpu.command_pool`，`self.cmd` 由本守卫独占。
        unsafe {
            let end_res = self.gpu.device.end_command_buffer(self.cmd);
            let cmds = [self.cmd];
            let submit_result = match end_res {
                Ok(()) => {
                    let submit = vk::SubmitInfo::default().command_buffers(&cmds);
                    let _queue_guard = self.gpu.lock_graphics_queue();
                    crate::breadcrumb::GpuPhaseBreadcrumb::record(
                        crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
                    );
                    let res = self
                        .gpu
                        .device
                        .queue_submit(self.gpu.graphics_queue, &[submit], vk::Fence::null())
                        .and_then(|()| self.gpu.device.queue_wait_idle(self.gpu.graphics_queue));
                    if res.is_ok() {
                        crate::breadcrumb::GpuPhaseBreadcrumb::record(
                            crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
                        );
                    }
                    res
                }
                Err(err) => Err(err),
            };
            self.gpu
                .device
                .free_command_buffers(self.gpu.command_pool, &cmds);
            submit_result?;
            Ok(())
        }
    }

    /// 结束录制并以等待外部信号量方式提交并等待队列空闲，随后释放命令缓冲区。
    ///
    /// # Errors
    /// 透传 Vulkan 结束录制或队列提交等待错误。
    pub fn finish_with_wait_semaphore(
        mut self,
        wait_semaphore: vk::Semaphore,
        wait_stage: vk::PipelineStageFlags,
    ) -> Result<(), GpuError> {
        self.finished = true;
        // SAFETY: `self._pool_guard` 仍独占 `self.gpu.command_pool`，`self.cmd` 由本守卫独占。
        unsafe {
            let end_res = self.gpu.device.end_command_buffer(self.cmd);
            let cmds = [self.cmd];
            let wait_sems = [wait_semaphore];
            let wait_stages = [wait_stage];
            let submit_result = match end_res {
                Ok(()) => {
                    let submit = vk::SubmitInfo::default()
                        .command_buffers(&cmds)
                        .wait_semaphores(&wait_sems)
                        .wait_dst_stage_mask(&wait_stages);
                    let _queue_guard = self.gpu.lock_graphics_queue();
                    crate::breadcrumb::GpuPhaseBreadcrumb::record(
                        crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
                    );
                    let res = self
                        .gpu
                        .device
                        .queue_submit(self.gpu.graphics_queue, &[submit], vk::Fence::null())
                        .and_then(|()| self.gpu.device.queue_wait_idle(self.gpu.graphics_queue));
                    if res.is_ok() {
                        crate::breadcrumb::GpuPhaseBreadcrumb::record(
                            crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
                        );
                    }
                    res
                }
                Err(err) => Err(err),
            };
            self.gpu
                .device
                .free_command_buffers(self.gpu.command_pool, &cmds);
            submit_result?;
            Ok(())
        }
    }

    /// 结束录制并通过 `VK_KHR_win32_keyed_mutex` 链入 KeyedMutex 获取/释放信息后提交并等待空闲。
    ///
    /// # Errors
    /// 设备未启用 `VK_KHR_win32_keyed_mutex` 时返回 [`GpuError::UnsupportedFeatures`]；
    /// 否则透传 Vulkan 结束录制或队列提交等待错误。
    #[cfg(windows)]
    pub fn finish_with_keyed_mutex(
        mut self,
        memory: vk::DeviceMemory,
        acquire_key: u64,
        release_key: u64,
        timeout_ms: u32,
    ) -> Result<(), GpuError> {
        self.finished = true;
        // SAFETY: `self._pool_guard` 仍独占 `self.gpu.command_pool`，`self.cmd` 由本守卫独占。
        unsafe {
            let cmds = [self.cmd];
            if !self.gpu.features.win32_keyed_mutex {
                let _ = self.gpu.device.end_command_buffer(self.cmd);
                self.gpu
                    .device
                    .free_command_buffers(self.gpu.command_pool, &cmds);
                return Err(GpuError::UnsupportedFeatures(vec![
                    "VK_KHR_win32_keyed_mutex",
                ]));
            }
            let end_res = self.gpu.device.end_command_buffer(self.cmd);
            let syncs = [memory];
            let acquire_keys = [acquire_key];
            let release_keys = [release_key];
            let timeouts = [timeout_ms];
            let mut keyed_mutex_info = vk::Win32KeyedMutexAcquireReleaseInfoKHR::default()
                .acquire_syncs(&syncs)
                .acquire_keys(&acquire_keys)
                .acquire_timeouts(&timeouts)
                .release_syncs(&syncs)
                .release_keys(&release_keys);
            let submit_result = match end_res {
                Ok(()) => {
                    let submit = vk::SubmitInfo::default()
                        .command_buffers(&cmds)
                        .push_next(&mut keyed_mutex_info);
                    let _queue_guard = self.gpu.lock_graphics_queue();
                    crate::breadcrumb::GpuPhaseBreadcrumb::record(
                        crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
                    );
                    let res = self
                        .gpu
                        .device
                        .queue_submit(self.gpu.graphics_queue, &[submit], vk::Fence::null())
                        .and_then(|()| self.gpu.device.queue_wait_idle(self.gpu.graphics_queue));
                    if res.is_ok() {
                        crate::breadcrumb::GpuPhaseBreadcrumb::record(
                            crate::breadcrumb::GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
                        );
                    }
                    res
                }
                Err(err) => Err(err),
            };
            self.gpu
                .device
                .free_command_buffers(self.gpu.command_pool, &cmds);
            submit_result?;
            Ok(())
        }
    }
}

impl core::ops::Deref for SingleTimeCommand<'_> {
    type Target = vk::CommandBuffer;

    fn deref(&self) -> &Self::Target {
        &self.cmd
    }
}

impl Drop for SingleTimeCommand<'_> {
    fn drop(&mut self) {
        if !self.finished {
            // SAFETY: 提前退出时仍持有 `_pool_guard`，安全释放未提交的命令缓冲区。
            unsafe {
                self.gpu
                    .device
                    .free_command_buffers(self.gpu.command_pool, &[self.cmd]);
            }
        }
    }
}

/// 启动期初始化资源合并上传批次。
///
/// 将占位纹理清白、图集首页布局转换与初始字形/图标拷贝合并录制到同一条命令缓冲区中，
/// 结束时仅执行单次队列提交，彻底消灭多次中间 `queue_wait_idle` 同步停顿。
#[allow(missing_debug_implementations)]
pub struct StartupUploadBatch<'a> {
    gpu: &'a Gpu,
    cmd: Option<SingleTimeCommand<'a>>,
    staging_buffers: Vec<Buffer>,
    recorded_ops: usize,
}

impl<'a> StartupUploadBatch<'a> {
    /// 获取当前批次共享的底层命令缓冲区句柄。
    #[must_use]
    pub fn cmd(&self) -> vk::CommandBuffer {
        self.cmd
            .as_ref()
            .map_or(vk::CommandBuffer::null(), SingleTimeCommand::raw)
    }

    /// 托管本次批次中使用的临时暂存缓冲区，待单次提交完成后自动销毁。
    pub fn track_staging(&mut self, buffer: Buffer) {
        self.staging_buffers.push(buffer);
    }

    /// 批量托管多个临时暂存缓冲区。
    pub fn track_stagings(&mut self, buffers: Vec<Buffer>) {
        self.staging_buffers.extend(buffers);
    }

    /// 递增本批次已录制的初始化操作计数。
    pub fn mark_recorded(&mut self) {
        self.recorded_ops += 1;
    }

    /// 返回本批次已录制的初始化操作数量。
    #[must_use]
    pub const fn recorded_ops(&self) -> usize {
        self.recorded_ops
    }

    /// 提交整批初始化上传命令并回收所有托管的临时暂存缓冲区。
    ///
    /// 若本批次未录制任何操作，则直接释放空命令缓冲区且不触发队列提交或等待。
    ///
    /// # Errors
    /// 透传 Vulkan 队列提交或等待错误。
    pub fn finish(mut self) -> Result<usize, GpuError> {
        let ops = self.recorded_ops;
        let submit_res = if let Some(cmd) = self.cmd.take() {
            if ops > 0 {
                cmd.finish()
            } else {
                drop(cmd);
                Ok(())
            }
        } else {
            Ok(())
        };
        for buf in self.staging_buffers.drain(..) {
            // SAFETY: 单次提交已完成或未提交，临时暂存缓冲不再被 GPU 引用。
            unsafe {
                self.gpu.destroy_buffer(&buf);
            }
        }
        submit_res?;
        Ok(ops)
    }
}

impl Drop for StartupUploadBatch<'_> {
    fn drop(&mut self) {
        // 先释放未提交的命令缓冲区，再回收未提交的暂存缓冲区。
        let _ = self.cmd.take();
        for buf in self.staging_buffers.drain(..) {
            // SAFETY: 命令缓冲区未提交，暂存缓冲未被 GPU 引用。
            unsafe {
                self.gpu.destroy_buffer(&buf);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surface_maintenance_dependency_chain_is_complete() {
        let mut extensions = vec!["VK_KHR_surface".to_string()];
        resolve_instance_extension_dependencies(
            &mut extensions,
            &["VK_EXT_swapchain_maintenance1".to_string()],
        );
        assert!(
            extensions
                .iter()
                .any(|e| e == "VK_KHR_get_surface_capabilities2")
        );
        assert!(
            extensions
                .iter()
                .any(|e| e == "VK_EXT_surface_maintenance1")
        );

        // 第二次解析不得产生重复项。
        let before = extensions.len();
        resolve_instance_extension_dependencies(
            &mut extensions,
            &["VK_EXT_swapchain_maintenance1".to_string()],
        );
        assert_eq!(extensions.len(), before);

        // 没有任何 surface 相关请求时，实例扩展列表保持为空。
        let mut plain = Vec::new();
        resolve_instance_extension_dependencies(&mut plain, &[]);
        assert!(plain.is_empty());
    }

    /// `VUID-vkCreateDevice-ppEnabledExtensionNames-01387`：启用
    /// `VK_KHR_swapchain` 的设备要求实例已启用 `VK_KHR_surface`。
    /// 窗口运行器曾完全忘记请求实例扩展，使缺失的依赖先变成校验错误，
    /// 进而导致 `vkCreateWin32SurfaceKHR` 无法解析。
    #[test]
    fn the_swapchain_brings_its_instance_extensions() {
        let device = vec!["VK_KHR_swapchain".to_string()];

        let mut bare = Vec::new();
        resolve_instance_extension_dependencies(&mut bare, &device);
        assert_eq!(bare, vec!["VK_KHR_surface".to_string()]);

        // 调用方若只提供了平台扩展而漏掉根扩展，根扩展应被恰好补入一次。
        let mut platform_only = vec!["VK_KHR_win32_surface".to_string()];
        resolve_instance_extension_dependencies(&mut platform_only, &device);
        assert_eq!(
            platform_only,
            vec![
                "VK_KHR_surface".to_string(),
                "VK_KHR_win32_surface".to_string()
            ]
        );

        // 已完整派生的列表保持原样。
        let mut complete = vec![
            "VK_KHR_surface".to_string(),
            "VK_KHR_win32_surface".to_string(),
        ];
        resolve_instance_extension_dependencies(&mut complete, &device);
        assert_eq!(complete.len(), 2);
    }

    #[test]
    fn a_surface_query_extension_pulls_in_its_dependencies() {
        let mut extensions = vec!["VK_EXT_surface_maintenance1".to_string()];
        resolve_instance_extension_dependencies(&mut extensions, &[]);
        assert_eq!(extensions[0], "VK_KHR_surface");
        assert!(
            extensions
                .iter()
                .any(|e| e == "VK_KHR_get_surface_capabilities2")
        );
    }

    /// 回归测试：Windows 10 旧版加载器/驱动不支持 `VK_EXT_surface_maintenance1` 时，
    /// 实例与设备扩展过滤器必须安全降级跳过可选扩展，绝不让 `vkCreateInstance` 或
    /// `vkCreateDevice` 触发 `ERROR_EXTENSION_NOT_PRESENT`。
    #[test]
    fn win10_older_driver_gracefully_skips_missing_optional_extensions() {
        let mut desired_inst = vec![
            "VK_KHR_surface".to_string(),
            "VK_KHR_win32_surface".to_string(),
        ];
        let requested_dev = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_wait".to_string(),
        ];
        resolve_instance_extension_dependencies(&mut desired_inst, &requested_dev);

        // 模拟 Win10 旧加载器：仅提供基础 surface 扩展，不提供 VK_EXT_surface_maintenance1。
        let available_inst = vec![
            "VK_KHR_surface".to_string(),
            "VK_KHR_win32_surface".to_string(),
            "VK_KHR_get_surface_capabilities2".to_string(),
        ];
        let inst_res = filter_instance_extensions(&desired_inst, &available_inst);
        assert!(inst_res.missing_required.is_empty());
        assert!(
            !inst_res
                .enabled
                .iter()
                .any(|e| e == "VK_EXT_surface_maintenance1")
        );
        assert!(
            inst_res
                .skipped
                .iter()
                .any(|e| e == "VK_EXT_surface_maintenance1")
        );

        // 即使物理设备列表包含 VK_EXT_swapchain_maintenance1，由于实例未启用
        // VK_EXT_surface_maintenance1，设备层也必须自动跳过它；同时若缺少 VK_KHR_present_id，
        // VK_KHR_present_wait 也必须自动跳过。
        let available_dev = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_wait".to_string(),
            "VK_KHR_dynamic_rendering".to_string(),
            "VK_KHR_synchronization2".to_string(),
        ];
        let dev_res = resolve_device_extensions(
            &requested_dev,
            &available_dev,
            &inst_res.enabled,
            vk::make_api_version(0, 1, 2, 0),
        );
        assert!(dev_res.missing_required.is_empty());
        assert!(dev_res.enabled.iter().any(|e| e == "VK_KHR_swapchain"));
        assert!(
            dev_res
                .enabled
                .iter()
                .any(|e| e == "VK_KHR_dynamic_rendering")
        );
        assert!(
            dev_res
                .enabled
                .iter()
                .any(|e| e == "VK_KHR_synchronization2")
        );
        assert!(
            !dev_res
                .enabled
                .iter()
                .any(|e| e == "VK_EXT_swapchain_maintenance1")
        );
        assert!(!dev_res.enabled.iter().any(|e| e == "VK_KHR_present_wait"));
        assert!(!dev_res.enabled.iter().any(|e| e == "VK_KHR_present_id"));
    }

    #[test]
    fn diagnostic_report_includes_context_and_troubleshooting_hints() {
        let err = GpuError::Vulkan(vk::Result::ERROR_EXTENSION_NOT_PRESENT);
        let report = err.diagnostic_report();
        assert!(report.contains("ERROR_EXTENSION_NOT_PRESENT"));
        assert!(report.contains("Troubleshooting"));
    }

    #[test]
    fn required_feature_list_is_stable() {
        let none = GpuFeatures::default().missing_required();
        assert_eq!(none.len(), 9);
        assert!(none.contains(&"shaderDemoteToHelperInvocation"));
        let all = GpuFeatures {
            buffer_device_address: true,
            descriptor_indexing: true,
            dynamic_rendering: true,
            synchronization2: true,
            timeline_semaphore: true,
            multi_draw_indirect: true,
            draw_indirect_first_instance: true,
            draw_indirect_count: true,
            shader_demote_to_helper_invocation: true,
            ..Default::default()
        };
        assert!(all.missing_required().is_empty());
    }

    #[test]
    fn device_creation_reports_features() {
        let _guard = gpu_test_guard();
        let Some(gpu) = test_device() else {
            return;
        };
        assert!(gpu.features.buffer_device_address);
        assert!(gpu.features.dynamic_rendering);
        assert!(gpu.features.synchronization2);
        assert!(gpu.features.timeline_semaphore);
        assert!(
            gpu.features.shader_demote_to_helper_invocation,
            "the fragment shaders use OpDemoteToHelperInvocation"
        );
        assert!(gpu.frames_in_flight() >= 2);
        println!(
            "device={} api={:?} rebar={} dedicated_transfer={}",
            gpu.device_name(),
            gpu.api_version(),
            gpu.features.rebar,
            gpu.families.dedicated_transfer
        );
        gpu.destroy();
    }

    #[test]
    fn buffer_device_address_is_64_byte_aligned() {
        let _guard = gpu_test_guard();
        let Some(gpu) = test_device() else {
            return;
        };
        let buf = gpu
            .create_buffer(
                4096,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::DeviceLocal,
                "test-bda",
            )
            .expect("buffer");
        assert_ne!(buf.address, 0);
        assert_eq!(buf.address % 64, 0, "BDA must be 64B aligned");
        // SAFETY: 无其他代码引用该缓冲区。
        unsafe { gpu.destroy_buffer(&buf) };
        gpu.destroy();
    }

    #[test]
    fn staging_upload_round_trips() {
        let _guard = gpu_test_guard();
        let Some(gpu) = test_device() else {
            return;
        };
        let payload: Vec<u8> = (0..1024u32).map(|i| (i % 251) as u8).collect();
        let dst = gpu
            .create_buffer(
                payload.len() as u64,
                vk::BufferUsageFlags::TRANSFER_DST
                    | vk::BufferUsageFlags::TRANSFER_SRC
                    | vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryKind::DeviceLocal,
                "round-trip",
            )
            .expect("dst");
        gpu.upload_buffer(&dst, 0, &payload).expect("upload");

        // 通过宿主可见暂存缓冲区回读数据。
        let readback = gpu
            .create_buffer(
                payload.len() as u64,
                vk::BufferUsageFlags::TRANSFER_DST,
                MemoryKind::HostVisible,
                "readback",
            )
            .expect("readback");
        // SAFETY: 独占所有权且上传后队列已空闲。
        unsafe {
            let cmd = gpu.begin_single_time().unwrap();
            gpu.device.cmd_copy_buffer(
                *cmd,
                dst.raw,
                readback.raw,
                &[vk::BufferCopy::default().size(payload.len() as u64)],
            );
            gpu.end_single_time(cmd).unwrap();
            let bytes = core::slice::from_raw_parts(readback.mapped, payload.len());
            assert_eq!(bytes, payload.as_slice());
            gpu.destroy_buffer(&readback);
            gpu.destroy_buffer(&dst);
        }
        gpu.destroy();
    }

    #[test]
    fn timeline_reaches_signalled_value() {
        let _guard = gpu_test_guard();
        let Some(gpu) = test_device() else {
            return;
        };
        // SAFETY: 在图形队列上通过空提交触发信号量。
        unsafe {
            let value = gpu.timeline.next();
            let semaphores = [gpu.timeline.semaphore];
            let values = [value];
            let mut timeline_info =
                vk::TimelineSemaphoreSubmitInfo::default().signal_semaphore_values(&values);
            let submit = vk::SubmitInfo::default()
                .signal_semaphores(&semaphores)
                .push_next(&mut timeline_info);
            gpu.device
                .queue_submit(gpu.graphics_queue, &[submit], vk::Fence::null())
                .unwrap();
            gpu.wait_timeline(value).unwrap();
            assert!(gpu.timeline.value() >= value);
        }
        gpu.destroy();
    }

    /// 模拟 NVIDIA 独显报告的内存布局：两个纯显存类型、一块系统内存，以及末尾的
    /// 宿主可见显存窗口（Resizable BAR）。
    fn discrete_memory_types() -> Vec<vk::MemoryType> {
        use vk::MemoryPropertyFlags as Flags;
        let ty = |heap_index, property_flags| vk::MemoryType {
            heap_index,
            property_flags,
        };
        vec![
            ty(1, Flags::empty()),
            ty(0, Flags::DEVICE_LOCAL),
            ty(0, Flags::DEVICE_LOCAL),
            ty(1, Flags::HOST_VISIBLE | Flags::HOST_COHERENT),
            ty(
                1,
                Flags::HOST_VISIBLE | Flags::HOST_COHERENT | Flags::HOST_CACHED,
            ),
            ty(
                2,
                Flags::DEVICE_LOCAL | Flags::HOST_VISIBLE | Flags::HOST_COHERENT,
            ),
        ]
    }

    #[test]
    fn device_local_memory_stays_out_of_the_cpu_visible_window() {
        let types = discrete_memory_types();
        // 类型 1 为纯显存；类型 5 虽也是显存但受限于狭小的 CPU 映射窗口，
        // 不可用于存放持久化池、排序键或图集图像。
        assert_eq!(
            choose_memory_type(&types, u32::MAX, MemoryKind::DeviceLocal),
            Some(1)
        );
        // 当资源掩码仅允许该窗口类型时仍正常选用。
        assert_eq!(
            choose_memory_type(&types, 1 << 5, MemoryKind::DeviceLocal),
            Some(5)
        );
    }

    #[test]
    fn host_visible_device_local_memory_prefers_the_window() {
        let types = discrete_memory_types();
        assert_eq!(
            choose_memory_type(&types, u32::MAX, MemoryKind::HostVisibleDeviceLocal),
            Some(5)
        );
    }

    #[test]
    fn host_visible_memory_stays_in_system_ram() {
        let types = discrete_memory_types();
        assert_eq!(
            choose_memory_type(&types, u32::MAX, MemoryKind::HostVisible),
            Some(3)
        );
    }

    /// 回归测试：过去将结束偏移误填为 `size`，导致 4 MiB 环的第二帧从 `2 MiB` 起
    /// 刷写 `2 MiB + 64 B` 而被校验层拒绝（`VUID-...-00685`）。
    #[test]
    fn mapped_memory_flush_range_never_exceeds_allocation_bounds() {
        let allocation = 4_194_304;
        let atom = 64;
        for len in [64, 128, 4096] {
            let (offset, size) =
                align_mapped_range(2_097_152, len, atom, allocation).expect("a flushable range");
            assert_eq!(offset % atom, 0, "offset must be atom aligned");
            assert_eq!(size % atom, 0, "a rounded size must be atom aligned");
            assert!(
                offset + size <= allocation,
                "flush {offset}+{size} must stay inside {allocation}"
            );
            assert!(offset + size >= 2_097_152 + len, "the tail must be flushed");
        }
        // 未对齐的起始偏移向下取整，同时不丢失请求尾部。
        let (offset, size) = align_mapped_range(100, 10, 64, 1024).expect("a flushable range");
        assert_eq!(offset, 64);
        assert!(offset + size >= 110);
        // 恰好结束于分配末尾的范围允许长度不按原子粒度对齐。
        let (offset, size) = align_mapped_range(1000, 24, 64, 1024).expect("a flushable range");
        assert_eq!(offset, 960);
        assert_eq!(offset + size, 1024);
        // 退化空范围直接忽略，避免生成非法刷写范围。
        assert_eq!(align_mapped_range(0, 0, atom, allocation), None);
        assert_eq!(align_mapped_range(allocation, 16, atom, allocation), None);
    }

    #[test]
    fn a_device_without_vram_still_gets_device_local_memory() {
        // 集成显卡仅报告单一同时具备设备本地与宿主可见的内存类型，必须允许选用。
        let types = vec![vk::MemoryType {
            heap_index: 0,
            property_flags: vk::MemoryPropertyFlags::DEVICE_LOCAL
                | vk::MemoryPropertyFlags::HOST_VISIBLE
                | vk::MemoryPropertyFlags::HOST_COHERENT,
        }];
        assert_eq!(
            choose_memory_type(&types, u32::MAX, MemoryKind::DeviceLocal),
            Some(0)
        );
    }

    #[test]
    fn the_real_device_keeps_device_local_out_of_the_cpu_visible_window() {
        let _guard = gpu_test_guard();
        let Some(gpu) = test_device() else {
            return;
        };
        let types = gpu.memory_types();
        let index = gpu
            .memory_type_index_for_bits(u32::MAX, MemoryKind::DeviceLocal)
            .expect("a device always offers device-local memory");
        let chosen = types[index as usize].property_flags;
        let plain_exists = types.iter().any(|ty| {
            ty.property_flags
                .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                && !ty
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::HOST_VISIBLE)
        });
        assert!(
            !plain_exists || !chosen.contains(vk::MemoryPropertyFlags::HOST_VISIBLE),
            "device-local memory landed in the CPU-visible VRAM window (type {index}) \
             while a plain VRAM type exists"
        );
        gpu.destroy();
    }
    #[test]
    fn test_gpu_mode_parses_all_variants_and_rejects_unknown() {
        assert_eq!(TestGpuMode::parse("").unwrap(), TestGpuMode::Auto);
        assert_eq!(TestGpuMode::parse("auto").unwrap(), TestGpuMode::Auto);
        assert_eq!(
            TestGpuMode::parse("HARDWARE").unwrap(),
            TestGpuMode::Hardware
        );
        assert_eq!(TestGpuMode::parse("Cpu").unwrap(), TestGpuMode::Cpu);
        assert!(TestGpuMode::parse("bogus").is_err());
    }

    #[test]
    fn vram_telemetry_clamps_heap_budget_and_reports_availability() {
        let mut props = vk::PhysicalDeviceMemoryProperties {
            memory_heap_count: 2,
            ..Default::default()
        };
        props.memory_heaps[0] = vk::MemoryHeap {
            size: 4 * 1024 * 1024 * 1024,
            flags: vk::MemoryHeapFlags::DEVICE_LOCAL,
        };
        props.memory_heaps[1] = vk::MemoryHeap {
            size: 16 * 1024 * 1024 * 1024,
            flags: vk::MemoryHeapFlags::empty(),
        };

        // 模拟驱动违约上报 `heapBudget > heap.size` 且 `heapUsage > clamped_budget`。
        let budgets = [6 * 1024 * 1024 * 1024, 10 * 1024 * 1024 * 1024];
        let usages = [5 * 1024 * 1024 * 1024, 1024];
        let hw = build_gpu_vram_telemetry_with_device_kind(
            &props,
            Some(&budgets),
            Some(&usages),
            123,
            16_384,
            false,
        );
        assert_eq!(hw.budget_bytes, 4 * 1024 * 1024 * 1024);
        assert_eq!(hw.usage_bytes, 5 * 1024 * 1024 * 1024);
        assert_eq!(hw.remaining_budget_bytes(), 0);
        assert_eq!(hw.availability, VramBudgetAvailability::Available);
        assert!(!hw.is_software_rasterizer);
        assert_eq!(hw.driver_budget_bytes(), Some(4 * 1024 * 1024 * 1024));
        assert_eq!(hw.driver_usage_bytes(), Some(5 * 1024 * 1024 * 1024));

        // 软光栅设备必须显式标记 `SoftwareRasterizer`，不伪装为硬件可用预算。
        let sw = build_gpu_vram_telemetry_with_device_kind(
            &props,
            Some(&budgets),
            Some(&usages),
            123,
            8192,
            true,
        );
        assert!(sw.is_software_rasterizer);
        assert_eq!(sw.availability, VramBudgetAvailability::SoftwareRasterizer);
        assert_eq!(sw.driver_budget_bytes(), None);
        assert_eq!(sw.driver_usage_bytes(), None);

        // 缺少扩展时标记 `ExtensionUnsupported`。
        let no_ext =
            build_gpu_vram_telemetry_with_device_kind(&props, None, None, 4096, 8192, false);
        assert_eq!(
            no_ext.availability,
            VramBudgetAvailability::ExtensionUnsupported
        );
        assert_eq!(no_ext.driver_budget_bytes(), None);
        assert_eq!(no_ext.usage_bytes, 4096);
        assert_eq!(
            no_ext.remaining_budget_bytes(),
            (4 * 1024 * 1024 * 1024) - 4096
        );
    }

    #[test]
    fn wait_graphics_queue_idle_succeeds_on_headless_device() {
        let _guard = gpu_test_guard();
        let Some(gpu) = test_device() else {
            return;
        };
        gpu.wait_graphics_queue_idle();
        gpu.destroy();
    }

    #[test]
    fn physical_device_luid_validates_flag_zero_bytes_and_win32_parts() {
        let raw = [0x78, 0x56, 0x34, 0x12, 0x01, 0x00, 0x00, 0x00];
        let luid = PhysicalDeviceLuid::from_vk_raw(raw, true, 0b1)
            .expect("valid non-zero LUID must parse");
        assert_eq!(luid.as_win32_parts(), (0x1234_5678, 1));
        assert!(luid.matches_win32_luid(0x1234_5678, 1));
        assert!(!luid.matches_win32_luid(0x1234_5678, 2));
        assert_eq!(luid.node_mask, 0b1);
        assert_eq!(luid.as_u64(), 0x0000_0001_1234_5678);

        assert_eq!(PhysicalDeviceLuid::from_vk_raw(raw, false, 1), None);
        assert_eq!(PhysicalDeviceLuid::from_vk_raw([0u8; 8], true, 1), None);
    }

    #[test]
    fn resolve_device_extensions_negotiates_win32_sync_extensions_and_dependencies() {
        assert!(is_optional_device_extension(
            "VK_KHR_external_semaphore_win32"
        ));
        assert!(is_optional_device_extension("VK_KHR_win32_keyed_mutex"));

        let requested = vec![
            "VK_KHR_external_memory_win32".to_string(),
            "VK_KHR_external_semaphore_win32".to_string(),
            "VK_KHR_win32_keyed_mutex".to_string(),
        ];

        // 驱动同时暴露三项扩展时全部启用。
        let full = resolve_device_extensions(&requested, &requested, &[], vk::API_VERSION_1_3);
        assert!(full.missing_required.is_empty());
        assert!(
            full.enabled
                .iter()
                .any(|e| e == "VK_KHR_external_memory_win32")
        );
        assert!(
            full.enabled
                .iter()
                .any(|e| e == "VK_KHR_external_semaphore_win32")
        );
        assert!(full.enabled.iter().any(|e| e == "VK_KHR_win32_keyed_mutex"));

        // 驱动仅暴露 keyed_mutex 但缺失 external_memory_win32 依赖时必须跳过 keyed_mutex。
        let avail_no_mem = vec![
            "VK_KHR_win32_keyed_mutex".to_string(),
            "VK_KHR_external_semaphore_win32".to_string(),
        ];
        let partial =
            resolve_device_extensions(&requested, &avail_no_mem, &[], vk::API_VERSION_1_3);
        assert!(partial.missing_required.is_empty());
        assert!(
            !partial
                .enabled
                .iter()
                .any(|e| e == "VK_KHR_win32_keyed_mutex")
        );
        assert!(
            partial
                .enabled
                .iter()
                .any(|e| e == "VK_KHR_external_semaphore_win32")
        );
        assert!(
            partial
                .skipped
                .iter()
                .any(|s| s.contains("VK_KHR_win32_keyed_mutex")
                    && s.contains("VK_KHR_external_memory_win32"))
        );

        // 驱动完全不支持时全部安全跳过且不报错。
        let none = resolve_device_extensions(&requested, &[], &[], vk::API_VERSION_1_3);
        assert!(none.missing_required.is_empty());
        assert!(none.enabled.is_empty());
        assert_eq!(none.skipped.len(), 3);
    }

    #[test]
    fn win32_external_sync_capabilities_reports_structured_missing_extensions() {
        let none = Win32ExternalSyncCapabilities::default();
        assert!(!none.supports_any_sync());
        assert!(!none.supports_synced_zero_copy());
        let Err(GpuError::UnsupportedFeatures(missing)) =
            none.validate_requirements(true, true, true)
        else {
            panic!("expected UnsupportedFeatures when all Win32 extensions are absent");
        };
        assert_eq!(
            missing,
            vec![
                "VK_KHR_external_memory_win32",
                "VK_KHR_win32_keyed_mutex",
                "VK_KHR_external_semaphore_win32",
            ]
        );

        let keyed_only = Win32ExternalSyncCapabilities {
            external_memory_win32: true,
            external_semaphore_win32: false,
            win32_keyed_mutex: true,
        };
        assert!(keyed_only.supports_any_sync());
        assert!(keyed_only.supports_synced_zero_copy());
        assert!(keyed_only.validate_requirements(true, true, false).is_ok());
        assert!(matches!(
            keyed_only.validate_requirements(true, false, true),
            Err(GpuError::UnsupportedFeatures(ref list))
                if list.as_slice() == ["VK_KHR_external_semaphore_win32"]
        ));
    }

    #[test]
    fn conservative_recovery_strips_all_four_optional_present_extensions() {
        let config = GpuConfig {
            app_name: "Unbound App (Recovered)".to_string(),
            instance_extensions: vec![
                "VK_KHR_surface".to_string(),
                "VK_KHR_win32_surface".to_string(),
            ],
            device_extensions: vec![
                "VK_KHR_swapchain".to_string(),
                "VK_EXT_swapchain_maintenance1".to_string(),
                "VK_KHR_present_mode_fifo_latest_ready".to_string(),
                "VK_EXT_present_mode_fifo_latest_ready".to_string(),
                "VK_KHR_present_wait".to_string(),
                "VK_KHR_dynamic_rendering".to_string(),
                "VK_KHR_synchronization2".to_string(),
            ],
            ..Default::default()
        }
        .without_optional_present_extensions();

        assert_eq!(
            config.device_extensions,
            vec![
                "VK_KHR_swapchain".to_string(),
                "VK_KHR_dynamic_rendering".to_string(),
                "VK_KHR_synchronization2".to_string(),
            ]
        );
        for stripped in CONSERVATIVE_RECOVERY_STRIPPED_PRESENT_EXTENSIONS {
            assert!(
                !config.device_extensions.iter().any(|e| e == stripped),
                "conservative recovery config must strip {stripped}"
            );
        }

        let mut instance_exts = config.instance_extensions.clone();
        resolve_instance_extension_dependencies(&mut instance_exts, &config.device_extensions);
        let has_surface_maint = instance_exts
            .iter()
            .any(|e| e == "VK_EXT_surface_maintenance1");
        let has_caps2 = instance_exts
            .iter()
            .any(|e| e == "VK_KHR_get_surface_capabilities2");
        assert!(!has_surface_maint);
        assert!(!has_caps2);

        let all_available_dev_exts = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_mode_fifo_latest_ready".to_string(),
            "VK_EXT_present_mode_fifo_latest_ready".to_string(),
            "VK_KHR_present_wait".to_string(),
            "VK_KHR_present_id".to_string(),
            "VK_KHR_dynamic_rendering".to_string(),
            "VK_KHR_synchronization2".to_string(),
        ];
        let resolved = resolve_device_extensions(
            &config.device_extensions,
            &all_available_dev_exts,
            &instance_exts,
            vk::API_VERSION_1_3,
        );
        assert!(resolved.missing_required.is_empty());
        assert_eq!(resolved.enabled, vec!["VK_KHR_swapchain".to_string()]);
        assert!(!resolved.enabled.iter().any(|e| e == "VK_KHR_present_id"));
    }

    #[test]
    fn rtss_startup_demotion_strips_all_four_optional_present_extensions_and_records_diagnostics() {
        let initial_requested = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_mode_fifo_latest_ready".to_string(),
            "VK_EXT_present_mode_fifo_latest_ready".to_string(),
            "VK_KHR_present_wait".to_string(),
            "VK_KHR_dynamic_rendering".to_string(),
            "VK_KHR_synchronization2".to_string(),
        ];

        // 1. 非 RTSS 场景：保持请求扩展列表零改动，诊断标记均为 false。
        let mut clean_exts = initial_requested.clone();
        let mut clean_diag = GpuInitDiagnostics {
            requested_device_extensions: clean_exts.clone(),
            ..Default::default()
        };
        let clean_stripped =
            apply_rtss_startup_present_extension_demotion(false, &mut clean_exts, &mut clean_diag);
        assert!(!clean_stripped);
        assert_eq!(clean_exts, initial_requested);
        assert!(!clean_diag.rtss_vulkan_layer_loaded);
        assert!(!clean_diag.rtss_optional_present_extensions_stripped);
        assert_eq!(clean_diag.requested_device_extensions, initial_requested);

        // 2. RTSS 命中场景：精确剥离全部 4 项可选呈现扩展、保留核心扩展并写入诊断标记。
        let mut rtss_exts = initial_requested.clone();
        let mut rtss_diag = GpuInitDiagnostics {
            requested_device_extensions: rtss_exts.clone(),
            ..Default::default()
        };
        let rtss_stripped =
            apply_rtss_startup_present_extension_demotion(true, &mut rtss_exts, &mut rtss_diag);
        assert!(rtss_stripped);
        assert_eq!(
            rtss_exts,
            vec![
                "VK_KHR_swapchain".to_string(),
                "VK_KHR_dynamic_rendering".to_string(),
                "VK_KHR_synchronization2".to_string(),
            ]
        );
        for stripped in CONSERVATIVE_RECOVERY_STRIPPED_PRESENT_EXTENSIONS {
            assert!(
                !rtss_exts.iter().any(|e| e == stripped),
                "RTSS startup demotion must strip {stripped}"
            );
        }
        assert!(rtss_diag.rtss_vulkan_layer_loaded);
        assert!(rtss_diag.rtss_optional_present_extensions_stripped);
        assert_eq!(rtss_diag.requested_device_extensions, rtss_exts);

        // 3. 经 resolve_device_extensions 协商后，被剥离的 4 项呈现扩展与 VK_KHR_present_id 均不启用。
        let all_available_dev_exts = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_mode_fifo_latest_ready".to_string(),
            "VK_EXT_present_mode_fifo_latest_ready".to_string(),
            "VK_KHR_present_wait".to_string(),
            "VK_KHR_present_id".to_string(),
            "VK_KHR_dynamic_rendering".to_string(),
            "VK_KHR_synchronization2".to_string(),
        ];
        let resolved = resolve_device_extensions(
            &rtss_exts,
            &all_available_dev_exts,
            &[
                "VK_KHR_surface".to_string(),
                "VK_KHR_get_surface_capabilities2".to_string(),
                "VK_EXT_surface_maintenance1".to_string(),
            ],
            vk::API_VERSION_1_3,
        );
        assert!(resolved.missing_required.is_empty());
        assert_eq!(resolved.enabled, vec!["VK_KHR_swapchain".to_string()]);
        assert!(!resolved.enabled.iter().any(|e| e == "VK_KHR_present_id"));

        // 4. RTSS 命中但请求列表本就不含可选呈现扩展时：记录已加载、未发生剥离且核心扩展不变。
        let mut core_only_exts = vec!["VK_KHR_swapchain".to_string()];
        let mut core_only_diag = GpuInitDiagnostics {
            requested_device_extensions: core_only_exts.clone(),
            ..Default::default()
        };
        let core_only_stripped = apply_rtss_startup_present_extension_demotion(
            true,
            &mut core_only_exts,
            &mut core_only_diag,
        );
        assert!(!core_only_stripped);
        assert_eq!(core_only_exts, vec!["VK_KHR_swapchain".to_string()]);
        assert!(core_only_diag.rtss_vulkan_layer_loaded);
        assert!(!core_only_diag.rtss_optional_present_extensions_stripped);
    }

    #[cfg(windows)]
    #[test]
    fn disable_rtss_vulkan_layer_by_default_sets_env_only_when_unset() {
        let prev = std::env::var_os(RTSS_LAYER_DISABLE_ENV_VAR);
        // SAFETY: 仅在单元测试内串行验证环境变量默认写入语义，测试结束立即恢复原值。
        unsafe {
            std::env::remove_var(RTSS_LAYER_DISABLE_ENV_VAR);
        }
        disable_rtss_vulkan_layer_by_default();
        assert_eq!(
            std::env::var(RTSS_LAYER_DISABLE_ENV_VAR).as_deref(),
            Ok("1")
        );

        // 若外部显式指定了 `0`，不得被覆盖。
        // SAFETY: 同上，测试结束立即恢复原值。
        unsafe {
            std::env::set_var(RTSS_LAYER_DISABLE_ENV_VAR, "0");
        }
        disable_rtss_vulkan_layer_by_default();
        assert_eq!(
            std::env::var(RTSS_LAYER_DISABLE_ENV_VAR).as_deref(),
            Ok("0")
        );

        // SAFETY: 恢复测试前环境状态。
        unsafe {
            match prev {
                Some(val) => std::env::set_var(RTSS_LAYER_DISABLE_ENV_VAR, val),
                None => std::env::remove_var(RTSS_LAYER_DISABLE_ENV_VAR),
            }
        }
    }

    #[test]
    fn gpu_destroy_sequence_normal_flushes_cache_waits_idle_and_is_idempotent() {
        let destroyed = std::sync::atomic::AtomicBool::new(false);
        let device_lost = std::sync::atomic::AtomicBool::new(false);
        let steps = std::cell::RefCell::new(Vec::new());

        let ran = execute_gpu_destroy_sequence(
            &destroyed,
            &device_lost,
            GpuDestroyMode::Normal,
            || steps.borrow_mut().push("flush_pipeline_cache"),
            || steps.borrow_mut().push("invalidate_lifetime"),
            || steps.borrow_mut().push("device_wait_idle"),
            || steps.borrow_mut().push("destroy_handles"),
        );
        assert!(ran);
        assert!(destroyed.load(Ordering::Acquire));
        assert!(!device_lost.load(Ordering::Acquire));
        assert_eq!(
            *steps.borrow(),
            vec![
                "flush_pipeline_cache",
                "invalidate_lifetime",
                "device_wait_idle",
                "destroy_handles",
            ]
        );

        // 幂等二次调用不得重复触发任何步骤。
        let ran_again = execute_gpu_destroy_sequence(
            &destroyed,
            &device_lost,
            GpuDestroyMode::Normal,
            || steps.borrow_mut().push("flush_again"),
            || steps.borrow_mut().push("invalidate_again"),
            || steps.borrow_mut().push("wait_again"),
            || steps.borrow_mut().push("destroy_again"),
        );
        assert!(!ran_again);
        assert_eq!(steps.borrow().len(), 4);
    }

    #[test]
    fn gpu_destroy_sequence_after_device_lost_skips_flush_and_wait_idle() {
        let destroyed = std::sync::atomic::AtomicBool::new(false);
        let device_lost = std::sync::atomic::AtomicBool::new(false);
        let steps = std::cell::RefCell::new(Vec::new());

        let ran = execute_gpu_destroy_sequence(
            &destroyed,
            &device_lost,
            GpuDestroyMode::AfterDeviceLost,
            || steps.borrow_mut().push("flush_pipeline_cache"),
            || steps.borrow_mut().push("invalidate_lifetime"),
            || steps.borrow_mut().push("device_wait_idle"),
            || steps.borrow_mut().push("destroy_handles"),
        );
        assert!(ran);
        assert!(destroyed.load(Ordering::Acquire));
        assert!(device_lost.load(Ordering::Acquire));
        assert_eq!(
            *steps.borrow(),
            vec!["invalidate_lifetime", "destroy_handles"]
        );
    }

    #[test]
    fn gpu_destroy_sequence_respects_pre_marked_device_lost_and_abandoned_state() {
        // 1. 先 mark_device_lost 后触发 Drop（GpuDestroyMode::Normal）：同样跳过落盘与等待。
        let destroyed = std::sync::atomic::AtomicBool::new(false);
        let device_lost = std::sync::atomic::AtomicBool::new(true);
        let steps = std::cell::RefCell::new(Vec::new());

        let ran = execute_gpu_destroy_sequence(
            &destroyed,
            &device_lost,
            GpuDestroyMode::Normal,
            || steps.borrow_mut().push("flush_pipeline_cache"),
            || steps.borrow_mut().push("invalidate_lifetime"),
            || steps.borrow_mut().push("device_wait_idle"),
            || steps.borrow_mut().push("destroy_handles"),
        );
        assert!(ran);
        assert_eq!(
            *steps.borrow(),
            vec!["invalidate_lifetime", "destroy_handles"]
        );

        // 2. 已 abandon_after_device_lost（destroyed == true）：不触发任何 Vulkan 句柄销毁。
        let abandoned_destroyed = std::sync::atomic::AtomicBool::new(true);
        let abandoned_lost = std::sync::atomic::AtomicBool::new(true);
        let abandoned_steps = std::cell::RefCell::new(Vec::new());

        let ran_abandoned = execute_gpu_destroy_sequence(
            &abandoned_destroyed,
            &abandoned_lost,
            GpuDestroyMode::AfterDeviceLost,
            || abandoned_steps.borrow_mut().push("flush_pipeline_cache"),
            || abandoned_steps.borrow_mut().push("invalidate_lifetime"),
            || abandoned_steps.borrow_mut().push("device_wait_idle"),
            || abandoned_steps.borrow_mut().push("destroy_handles"),
        );
        assert!(!ran_abandoned);
        assert!(abandoned_steps.borrow().is_empty());
    }

    #[test]
    fn parse_vk_validation_override_handles_all_branches() {
        // 未设置、空白或无效值回退 default。
        for raw in [
            None,
            Some(""),
            Some("   "),
            Some("maybe"),
            Some("2"),
            Some("enabled"),
        ] {
            assert!(parse_vk_validation_override(raw, true));
            assert!(!parse_vk_validation_override(raw, false));
        }

        // 显式关闭（忽略首尾空白与大小写）。
        for raw in ["0", "false", "FALSE", "no", "No", "off", "OFF", "  0  "] {
            assert!(!parse_vk_validation_override(Some(raw), true));
            assert!(!parse_vk_validation_override(Some(raw), false));
        }

        // 显式开启（忽略首尾空白与大小写）。
        for raw in ["1", "true", "TRUE", "yes", "Yes", "on", "ON", "  1  "] {
            assert!(parse_vk_validation_override(Some(raw), false));
            assert!(parse_vk_validation_override(Some(raw), true));
        }
    }
}
