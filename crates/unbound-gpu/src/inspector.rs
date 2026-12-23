//! 外部显存句柄导入协议、2D 纹理通道检视器参数与 3D 视口自定义渲染钩子（阶段 1 WP1）。
//!
//! 面向两大宿主的专业图形需求：
//! * **下游渲染工具**：需要零拷贝导入外部进程/帧捕获的 `VkImage`（Win32 `HANDLE` /
//!   D3D11/D3D12 共享纹理 / DXGI 句柄），并提供 R/G/B/A 单通道过滤、曝光、Gamma、Mip 层级、
//!   棋盘格背景与伪彩色范围映射；
//! * **下游资产应用（纯 Rust 资产管理器）**：需要同时驻留上百张缩略图纹理（256 槽扩展 Bindless
//!   分配器），并在 UI 矩形内嵌入自定义 3D 网格/材质球预览 Pass。

pub use crate::custom_pass::{
    CustomViewportPass, RenderTargetMode, ViewportColorSpace, ViewportDepthMode,
    ViewportDeviceContext, ViewportFrameInfo, ViewportId, ViewportMsaa, ViewportPassContext,
    ViewportPrePassContext, ViewportReadback, ViewportRenderPassDesc,
};

/// 扩展外部纹理槽位容量（支持下游资产应用的大规模缩略图与下游渲染工具的多 Pass RT 检视）。
pub const EXTENDED_EXTERNAL_SLOTS: u32 = 512;

/// 跨 API / 跨进程外部显存句柄类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExternalMemoryHandleKind {
    /// `VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_WIN32_BIT`
    OpaqueWin32,
    /// `VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_WIN32_KMT_BIT`
    OpaqueWin32Kmt,
    /// `VK_EXTERNAL_MEMORY_HANDLE_TYPE_D3D11_TEXTURE_BIT`
    D3D11Texture,
    /// `VK_EXTERNAL_MEMORY_HANDLE_TYPE_D3D11_TEXTURE_KMT_BIT`
    D3D11TextureKmt,
    /// `VK_EXTERNAL_MEMORY_HANDLE_TYPE_D3D12_RESOURCE_BIT`
    D3D12Resource,
    /// `VK_EXTERNAL_MEMORY_HANDLE_TYPE_D3D12_HEAP_BIT`
    D3D12Heap,
}

impl ExternalMemoryHandleKind {
    /// 该句柄类型在 Vulkan 规范下是否通常要求专用分配（`VkMemoryDedicatedAllocateInfo`）。
    #[must_use]
    pub const fn requires_dedicated_allocation(self) -> bool {
        matches!(
            self,
            Self::D3D11Texture | Self::D3D11TextureKmt | Self::D3D12Resource
        )
    }

    /// 对应的 Vulkan 扩展名。
    #[must_use]
    pub const fn required_extension_name(self) -> &'static str {
        "VK_KHR_external_memory_win32"
    }
}

/// 外部共享纹理导入描述符。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ExternalImageDesc {
    /// 像素宽度。
    pub width: u32,
    /// 像素高度。
    pub height: u32,
    /// Mipmap 层级总数。
    pub mip_levels: u32,
    /// 数组图层数（Cubemap 为 6）。
    pub array_layers: u32,
    /// Vulkan `VkFormat` 原始枚举值（例如 `R8G8B8A8_UNORM = 37`，`R16G16B16A16_SFLOAT = 97`）。
    pub vk_format_raw: i32,
    /// 外部显存句柄类型。
    pub handle_kind: ExternalMemoryHandleKind,
    /// 操作系统原始句柄值（Windows `HANDLE` 强转为 `isize`）。
    pub raw_handle: isize,
    /// 导入分配的字节大小。
    pub allocation_size: u64,
    /// 绑定外部 `VkDeviceMemory` 时的起始字节偏移（用于共享堆 Placed Resource 子分配，默认 `0`）。
    pub memory_offset: u64,
    /// 可选共享堆缓存键（`Some(key)` 时按 `key` 复用并引用计数共享 `VkDeviceMemory`）。
    pub heap_cache_key: Option<u64>,
    /// 附加的 `VkImageCreateFlags` 原始位掩码（默认 `0`；如 `MUTABLE_FORMAT` 用于 D3D12 `TYPELESS`）。
    pub vk_image_flags_raw: u32,
    /// 期望的 `VkImageUsageFlags` 原始位掩码（`0` 表示默认 `SAMPLED`）。
    pub vk_usage_flags_raw: u32,
    /// `VkImageTiling` 原始枚举值（`0` 表示默认 `OPTIMAL`）。
    pub vk_tiling_raw: i32,
    /// `VkSampleCountFlags` 原始位掩码（`0` 表示默认 `TYPE_1`）。
    pub vk_samples_raw: u32,
    /// `VkImageType` 原始枚举值（默认 `TYPE_2D = 1`）。
    pub vk_image_type_raw: i32,
}

impl ExternalImageDesc {
    /// 使用受支持的 [`crate::external_texture::ExternalTextureFormat`]（含 `Bgra8Unorm`）
    /// 构造单 Mip、单图层的外部共享纹理导入描述符。
    #[must_use]
    pub const fn from_format(
        width: u32,
        height: u32,
        format: crate::external_texture::ExternalTextureFormat,
        handle_kind: ExternalMemoryHandleKind,
        raw_handle: isize,
        allocation_size: u64,
    ) -> Self {
        Self {
            width,
            height,
            mip_levels: 1,
            array_layers: 1,
            vk_format_raw: format.vk_format().as_raw(),
            handle_kind,
            raw_handle,
            allocation_size,
            memory_offset: 0,
            heap_cache_key: None,
            vk_image_flags_raw: 0,
            vk_usage_flags_raw: 0,
            vk_tiling_raw: ash::vk::ImageTiling::OPTIMAL.as_raw(),
            vk_samples_raw: ash::vk::SampleCountFlags::TYPE_1.as_raw(),
            vk_image_type_raw: ash::vk::ImageType::TYPE_2D.as_raw(),
        }
    }

    /// 使用原始 Vulkan `VkFormat` 枚举值构造外部共享纹理导入描述符（默认 1 Mip、1 图层、0 偏移）。
    #[must_use]
    pub const fn from_vk_format(
        width: u32,
        height: u32,
        vk_format: ash::vk::Format,
        handle_kind: ExternalMemoryHandleKind,
        raw_handle: isize,
        allocation_size: u64,
    ) -> Self {
        Self {
            width,
            height,
            mip_levels: 1,
            array_layers: 1,
            vk_format_raw: vk_format.as_raw(),
            handle_kind,
            raw_handle,
            allocation_size,
            memory_offset: 0,
            heap_cache_key: None,
            vk_image_flags_raw: 0,
            vk_usage_flags_raw: 0,
            vk_tiling_raw: ash::vk::ImageTiling::OPTIMAL.as_raw(),
            vk_samples_raw: ash::vk::SampleCountFlags::TYPE_1.as_raw(),
            vk_image_type_raw: ash::vk::ImageType::TYPE_2D.as_raw(),
        }
    }

    /// 设置外部显存绑定字节偏移（`memory_offset`）。
    #[must_use]
    pub const fn with_memory_offset(mut self, memory_offset: u64) -> Self {
        self.memory_offset = memory_offset;
        self
    }

    /// 设置 Mipmap 层级总数。
    #[must_use]
    pub const fn with_mip_levels(mut self, mip_levels: u32) -> Self {
        self.mip_levels = mip_levels;
        self
    }

    /// 设置数组图层数。
    #[must_use]
    pub const fn with_array_layers(mut self, array_layers: u32) -> Self {
        self.array_layers = array_layers;
        self
    }

    /// 设置共享 `VkDeviceMemory` 堆缓存键。
    #[must_use]
    pub const fn with_heap_cache_key(mut self, heap_cache_key: u64) -> Self {
        self.heap_cache_key = Some(heap_cache_key);
        self
    }

    /// 设置附加的 `VkImageCreateFlags`（如 `MUTABLE_FORMAT`）。
    #[must_use]
    pub const fn with_vk_image_flags(mut self, flags: ash::vk::ImageCreateFlags) -> Self {
        self.vk_image_flags_raw = flags.as_raw();
        self
    }

    /// 设置或清除 `VkImageCreateFlags::MUTABLE_FORMAT`（用于 D3D12 `TYPELESS` 保型视图重解释）。
    #[must_use]
    pub const fn with_mutable_format(mut self, mutable: bool) -> Self {
        let bit = ash::vk::ImageCreateFlags::MUTABLE_FORMAT.as_raw();
        if mutable {
            self.vk_image_flags_raw |= bit;
        } else {
            self.vk_image_flags_raw &= !bit;
        }
        self
    }

    /// 设置期望的 `VkImageUsageFlags`（在非阻塞采样路径下始终与 `SAMPLED` 合并）。
    #[must_use]
    pub const fn with_vk_usage_flags(mut self, usage: ash::vk::ImageUsageFlags) -> Self {
        self.vk_usage_flags_raw = usage.as_raw();
        self
    }

    /// 设置 `VkImageTiling`（如 `OPTIMAL` 或 `LINEAR`）。
    #[must_use]
    pub const fn with_vk_tiling(mut self, tiling: ash::vk::ImageTiling) -> Self {
        self.vk_tiling_raw = tiling.as_raw();
        self
    }

    /// 设置 `VkSampleCountFlags` 采样数（如 `TYPE_1` / `TYPE_4`）。
    #[must_use]
    pub const fn with_vk_samples(mut self, samples: ash::vk::SampleCountFlags) -> Self {
        self.vk_samples_raw = samples.as_raw();
        self
    }

    /// 设置 `VkImageType` 图像维度（默认 `TYPE_2D`）。
    #[must_use]
    pub const fn with_vk_image_type(mut self, image_type: ash::vk::ImageType) -> Self {
        self.vk_image_type_raw = image_type.as_raw();
        self
    }

    /// 解析生效的 `VkImageCreateFlags`。
    #[must_use]
    pub const fn resolved_vk_image_flags(&self) -> ash::vk::ImageCreateFlags {
        ash::vk::ImageCreateFlags::from_raw(self.vk_image_flags_raw)
    }

    /// 解析生效的 `VkImageUsageFlags`（`0` 时默认 `SAMPLED`）。
    #[must_use]
    pub const fn resolved_vk_usage_flags(&self) -> ash::vk::ImageUsageFlags {
        if self.vk_usage_flags_raw == 0 {
            ash::vk::ImageUsageFlags::SAMPLED
        } else {
            ash::vk::ImageUsageFlags::from_raw(self.vk_usage_flags_raw)
        }
    }

    /// 解析生效的 `VkImageTiling`。
    #[must_use]
    pub const fn resolved_vk_tiling(&self) -> ash::vk::ImageTiling {
        ash::vk::ImageTiling::from_raw(self.vk_tiling_raw)
    }

    /// 解析生效的 `VkSampleCountFlags`（`0` 时默认 `TYPE_1`）。
    #[must_use]
    pub const fn resolved_vk_samples(&self) -> ash::vk::SampleCountFlags {
        if self.vk_samples_raw == 0 {
            ash::vk::SampleCountFlags::TYPE_1
        } else {
            ash::vk::SampleCountFlags::from_raw(self.vk_samples_raw)
        }
    }

    /// 解析生效的 `VkImageType`。
    #[must_use]
    pub const fn resolved_vk_image_type(&self) -> ash::vk::ImageType {
        ash::vk::ImageType::from_raw(self.vk_image_type_raw)
    }

    /// 若 `vk_format_raw` 对应托管外部纹理格式则返回强类型枚举。
    #[must_use]
    pub const fn external_format(&self) -> Option<crate::external_texture::ExternalTextureFormat> {
        crate::external_texture::ExternalTextureFormat::from_vk_format(ash::vk::Format::from_raw(
            self.vk_format_raw,
        ))
    }

    /// 判断本次导入是否应附加 `VkMemoryDedicatedAllocateInfo`。
    ///
    /// 当存在非零 `memory_offset` 或启用共享 `heap_cache_key` 时，不得使用专用分配。
    #[must_use]
    pub const fn should_use_dedicated_allocation(&self) -> bool {
        self.handle_kind.requires_dedicated_allocation()
            && self.memory_offset == 0
            && self.heap_cache_key.is_none()
    }

    /// 校验导入描述符的几何、格式、偏移、采样数与句柄合法性。
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.width == 0 || self.height == 0 {
            return Err("external image dimensions must be non-zero");
        }
        if self.mip_levels == 0 || self.array_layers == 0 {
            return Err("external image mip_levels and array_layers must be >= 1");
        }
        if self.vk_format_raw == ash::vk::Format::UNDEFINED.as_raw() {
            return Err("external image vk_format_raw cannot be VK_FORMAT_UNDEFINED");
        }
        if self.raw_handle == 0 || self.raw_handle == -1 {
            return Err("external memory handle cannot be null or INVALID_HANDLE_VALUE");
        }
        if self.allocation_size == 0 {
            return Err("external memory allocation_size must be > 0");
        }
        if self.memory_offset >= self.allocation_size {
            return Err("external memory_offset must be less than allocation_size");
        }
        if self.vk_samples_raw != 0 && !self.vk_samples_raw.is_power_of_two() {
            return Err(
                "external image vk_samples_raw must be 0 or a single power-of-two sample flag",
            );
        }
        Ok(())
    }
}

/// Windows 跨 API 外部信号量句柄类型（`VK_KHR_external_semaphore_win32`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExternalSemaphoreHandleKind {
    /// `VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_OPAQUE_WIN32_BIT`
    OpaqueWin32,
    /// `VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_OPAQUE_WIN32_KMT_BIT`
    OpaqueWin32Kmt,
    /// `VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_D3D12_FENCE_BIT`
    D3D12Fence,
}

impl ExternalSemaphoreHandleKind {
    /// 映射为 Vulkan `VkExternalSemaphoreHandleTypeFlags`。
    #[must_use]
    pub const fn vk_handle_type(self) -> ash::vk::ExternalSemaphoreHandleTypeFlags {
        match self {
            Self::OpaqueWin32 => ash::vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_WIN32,
            Self::OpaqueWin32Kmt => ash::vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_WIN32_KMT,
            Self::D3D12Fence => ash::vk::ExternalSemaphoreHandleTypeFlags::D3D12_FENCE,
        }
    }

    /// 该信号量句柄类型所需的 Vulkan 设备扩展名。
    #[must_use]
    pub const fn required_extension_name(self) -> &'static str {
        "VK_KHR_external_semaphore_win32"
    }
}

/// 外部 Win32 信号量导入描述符。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ExternalSemaphoreDesc {
    /// 外部信号量句柄类型。
    pub handle_kind: ExternalSemaphoreHandleKind,
    /// 操作系统原始句柄值（Windows `HANDLE` 强转为 `isize`）。
    pub raw_handle: isize,
    /// 是否以 `VK_SEMAPHORE_IMPORT_TEMPORARY_BIT` 临时导入。
    pub temporary: bool,
}

impl ExternalSemaphoreDesc {
    /// 校验外部信号量描述符的句柄合法性。
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.raw_handle == 0 || self.raw_handle == -1 {
            return Err("external semaphore handle cannot be null or INVALID_HANDLE_VALUE");
        }
        Ok(())
    }
}

/// 已导入的外部 Win32 信号量句柄包。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImportedExternalSemaphore {
    /// 导入的 Vulkan 信号量句柄。
    pub semaphore: ash::vk::Semaphore,
    /// 对应的外部信号量句柄类型。
    pub handle_kind: ExternalSemaphoreHandleKind,
}

/// D3D11 KeyedMutex 跨 API 显存互斥同步参数（`VK_KHR_win32_keyed_mutex`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32KeyedMutexSync {
    /// Vulkan 队列提交前获取互斥锁的键值。
    pub acquire_key: u64,
    /// Vulkan 队列执行完毕后释放互斥锁的键值。
    pub release_key: u64,
    /// 获取互斥锁超时时间（毫秒）。
    pub timeout_ms: u32,
}

/// Win32 外部共享纹理导入的跨 API 同步绑定策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Win32ExternalSyncBinding {
    /// 使用 `VK_KHR_win32_keyed_mutex` 在队列提交阶段获取并释放 D3D11 KeyedMutex。
    KeyedMutex(Win32KeyedMutexSync),
    /// 使用 `VK_KHR_external_semaphore_win32` 导入外部信号量并在采样前等待。
    ExternalSemaphore(ExternalSemaphoreDesc),
}

impl Win32ExternalSyncBinding {
    /// 返回该同步模式所需的 Vulkan 同步设备扩展名。
    #[must_use]
    pub const fn required_extension_name(&self) -> &'static str {
        match self {
            Self::KeyedMutex(_) => "VK_KHR_win32_keyed_mutex",
            Self::ExternalSemaphore(desc) => desc.handle_kind.required_extension_name(),
        }
    }

    /// 校验同步绑定参数本身是否合法。
    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::KeyedMutex(_) => Ok(()),
            Self::ExternalSemaphore(desc) => desc.validate(),
        }
    }

    /// 结合设备协商结果校验所需外部显存与同步扩展是否均已启用。
    ///
    /// # Errors
    /// 缺失扩展时返回结构化 [`crate::device::GpuError::UnsupportedFeatures`]。
    pub fn check_supported(
        &self,
        caps: crate::device::Win32ExternalSyncCapabilities,
    ) -> Result<(), crate::device::GpuError> {
        match self {
            Self::KeyedMutex(_) => caps.validate_requirements(true, true, false),
            Self::ExternalSemaphore(_) => caps.validate_requirements(true, false, true),
        }
    }
}

/// 支持最多 512 个槽位的扩展外部纹理分配器（位图实现，O(1) 分配与释放，零堆分配）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtendedExternalSlots {
    words: [u64; 8],
    base_slot: u32,
}

impl ExtendedExternalSlots {
    /// 以指定起始 Bindless 槽位创建 512 槽位分配器。
    #[must_use]
    pub const fn new(base_slot: u32) -> Self {
        Self {
            words: [0; 8],
            base_slot,
        }
    }

    /// 起始槽位偏移。
    #[must_use]
    pub const fn base_slot(&self) -> u32 {
        self.base_slot
    }

    /// 总槽位容量（512）。
    #[must_use]
    pub const fn capacity(&self) -> u32 {
        EXTENDED_EXTERNAL_SLOTS
    }

    /// 当前已分配的槽位数量。
    #[must_use]
    pub const fn used(&self) -> u32 {
        self.words[0].count_ones()
            + self.words[1].count_ones()
            + self.words[2].count_ones()
            + self.words[3].count_ones()
            + self.words[4].count_ones()
            + self.words[5].count_ones()
            + self.words[6].count_ones()
            + self.words[7].count_ones()
    }

    /// 判断槽位是否属于本分配器管辖范围。
    #[must_use]
    pub const fn owns(&self, slot: u32) -> bool {
        slot >= self.base_slot && slot < self.base_slot + EXTENDED_EXTERNAL_SLOTS
    }

    /// 分配最小的空闲槽位。
    pub fn allocate(&mut self) -> Option<u32> {
        for (word_idx, word) in self.words.iter_mut().enumerate() {
            if *word != u64::MAX {
                let bit = (!*word).trailing_zeros();
                *word |= 1u64 << bit;
                return Some(self.base_slot + (word_idx as u32) * 64 + bit);
            }
        }
        None
    }

    /// 判断指定槽位当前是否处于已分配状态。
    #[must_use]
    pub const fn is_allocated(&self, slot: u32) -> bool {
        if !self.owns(slot) {
            return false;
        }
        let rel = slot - self.base_slot;
        let word_idx = (rel / 64) as usize;
        let bit = rel % 64;
        (self.words[word_idx] & (1u64 << bit)) != 0
    }

    /// 释放已分配的槽位。
    pub fn release(&mut self, slot: u32) -> bool {
        if !self.owns(slot) {
            return false;
        }
        let rel = slot - self.base_slot;
        let word_idx = (rel / 64) as usize;
        let bit = rel % 64;
        let mask = 1u64 << bit;
        if self.words[word_idx] & mask == 0 {
            return false;
        }
        self.words[word_idx] &= !mask;
        true
    }

    /// 清空全部已分配槽位。
    pub fn clear(&mut self) {
        self.words = [0; 8];
    }
}

/// 2D 纹理检视器的通道掩码模式（服务于下游渲染工具的 RT 检视与下游资产应用贴图通道预览）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChannelMask {
    /// 标准 RGBA 四通道合成。
    #[default]
    Rgba = 0,
    /// 忽略 Alpha，强制不透明显示 RGB。
    Rgb = 1,
    /// 仅显示 R 通道（灰度广播至 RGB）。
    Red = 2,
    /// 仅显示 G 通道（灰度广播至 RGB）。
    Green = 3,
    /// 仅显示 B 通道（灰度广播至 RGB）。
    Blue = 4,
    /// 仅显示 Alpha 通道（灰度广播至 RGB）。
    Alpha = 5,
    /// 感知亮度灰度显示（Rec.709 线性系数）。
    Luminance = 6,
}

impl From<crate::data::ImageChannelMask> for ChannelMask {
    fn from(mask: crate::data::ImageChannelMask) -> Self {
        match mask {
            crate::data::ImageChannelMask::Rgba => Self::Rgba,
            crate::data::ImageChannelMask::Red => Self::Red,
            crate::data::ImageChannelMask::Green => Self::Green,
            crate::data::ImageChannelMask::Blue => Self::Blue,
            crate::data::ImageChannelMask::Alpha => Self::Alpha,
            crate::data::ImageChannelMask::Luma => Self::Luminance,
        }
    }
}

/// 2D 纹理通道检视器参数。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextureInspectorParams {
    /// 激活的通道过滤掩码。
    pub channel_mask: ChannelMask,
    /// 曝光补偿（EV 档位，实际乘数为 `2^exposure`）。
    pub exposure: f32,
    /// 显示 Gamma（默认 `1.0`；非 1.0 时执行 `pow(c, 1.0 / gamma)`）。
    pub gamma: f32,
    /// 采样 Mipmap 层级。
    pub mip_level: f32,
    /// 采样数组图层 / Cubemap 面索引。
    pub array_layer: u32,
    /// 透明区域棋盘格像素尺寸（`0.0` 表示关闭棋盘格）。
    pub checkerboard_size: f32,
    /// 值域映射下界（用于深度图/HDR 归一化：`c = (c - min) / (max - min)`）。
    pub range_min: f32,
    /// 值域映射上界。
    pub range_max: f32,
}

impl Default for TextureInspectorParams {
    fn default() -> Self {
        Self {
            channel_mask: ChannelMask::Rgba,
            exposure: 0.0,
            gamma: 1.0,
            mip_level: 0.0,
            array_layer: 0,
            checkerboard_size: 8.0,
            range_min: 0.0,
            range_max: 1.0,
        }
    }
}

impl TextureInspectorParams {
    /// 对单个线性 RGBA 纹素执行与 GPU 着色器完全一致的通道检视、值域重映射、曝光与 Gamma 变换。
    #[must_use]
    pub fn evaluate_texel(&self, rgba: [f32; 4]) -> [f32; 4] {
        let span = (self.range_max - self.range_min).max(1e-6);
        let norm = |v: f32| (v - self.range_min) / span;
        let r = norm(rgba[0]);
        let g = norm(rgba[1]);
        let b = norm(rgba[2]);
        let a = rgba[3].clamp(0.0, 1.0);

        let exp_scale = self.exposure.exp2();
        let inv_gamma = 1.0 / self.gamma.max(0.05);
        let tone = |v: f32| {
            let scaled = (v * exp_scale).max(0.0);
            if (inv_gamma - 1.0).abs() > 1e-4 {
                scaled.powf(inv_gamma).clamp(0.0, 1.0)
            } else {
                scaled.clamp(0.0, 1.0)
            }
        };

        match self.channel_mask {
            ChannelMask::Rgba => [tone(r), tone(g), tone(b), a],
            ChannelMask::Rgb => [tone(r), tone(g), tone(b), 1.0],
            ChannelMask::Red => {
                let v = tone(r);
                [v, v, v, 1.0]
            }
            ChannelMask::Green => {
                let v = tone(g);
                [v, v, v, 1.0]
            }
            ChannelMask::Blue => {
                let v = tone(b);
                [v, v, v, 1.0]
            }
            ChannelMask::Alpha => {
                let v = norm(rgba[3]).clamp(0.0, 1.0);
                [v, v, v, 1.0]
            }
            ChannelMask::Luminance => {
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let v = tone(luma);
                [v, v, v, 1.0]
            }
        }
    }

    /// 将检视器通道掩码转换为 `GpuPayload` 对应的 [`crate::data::ImageChannelMask`] 与 Alpha 开关。
    #[must_use]
    pub const fn to_image_channel_and_alpha(self) -> (crate::data::ImageChannelMask, bool) {
        match self.channel_mask {
            ChannelMask::Rgba => (crate::data::ImageChannelMask::Rgba, true),
            ChannelMask::Rgb => (crate::data::ImageChannelMask::Rgba, false),
            ChannelMask::Red => (crate::data::ImageChannelMask::Red, false),
            ChannelMask::Green => (crate::data::ImageChannelMask::Green, false),
            ChannelMask::Blue => (crate::data::ImageChannelMask::Blue, false),
            ChannelMask::Alpha => (crate::data::ImageChannelMask::Alpha, false),
            ChannelMask::Luminance => (crate::data::ImageChannelMask::Luma, false),
        }
    }

    /// 构造与当前检视器参数一一对应的 48B [`crate::data::GpuPayload`]。
    #[must_use]
    pub const fn to_gpu_payload(
        self,
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        filter: crate::data::ExternalTextureFilter,
        address_mode: crate::pipeline::TextureAddressMode,
        linear_input: bool,
    ) -> crate::data::GpuPayload {
        let (ch_mask, enable_alpha) = self.to_image_channel_and_alpha();
        crate::data::GpuPayload::image_sampled(uv_min, uv_max, ch_mask, enable_alpha, filter, false)
            .with_image_address_mode(address_mode)
            .with_image_linear_input(linear_input)
            .with_image_inspector_params(
                self.range_min,
                self.range_max,
                self.exposure,
                self.gamma,
                self.mip_level,
            )
    }
}

/// 扩展检视器曝光 EV 调节下限。
pub const HDR_EXPOSURE_EV_MIN: f32 = -12.0;

/// 扩展检视器曝光 EV 调节上限。
pub const HDR_EXPOSURE_EV_MAX: f32 = 12.0;

/// HDR 扩展检视器色调映射算子。
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrToneMapOp {
    /// 直接线性截断 `[0, 1]`（裸检原始数值与过曝边界）。
    Linear = crate::data::INSPECTOR_TONEMAP_LINEAR,
    /// ACES Filmic（Krzysztof Narkowicz 拟合曲线，默认）。
    #[default]
    AcesFilmic = crate::data::INSPECTOR_TONEMAP_ACES_FILMIC,
    /// AgX（高光保色曲线）。
    AgX = crate::data::INSPECTOR_TONEMAP_AGX,
    /// Khronos PBR Neutral（PBR 材质检视低色偏标准）。
    KhronosPbrNeutral = crate::data::INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL,
    /// Reinhard Extended（带白点参数 `L_white` 扩展解析式）。
    ReinhardExtended = crate::data::INSPECTOR_TONEMAP_REINHARD_EXTENDED,
}

/// HDR 扩展检视器 Alpha 解释模式。
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrAlphaMode {
    /// 按 Straight Alpha 解释（直接透传，默认）。
    #[default]
    Straight = crate::data::INSPECTOR_ALPHA_STRAIGHT,
    /// 按 Premultiplied Alpha 解释（在线性空间执行反预乘）。
    Premultiplied = crate::data::INSPECTOR_ALPHA_PREMULTIPLIED,
    /// 强制不透明（`A = 1.0`）。
    Opaque = crate::data::INSPECTOR_ALPHA_OPAQUE,
}

/// HDR 扩展检视器法线贴图 Z 轴重建模式。
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrNormalMode {
    /// 关闭法线重建模式（默认）。
    #[default]
    None = crate::data::INSPECTOR_NORMAL_NONE,
    /// 标准双通道切线空间法线（`BC5` / `RG`：`x = R, y = G`）。
    RgReconstructZ = crate::data::INSPECTOR_NORMAL_RG_RECONSTRUCT_Z,
    /// `DXT5nm` / `BC3n` 打包法线（`x = A, y = G`）。
    Dxt5nm = crate::data::INSPECTOR_NORMAL_DXT5NM,
}

/// HDR 扩展检视器通道隔离模式。
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdrChannelMode {
    /// 完整 RGBA 四通道（默认）。
    #[default]
    Rgba = crate::data::INSPECTOR_CHANNEL_RGBA,
    /// 仅 RGB 通道（忽略 Alpha，强制不透明）。
    Rgb = crate::data::INSPECTOR_CHANNEL_RGB,
    /// 仅 R 通道（灰度广播）。
    Red = crate::data::INSPECTOR_CHANNEL_RED,
    /// 仅 G 通道（灰度广播）。
    Green = crate::data::INSPECTOR_CHANNEL_GREEN,
    /// 仅 B 通道（灰度广播）。
    Blue = crate::data::INSPECTOR_CHANNEL_BLUE,
    /// 仅 Alpha 通道（灰度广播）。
    Alpha = crate::data::INSPECTOR_CHANNEL_ALPHA,
    /// Rec.709 感知亮度灰度（Luma）。
    Luma = crate::data::INSPECTOR_CHANNEL_LUMA,
}

/// HDR 扩展检视器异常值诊断叠加层配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HdrDiagnosticsConfig {
    /// 诊断总开关（关闭时所有异常高亮均不生效）。
    pub enabled: bool,
    /// 高亮 `NaN` 像素（亮洋红 `#FF00FF`）。
    pub highlight_nan: bool,
    /// 高亮 `±Inf` 像素（亮青 `#00FFFF`）。
    pub highlight_inf: bool,
    /// 高亮负值 `< 0.0` 像素（蓝紫 `#4830FF`）。
    pub highlight_negative: bool,
    /// 高亮 HDR 过曝（`> overexposure_threshold`）像素（`#FF4818` 屏幕空间斜纹斑马纹）。
    pub highlight_overexposed: bool,
    /// HDR 过曝判定阈值（默认 `1.0`）。
    pub overexposure_threshold: f32,
}

impl Default for HdrDiagnosticsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            highlight_nan: true,
            highlight_inf: true,
            highlight_negative: true,
            highlight_overexposed: true,
            overexposure_threshold: 1.0,
        }
    }
}

/// 面向 9 步 HDR 着色管线的高级扩展检视参数集。
///
/// 通过 [`Self::to_gpu_params`] 打包为 64B [`crate::data::GpuInspectorParams`] 上传至 BDA 通道，
/// 并提供与 `uber.frag` 100% 数学一致的 CPU 参考求值器 [`Self::evaluate_texel`]。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HdrInspectorParams {
    /// HDR 色调映射算子（默认 ACES Filmic）。
    pub tone_map: HdrToneMapOp,
    /// Reinhard Extended 算子白点参数 `L_white`（默认 `4.0`）。
    pub reinhard_white_point: f32,
    /// 曝光 EV（范围 `-12.0..=+12.0`，乘数 `2^EV`）。
    pub exposure_ev: f32,
    /// 显示 Gamma（默认 `1.0`；非 1.0 时叠加 `pow(c, 1.0 / gamma)`）。
    pub gamma: f32,
    /// 是否启用标准 IEC 61966-2-1 sRGB 输出编码（关闭时直接按 `gamma` 曲线输出，GPU 侧自动预补偿）。
    pub srgb_output: bool,
    /// 源纹理采样值是否为 sRGB 编码（置位时先经 `srgb_to_linear` 还原至线性空间）。
    pub source_srgb: bool,
    /// 是否启用自定义值域映射（Range Control）。
    pub range_enabled: bool,
    /// 值域映射下界 `range_min`。
    pub range_min: f32,
    /// 值域映射上界 `range_max`。
    pub range_max: f32,
    /// 显式采样 Mipmap 层级（`< 0.0` 表示交由硬件或平铺隐式 LOD 估算）。
    pub mip_level: f32,
    /// 通道隔离模式。
    pub channel_mode: HdrChannelMode,
    /// Alpha 解释模式。
    pub alpha_mode: HdrAlphaMode,
    /// 有符号归一化 `SNORM` 重映射开关（`[-1, 1] -> [0, 1]`；同时指示法线重建源为有符号区间）。
    pub snorm_remap: bool,
    /// 法线贴图 Z 轴重建模式。
    pub normal_mode: HdrNormalMode,
    /// 法线绿通道 Y 轴翻转（DirectX `-Y` 与 OpenGL `+Y` 切换）。
    pub flip_normal_green: bool,
    /// 异常值诊断叠加层配置。
    pub diagnostics: HdrDiagnosticsConfig,
}

impl Default for HdrInspectorParams {
    fn default() -> Self {
        Self {
            tone_map: HdrToneMapOp::AcesFilmic,
            reinhard_white_point: 4.0,
            exposure_ev: 0.0,
            gamma: 1.0,
            srgb_output: true,
            source_srgb: false,
            range_enabled: false,
            range_min: 0.0,
            range_max: 1.0,
            mip_level: 0.0,
            channel_mode: HdrChannelMode::Rgba,
            alpha_mode: HdrAlphaMode::Straight,
            snorm_remap: false,
            normal_mode: HdrNormalMode::None,
            flip_normal_green: false,
            diagnostics: HdrDiagnosticsConfig::default(),
        }
    }
}

/// 标准 IEC 61966-2-1 线性转 sRGB（自动净化 `NaN`/`Inf` 并截断至 `[0, 1]`）。
#[inline]
fn hdr_linear_to_srgb(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// 标准 IEC 61966-2-1 sRGB 转线性浮点（自动净化 `NaN`/`Inf` 并截断至 `[0, 1]`）。
#[inline]
fn hdr_srgb_to_linear(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn hdr_rec709_luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

#[inline]
fn hdr_sanitize_non_negative(v: f32) -> f32 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else if v.is_infinite() {
        1.0e6
    } else {
        v
    }
}

#[inline]
fn hdr_aces_filmic_channel(x: f32) -> f32 {
    let num = x * (2.51 * x + 0.03);
    let den = x * (2.43 * x + 0.59) + 0.14;
    if den <= 0.0 || !num.is_finite() || !den.is_finite() {
        return 1.0;
    }
    (num / den).clamp(0.0, 1.0)
}

fn hdr_agx_tone_map(rgb: [f32; 3]) -> [f32; 3] {
    const INSET: [[f32; 3]; 3] = [
        [0.842_479_06, 0.078_433_6, 0.079_223_75],
        [0.042_328_24, 0.878_468_63, 0.079_166_13],
        [0.042_375_655, 0.078_433_6, 0.879_143],
    ];
    const OUTSET: [[f32; 3]; 3] = [
        [1.196_879, -0.098_020_88, -0.099_029_74],
        [-0.052_896_85, 1.151_903_1, -0.098_961_18],
        [-0.052_971_636, -0.098_043_45, 1.151_073_7],
    ];
    const MIN_EV: f32 = -12.473_93;
    const MAX_EV: f32 = 4.026_069;

    let mut work = [0.0_f32; 3];
    for (dst, row) in work.iter_mut().zip(INSET.iter()) {
        let v = row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2];
        let log_v = v.max(1.0e-10).log2().clamp(MIN_EV, MAX_EV);
        let x = (log_v - MIN_EV) / (MAX_EV - MIN_EV);
        let x2 = x * x;
        let x4 = x2 * x2;
        *dst = (15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x
            + 0.4298 * x2
            + 0.1191 * x
            - 0.002_32)
            .clamp(0.0, 1.0);
    }

    let mut out = [0.0_f32; 3];
    for (dst, row) in out.iter_mut().zip(OUTSET.iter()) {
        let encoded = (row[0] * work[0] + row[1] * work[1] + row[2] * work[2]).clamp(0.0, 1.0);
        *dst = encoded.powf(2.2).clamp(0.0, 1.0);
    }
    out
}

fn hdr_khronos_pbr_neutral(rgb: [f32; 3]) -> [f32; 3] {
    const START_COMPRESSION: f32 = 0.8 - 0.04;
    const DESATURATION: f32 = 0.15;

    let x = rgb[0].min(rgb[1]).min(rgb[2]);
    let offset = if x < 0.08 { x - 6.25 * x * x } else { 0.04 };
    let mut c = [rgb[0] - offset, rgb[1] - offset, rgb[2] - offset];

    let peak = c[0].max(c[1]).max(c[2]);
    if peak < START_COMPRESSION {
        return [
            c[0].clamp(0.0, 1.0),
            c[1].clamp(0.0, 1.0),
            c[2].clamp(0.0, 1.0),
        ];
    }

    let d = 1.0 - START_COMPRESSION;
    let new_peak = 1.0 - d * d / (peak + d - START_COMPRESSION);
    let scale = new_peak / peak;
    c[0] *= scale;
    c[1] *= scale;
    c[2] *= scale;

    let g = 1.0 / (DESATURATION * (peak - new_peak) + 1.0);
    [
        (c[0] * g + new_peak * (1.0 - g)).clamp(0.0, 1.0),
        (c[1] * g + new_peak * (1.0 - g)).clamp(0.0, 1.0),
        (c[2] * g + new_peak * (1.0 - g)).clamp(0.0, 1.0),
    ]
}

fn hdr_reinhard_extended(rgb: [f32; 3], white_point: f32) -> [f32; 3] {
    let luma = hdr_rec709_luma(rgb);
    if luma <= 1.0e-7 {
        return [0.0, 0.0, 0.0];
    }
    let lw = if white_point.is_finite() && white_point > 1.0e-3 {
        white_point
    } else {
        4.0
    };
    let lw2 = lw * lw;
    let luma_out = (luma * (1.0 + luma / lw2)) / (1.0 + luma);
    let scale = luma_out / luma;
    [
        (rgb[0] * scale).clamp(0.0, 1.0),
        (rgb[1] * scale).clamp(0.0, 1.0),
        (rgb[2] * scale).clamp(0.0, 1.0),
    ]
}

fn hdr_apply_tone_map(rgb: [f32; 3], op: HdrToneMapOp, reinhard_white_point: f32) -> [f32; 3] {
    let r = hdr_sanitize_non_negative(rgb[0]);
    let g = hdr_sanitize_non_negative(rgb[1]);
    let b = hdr_sanitize_non_negative(rgb[2]);
    match op {
        HdrToneMapOp::Linear => [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)],
        HdrToneMapOp::AcesFilmic => [
            hdr_aces_filmic_channel(r),
            hdr_aces_filmic_channel(g),
            hdr_aces_filmic_channel(b),
        ],
        HdrToneMapOp::AgX => hdr_agx_tone_map([r, g, b]),
        HdrToneMapOp::KhronosPbrNeutral => hdr_khronos_pbr_neutral([r, g, b]),
        HdrToneMapOp::ReinhardExtended => hdr_reinhard_extended([r, g, b], reinhard_white_point),
    }
}

fn hdr_reconstruct_normal_z(x_in: f32, y_in: f32, is_signed: bool, flip_green: bool) -> [f32; 3] {
    let x_raw = if x_in.is_finite() { x_in } else { 0.0 };
    let y_raw = if y_in.is_finite() { y_in } else { 0.0 };
    let nx = if is_signed {
        x_raw.clamp(-1.0, 1.0)
    } else {
        (x_raw * 2.0 - 1.0).clamp(-1.0, 1.0)
    };
    let mut ny = if is_signed {
        y_raw.clamp(-1.0, 1.0)
    } else {
        (y_raw * 2.0 - 1.0).clamp(-1.0, 1.0)
    };
    if flip_green {
        ny = -ny;
    }
    let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
    let len = (nx * nx + ny * ny + nz * nz).sqrt();
    if len > 1.0e-6 {
        [nx / len, ny / len, nz / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

#[inline]
fn hdr_encode_display_channel(v: f32, srgb_output: bool, gamma: f32) -> f32 {
    let clamped = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let has_gamma = gamma.is_finite() && gamma > 1.0e-3 && (gamma - 1.0).abs() > 1.0e-4;
    let adjusted = if has_gamma {
        if clamped <= 0.0 {
            0.0
        } else {
            clamped.powf(1.0 / gamma.max(1.0e-4)).clamp(0.0, 1.0)
        }
    } else {
        clamped
    };
    if srgb_output {
        hdr_linear_to_srgb(adjusted)
    } else {
        adjusted
    }
}

impl HdrInspectorParams {
    /// 将高级参数打包为 64B [`crate::data::GpuInspectorParams`]，直接写入帧级 BDA 缓冲。
    #[must_use]
    pub const fn to_gpu_params(&self) -> crate::data::GpuInspectorParams {
        let mut flags = 0u32;
        if self.srgb_output {
            flags |= crate::data::INSPECTOR_FLAG_SRGB_OUTPUT;
        }
        if self.source_srgb {
            flags |= crate::data::INSPECTOR_FLAG_SOURCE_SRGB;
        }
        if self.range_enabled {
            flags |= crate::data::INSPECTOR_FLAG_RANGE_ENABLED;
        }
        if self.snorm_remap {
            flags |= crate::data::INSPECTOR_FLAG_SNORM_REMAP;
        }
        if self.flip_normal_green {
            flags |= crate::data::INSPECTOR_FLAG_FLIP_NORMAL_GREEN;
        }
        if self.diagnostics.enabled {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_ENABLED;
        }
        if self.diagnostics.highlight_nan {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_NAN;
        }
        if self.diagnostics.highlight_inf {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_INF;
        }
        if self.diagnostics.highlight_negative {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_NEGATIVE;
        }
        if self.diagnostics.highlight_overexposed {
            flags |= crate::data::INSPECTOR_FLAG_DIAG_OVEREXPOSED;
        }

        crate::data::GpuInspectorParams {
            tone_map_op: self.tone_map as u32,
            channel_mode: self.channel_mode as u32,
            alpha_mode: self.alpha_mode as u32,
            normal_mode: self.normal_mode as u32,
            exposure_ev: self.exposure_ev,
            gamma: self.gamma,
            reinhard_white_point: self.reinhard_white_point,
            mip_level: self.mip_level,
            range_min: self.range_min,
            range_max: self.range_max,
            overexposure_threshold: self.diagnostics.overexposure_threshold,
            flags,
            _reserved: [0; 4],
        }
    }

    /// 对单个原始浮点 RGBA 纹素执行与 `uber.frag` 100% 数学一致的 9 步 HDR 检视管线。
    ///
    /// 输出为 sRGB 编码后的 `[0.0, 1.0]` RGBA，可直接与离屏 `*_SRGB` 交换链回读字节逐像素比对。
    #[must_use]
    pub fn evaluate_texel(&self, raw_rgba: [f32; 4], frag_xy: [f32; 2]) -> [f32; 4] {
        // 1. RenderDoc 级硬异常诊断叠加（NaN / ±Inf / 负值），优先覆写高对比警示色。
        let threshold = if self.diagnostics.overexposure_threshold.is_finite() {
            self.diagnostics.overexposure_threshold
        } else {
            1.0
        };
        let mut is_nan = false;
        let mut is_inf = false;
        let mut is_negative = false;
        let mut is_overexposed = false;
        for (idx, &v) in raw_rgba.iter().enumerate() {
            if v.is_nan() {
                is_nan = true;
            } else if v.is_infinite() {
                is_inf = true;
            } else if idx < 3 {
                if v < 0.0 {
                    is_negative = true;
                }
                if v > threshold {
                    is_overexposed = true;
                }
            }
        }
        if self.diagnostics.enabled {
            if self.diagnostics.highlight_nan && is_nan {
                return [1.0, 0.0, 1.0, 1.0];
            }
            if self.diagnostics.highlight_inf && is_inf {
                return [0.0, 1.0, 1.0, 1.0];
            }
            if self.diagnostics.highlight_negative && is_negative {
                return [72.0 / 255.0, 48.0 / 255.0, 1.0, 1.0];
            }
        }

        // 2. 法线贴图 Z 轴重建模式（双通道切线空间法线可视化，直出显示域 [0, 1]）。
        if self.normal_mode != HdrNormalMode::None {
            let (x_ch, y_ch) = match self.normal_mode {
                HdrNormalMode::RgReconstructZ => (raw_rgba[0], raw_rgba[1]),
                HdrNormalMode::Dxt5nm => (raw_rgba[3], raw_rgba[1]),
                HdrNormalMode::None => (0.0, 0.0),
            };
            let n = hdr_reconstruct_normal_z(x_ch, y_ch, self.snorm_remap, self.flip_normal_green);
            let disp = [n[0] * 0.5 + 0.5, n[1] * 0.5 + 0.5, n[2] * 0.5 + 0.5];
            return match self.channel_mode {
                HdrChannelMode::Rgba | HdrChannelMode::Rgb => [disp[0], disp[1], disp[2], 1.0],
                HdrChannelMode::Red => [disp[0], disp[0], disp[0], 1.0],
                HdrChannelMode::Green => [disp[1], disp[1], disp[1], 1.0],
                HdrChannelMode::Blue => [disp[2], disp[2], disp[2], 1.0],
                HdrChannelMode::Alpha => [1.0, 1.0, 1.0, 1.0],
                HdrChannelMode::Luma => {
                    let l = hdr_rec709_luma(disp).clamp(0.0, 1.0);
                    [l, l, l, 1.0]
                }
            };
        }

        // 3. 源数据空间归一化：若源数据标记为 sRGB 编码，先还原至线性空间。
        let mut rgb = if self.source_srgb {
            [
                hdr_srgb_to_linear(raw_rgba[0]),
                hdr_srgb_to_linear(raw_rgba[1]),
                hdr_srgb_to_linear(raw_rgba[2]),
            ]
        } else {
            [raw_rgba[0], raw_rgba[1], raw_rgba[2]]
        };
        let mut alpha = if raw_rgba[3].is_finite() {
            raw_rgba[3].clamp(0.0, 1.0)
        } else {
            1.0
        };

        // 4. Alpha 语义处理（在线性空间执行反预乘或强制不透明）。
        match self.alpha_mode {
            HdrAlphaMode::Opaque => {
                alpha = 1.0;
            }
            HdrAlphaMode::Premultiplied => {
                if alpha > 1.0e-5 {
                    let inv_a = 1.0 / alpha;
                    rgb[0] *= inv_a;
                    rgb[1] *= inv_a;
                    rgb[2] *= inv_a;
                } else {
                    rgb = [0.0, 0.0, 0.0];
                }
            }
            HdrAlphaMode::Straight => {}
        }

        // 5. SNORM [-1, 1] -> [0, 1] 偏置重映射。
        if self.snorm_remap {
            rgb = [rgb[0] * 0.5 + 0.5, rgb[1] * 0.5 + 0.5, rgb[2] * 0.5 + 0.5];
        }

        // 6. 值域映射（Range Control）[range_min, range_max] -> [0, 1]。
        if self.range_enabled {
            let span = self.range_max - self.range_min;
            if span.is_finite() && span.abs() > 1.0e-7 {
                let inv_span = 1.0 / span;
                rgb = [
                    (rgb[0] - self.range_min) * inv_span,
                    (rgb[1] - self.range_min) * inv_span,
                    (rgb[2] - self.range_min) * inv_span,
                ];
            }
        }

        // 7. 曝光 EV 乘法（2^EV）。
        let ev = self
            .exposure_ev
            .clamp(HDR_EXPOSURE_EV_MIN, HDR_EXPOSURE_EV_MAX);
        let exposure_scale = if ev.abs() > 1.0e-6 { ev.exp2() } else { 1.0 };
        rgb = [
            rgb[0] * exposure_scale,
            rgb[1] * exposure_scale,
            rgb[2] * exposure_scale,
        ];

        // 8. 通道隔离、HDR 色调映射与输出曲线编码。
        let mut out = match self.channel_mode {
            HdrChannelMode::Alpha => [alpha, alpha, alpha, 1.0],
            HdrChannelMode::Rgba => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                [
                    hdr_encode_display_channel(tm[0], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[1], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[2], self.srgb_output, self.gamma),
                    alpha,
                ]
            }
            HdrChannelMode::Rgb => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                [
                    hdr_encode_display_channel(tm[0], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[1], self.srgb_output, self.gamma),
                    hdr_encode_display_channel(tm[2], self.srgb_output, self.gamma),
                    1.0,
                ]
            }
            HdrChannelMode::Red => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let v = hdr_encode_display_channel(tm[0], self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
            HdrChannelMode::Green => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let v = hdr_encode_display_channel(tm[1], self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
            HdrChannelMode::Blue => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let v = hdr_encode_display_channel(tm[2], self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
            HdrChannelMode::Luma => {
                let tm = hdr_apply_tone_map(rgb, self.tone_map, self.reinhard_white_point);
                let l = hdr_rec709_luma(tm);
                let v = hdr_encode_display_channel(l, self.srgb_output, self.gamma);
                [v, v, v, 1.0]
            }
        };

        // 9. HDR 过曝（> threshold）屏幕空间斜纹斑马纹叠加。
        if self.diagnostics.enabled && self.diagnostics.highlight_overexposed && is_overexposed {
            let px = frag_xy[0].floor() as i32;
            let py = frag_xy[1].floor() as i32;
            let stripe = ((px.wrapping_add(py)).div_euclid(4) & 1) == 0;
            if stripe {
                out = [1.0, 72.0 / 255.0, 24.0 / 255.0, 1.0];
            } else {
                out = [out[0] * 0.55, out[1] * 0.55, out[2] * 0.55, 1.0];
            }
        }

        out
    }
}

/// 已导入的外部共享纹理句柄包（持有 `VkImage`、`VkDeviceMemory`、`VkImageView` 与分配的 Bindless 槽位）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImportedExternalTexture {
    /// 分配的 Bindless 纹理槽位（`48..560`）。
    pub bindless_slot: u32,
    /// 导入的 Vulkan 图像句柄。
    pub image: ash::vk::Image,
    /// 导入的外部设备内存句柄。
    pub memory: ash::vk::DeviceMemory,
    /// 供着色器采样的图像视图。
    pub view: ash::vk::ImageView,
    /// 像素尺寸 `(width, height)`。
    pub extent: (u32, u32),
}

/// 物理设备对指定 `VkFormat` 的最优平铺采样能力探测结果。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SampledFormatSupport {
    /// 是否支持 `VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT`（`OPTIMAL` 平铺）。
    pub sampled_image: bool,
    /// 是否支持 `VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT`（`OPTIMAL` 平铺）。
    pub linear_filter: bool,
    /// 该格式是否属于深度 / 深度模板格式（采样视图需使用 `VK_IMAGE_ASPECT_DEPTH_BIT` 且强制 `NEAREST`）。
    pub is_depth: bool,
    /// 该格式是否属于硬件 sRGB 解码格式（采样后返回线性光）。
    pub is_srgb: bool,
}

impl SampledFormatSupport {
    /// 由 `vkGetPhysicalDeviceFormatProperties` 结果与格式元数据构造采样能力快照。
    #[must_use]
    pub const fn from_vk_properties(
        format: ash::vk::Format,
        props: ash::vk::FormatProperties,
    ) -> Self {
        let optimal = props.optimal_tiling_features;
        let is_depth = is_depth_format(format);
        let sampled_image =
            (optimal.as_raw() & ash::vk::FormatFeatureFlags::SAMPLED_IMAGE.as_raw()) != 0;
        let linear_filter = !is_depth
            && (optimal.as_raw()
                & ash::vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR.as_raw())
                != 0;
        Self {
            sampled_image,
            linear_filter,
            is_depth,
            is_srgb: is_srgb_format(format),
        }
    }

    /// 返回该格式创建采样 `VkImageView` 时应使用的图像方面标志。
    #[must_use]
    pub const fn aspect_mask(self) -> ash::vk::ImageAspectFlags {
        if self.is_depth {
            ash::vk::ImageAspectFlags::DEPTH
        } else {
            ash::vk::ImageAspectFlags::COLOR
        }
    }
}

/// 判断给定 `VkFormat` 是否为深度或深度模板格式。
#[must_use]
pub const fn is_depth_format(format: ash::vk::Format) -> bool {
    matches!(
        format,
        ash::vk::Format::D16_UNORM
            | ash::vk::Format::X8_D24_UNORM_PACK32
            | ash::vk::Format::D32_SFLOAT
            | ash::vk::Format::D16_UNORM_S8_UINT
            | ash::vk::Format::D24_UNORM_S8_UINT
            | ash::vk::Format::D32_SFLOAT_S8_UINT
    )
}

/// 判断给定 `VkFormat` 是否为硬件自动 sRGB 解码格式。
#[must_use]
pub const fn is_srgb_format(format: ash::vk::Format) -> bool {
    matches!(
        format,
        ash::vk::Format::R8_SRGB
            | ash::vk::Format::R8G8_SRGB
            | ash::vk::Format::R8G8B8_SRGB
            | ash::vk::Format::B8G8R8_SRGB
            | ash::vk::Format::R8G8B8A8_SRGB
            | ash::vk::Format::B8G8R8A8_SRGB
            | ash::vk::Format::A8B8G8R8_SRGB_PACK32
            | ash::vk::Format::BC1_RGB_SRGB_BLOCK
            | ash::vk::Format::BC1_RGBA_SRGB_BLOCK
            | ash::vk::Format::BC2_SRGB_BLOCK
            | ash::vk::Format::BC3_SRGB_BLOCK
            | ash::vk::Format::BC7_SRGB_BLOCK
            | ash::vk::Format::ETC2_R8G8B8_SRGB_BLOCK
            | ash::vk::Format::ETC2_R8G8B8A1_SRGB_BLOCK
            | ash::vk::Format::ETC2_R8G8B8A8_SRGB_BLOCK
            | ash::vk::Format::ASTC_4X4_SRGB_BLOCK
            | ash::vk::Format::ASTC_5X4_SRGB_BLOCK
            | ash::vk::Format::ASTC_5X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_6X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_6X6_SRGB_BLOCK
            | ash::vk::Format::ASTC_8X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_8X6_SRGB_BLOCK
            | ash::vk::Format::ASTC_8X8_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X5_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X6_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X8_SRGB_BLOCK
            | ash::vk::Format::ASTC_10X10_SRGB_BLOCK
            | ash::vk::Format::ASTC_12X10_SRGB_BLOCK
            | ash::vk::Format::ASTC_12X12_SRGB_BLOCK
    )
}

/// 返回给定格式用于采样视图时的 `VkImageAspectFlags`（深度格式为 `DEPTH`，其余为 `COLOR`）。
#[must_use]
pub const fn image_aspect_for_sampled_format(format: ash::vk::Format) -> ash::vk::ImageAspectFlags {
    if is_depth_format(format) {
        ash::vk::ImageAspectFlags::DEPTH
    } else {
        ash::vk::ImageAspectFlags::COLOR
    }
}

/// 共享外部显存堆缓存的唯一租约编号（消除同 `heap_cache_key` 驱逐后重建的 ABA 风险）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeapLeaseId(pub u64);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct HeapLeaseEntry<M> {
    key: u64,
    memory: M,
    allocation_size: u64,
    ref_count: usize,
    evicted: bool,
}

/// 基于 `heap_cache_key: u64` 的共享外部 `VkDeviceMemory` 引用计数缓存。
///
/// * 多个同堆外部图像通过 `acquire_or_insert` 共享同一底层 `VkDeviceMemory` 并递增引用计数；
/// * 调用 `evict_heaps(keys)` 时：引用计数为 `0` 的条目立即出表返回以供释放，仍被在飞图像引用
///   的条目仅标记为已驱逐，待最后一帧延迟销毁队列调用 `release_lease` 归零后安全释放；
/// * 泛型参数 `M` 默认 `ash::vk::DeviceMemory`，便于在纯 CPU 单元测试中完整验证引用计数与驱逐契约。
#[derive(Debug)]
pub struct ExternalHeapCache<M = ash::vk::DeviceMemory> {
    active_keys: std::collections::HashMap<u64, HeapLeaseId>,
    leases: std::collections::HashMap<HeapLeaseId, HeapLeaseEntry<M>>,
    next_lease_id: u64,
}

impl<M> Default for ExternalHeapCache<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> ExternalHeapCache<M> {
    /// 创建空的共享外部显存堆缓存。
    #[must_use]
    pub fn new() -> Self {
        Self {
            active_keys: std::collections::HashMap::new(),
            leases: std::collections::HashMap::new(),
            next_lease_id: 1,
        }
    }

    /// 当前活跃索引中的共享堆键数量（不含已驱逐但仍在飞等待释放的旧租约）。
    #[must_use]
    pub fn active_key_count(&self) -> usize {
        self.active_keys.len()
    }

    /// 当前尚未释放底层显存的租约总数（含已驱逐但仍有在飞引用的租约）。
    #[must_use]
    pub fn live_lease_count(&self) -> usize {
        self.leases.len()
    }

    /// 查询指定租约当前的引用计数。
    #[must_use]
    pub fn lease_ref_count(&self, lease_id: HeapLeaseId) -> Option<usize> {
        self.leases.get(&lease_id).map(|e| e.ref_count)
    }

    /// 查询指定 `heap_cache_key` 当前活跃租约的引用计数。
    #[must_use]
    pub fn key_ref_count(&self, key: u64) -> Option<usize> {
        let lease_id = self.active_keys.get(&key).copied()?;
        self.lease_ref_count(lease_id)
    }

    /// 查询指定 `heap_cache_key` 当前活跃租约记录的共享堆分配大小（字节）。
    #[must_use]
    pub fn key_allocation_size(&self, key: u64) -> Option<u64> {
        let lease_id = self.active_keys.get(&key).copied()?;
        self.leases.get(&lease_id).map(|e| e.allocation_size)
    }

    /// 当前所有存活租约估算的共享堆总字节数。
    #[must_use]
    pub fn cached_bytes(&self) -> u64 {
        self.leases
            .values()
            .fold(0u64, |acc, e| acc.saturating_add(e.allocation_size))
    }

    /// 按 `key` 复用或创建共享显存租约并递增引用计数。
    pub fn acquire_or_insert<E>(
        &mut self,
        key: u64,
        create: impl FnOnce() -> Result<(M, u64), E>,
    ) -> Result<(HeapLeaseId, M), E>
    where
        M: Copy,
    {
        if let Some(&lease_id) = self.active_keys.get(&key)
            && let Some(entry) = self.leases.get_mut(&lease_id)
        {
            entry.ref_count = entry.ref_count.saturating_add(1);
            return Ok((lease_id, entry.memory));
        }

        let (memory, allocation_size) = create()?;
        let lease_id = HeapLeaseId(self.next_lease_id);
        self.next_lease_id = self.next_lease_id.wrapping_add(1).max(1);
        self.leases.insert(
            lease_id,
            HeapLeaseEntry {
                key,
                memory,
                allocation_size,
                ref_count: 1,
                evicted: false,
            },
        );
        self.active_keys.insert(key, lease_id);
        Ok((lease_id, memory))
    }

    /// 释放一个图像对指定共享堆租约的引用；若该租约已被驱逐且引用计数归零，返回底层显存以供释放。
    pub fn release_lease(&mut self, lease_id: HeapLeaseId) -> Option<M> {
        let should_remove = {
            let entry = self.leases.get_mut(&lease_id)?;
            entry.ref_count = entry.ref_count.saturating_sub(1);
            entry.ref_count == 0 && entry.evicted
        };
        if should_remove {
            self.leases.remove(&lease_id).map(|e| e.memory)
        } else {
            None
        }
    }

    /// 显式驱逐指定的共享堆缓存键列表。
    ///
    /// * 引用计数已归零的堆会立即移除并在返回列表中交回底层显存句柄；
    /// * 仍被在飞图像引用的堆会从活跃索引解绑并标记 `evicted = true`，待最后一次 `release_lease` 回收。
    pub fn evict_heaps(&mut self, keys: &[u64]) -> Vec<M> {
        let mut ready_to_free = Vec::new();
        for &key in keys {
            let Some(lease_id) = self.active_keys.remove(&key) else {
                continue;
            };
            let free_now = if let Some(entry) = self.leases.get_mut(&lease_id) {
                entry.evicted = true;
                entry.ref_count == 0
            } else {
                false
            };
            if free_now && let Some(entry) = self.leases.remove(&lease_id) {
                ready_to_free.push(entry.memory);
            }
        }
        ready_to_free
    }

    /// 排空并返回全部存活的底层显存句柄（用于设备空闲销毁阶段）。
    pub fn drain_all(&mut self) -> Vec<M> {
        self.active_keys.clear();
        self.leases.drain().map(|(_, entry)| entry.memory).collect()
    }
}

/// 跨进程 / 跨 API（D3D11/D3D12/Vulkan）Win32 NT 显存句柄零拷贝导入辅助器。
#[derive(Debug, Default, Clone, Copy)]
pub struct ExternalMemoryImporter;

impl ExternalMemoryImporter {
    /// 将 [`ExternalMemoryHandleKind`] 映射为 Vulkan `VkExternalMemoryHandleTypeFlags`。
    #[must_use]
    pub const fn vk_handle_type(
        kind: ExternalMemoryHandleKind,
    ) -> ash::vk::ExternalMemoryHandleTypeFlags {
        match kind {
            ExternalMemoryHandleKind::OpaqueWin32 => {
                ash::vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32
            }
            ExternalMemoryHandleKind::OpaqueWin32Kmt => {
                ash::vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32_KMT
            }
            ExternalMemoryHandleKind::D3D11Texture => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE
            }
            ExternalMemoryHandleKind::D3D11TextureKmt => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE_KMT
            }
            ExternalMemoryHandleKind::D3D12Resource => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D12_RESOURCE
            }
            ExternalMemoryHandleKind::D3D12Heap => {
                ash::vk::ExternalMemoryHandleTypeFlags::D3D12_HEAP
            }
        }
    }

    /// 基于物理设备 `vkGetPhysicalDeviceFormatProperties` 动态探测指定 `VkFormat` 的采样与过滤能力。
    #[must_use]
    pub fn probe_sampled_format_support(
        gpu: &crate::device::Gpu,
        format: ash::vk::Format,
    ) -> SampledFormatSupport {
        if format == ash::vk::Format::UNDEFINED {
            return SampledFormatSupport::default();
        }
        // SAFETY: `gpu.physical` 为已初始化的有效物理设备句柄。
        let props = unsafe {
            gpu.instance
                .get_physical_device_format_properties(gpu.physical, format)
        };
        SampledFormatSupport::from_vk_properties(format, props)
    }

    /// 判断指定 `VkFormat` 是否非 `UNDEFINED`（完整采样能力由物理设备动态探测决定）。
    #[must_use]
    pub const fn is_supported_sampled_format(format: ash::vk::Format) -> bool {
        format.as_raw() != ash::vk::Format::UNDEFINED.as_raw()
    }

    /// 校验外部图像描述符并返回对应的 Vulkan 格式与句柄标志。
    pub fn prepare_import(
        desc: &ExternalImageDesc,
    ) -> Result<(ash::vk::Format, ash::vk::ExternalMemoryHandleTypeFlags), &'static str> {
        desc.validate()?;
        let format = ash::vk::Format::from_raw(desc.vk_format_raw);
        let handle_type = Self::vk_handle_type(desc.handle_kind);
        Ok((format, handle_type))
    }

    /// 校验用于 2D 采样的外部图像描述符（仅做静态参数校验，不再硬编码格式白名单）。
    pub fn prepare_sampled_import(
        desc: &ExternalImageDesc,
    ) -> Result<(ash::vk::Format, ash::vk::ExternalMemoryHandleTypeFlags), &'static str> {
        Self::prepare_import(desc)
    }

    /// 结合物理设备 `vkGetPhysicalDeviceFormatProperties` 动态校验外部采样图像格式是否支持
    /// `VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT`。
    ///
    /// # Errors
    /// 当描述符非法或物理设备不支持该格式的 `SAMPLED_IMAGE` 最优平铺采样时返回 [`crate::device::GpuError::InvalidArgument`]。
    pub fn prepare_sampled_import_for_gpu(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
    ) -> Result<
        (
            ash::vk::Format,
            ash::vk::ExternalMemoryHandleTypeFlags,
            SampledFormatSupport,
        ),
        crate::device::GpuError,
    > {
        let (format, handle_type) = Self::prepare_import(desc)
            .map_err(|msg| crate::device::GpuError::InvalidArgument(msg.to_string()))?;
        let support = Self::probe_sampled_format_support(gpu, format);
        if !support.sampled_image {
            return Err(crate::device::GpuError::InvalidArgument(format!(
                "physical device does not support OPTIMAL SAMPLED_IMAGE for external format {format:?}"
            )));
        }
        Ok((format, handle_type, support))
    }

    /// 通过 `VK_KHR_external_semaphore_win32` 导入外部 Win32 信号量句柄。
    ///
    /// # Errors
    /// 非 Windows 平台或设备未启用 `VK_KHR_external_semaphore_win32` 时返回
    /// [`crate::device::GpuError::UnsupportedFeatures`]；句柄非法或导入失败时返回对应 [`crate::device::GpuError`]。
    #[cfg(windows)]
    pub fn import_win32_semaphore(
        gpu: &crate::device::Gpu,
        desc: &ExternalSemaphoreDesc,
    ) -> Result<ImportedExternalSemaphore, crate::device::GpuError> {
        use crate::device::GpuError;
        use ash::vk;

        if !gpu.features.external_semaphore_win32 {
            return Err(GpuError::UnsupportedFeatures(vec![
                "VK_KHR_external_semaphore_win32",
            ]));
        }
        desc.validate()
            .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;

        // SAFETY: 已校验 `VK_KHR_external_semaphore_win32` 扩展已启用且句柄非空，
        // 若导入失败立即销毁刚创建的信号量避免泄漏。
        unsafe {
            let semaphore = gpu
                .device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(GpuError::from)?;
            let ext_sem =
                ash::khr::external_semaphore_win32::Device::new(&gpu.instance, &gpu.device);
            let flags = if desc.temporary {
                vk::SemaphoreImportFlags::TEMPORARY
            } else {
                vk::SemaphoreImportFlags::empty()
            };
            let import_info = vk::ImportSemaphoreWin32HandleInfoKHR::default()
                .semaphore(semaphore)
                .flags(flags)
                .handle_type(desc.handle_kind.vk_handle_type())
                .handle(desc.raw_handle as vk::HANDLE);
            if let Err(err) = ext_sem.import_semaphore_win32_handle(&import_info) {
                gpu.device.destroy_semaphore(semaphore, None);
                return Err(GpuError::from(err));
            }
            Ok(ImportedExternalSemaphore {
                semaphore,
                handle_kind: desc.handle_kind,
            })
        }
    }

    /// 非 Windows 平台不支持 Win32 外部信号量导入，返回结构化不支持错误。
    ///
    /// # Errors
    /// 恒返回 [`crate::device::GpuError::UnsupportedFeatures`]。
    #[cfg(not(windows))]
    pub fn import_win32_semaphore(
        _gpu: &crate::device::Gpu,
        _desc: &ExternalSemaphoreDesc,
    ) -> Result<ImportedExternalSemaphore, crate::device::GpuError> {
        Err(crate::device::GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_semaphore_win32",
        ]))
    }

    /// 通用 Win32 `VK_KHR_external_memory_win32` 图像与显存零拷贝导入辅助（供视频多平面与 2D 外部纹理共用）。
    #[cfg(windows)]
    pub(crate) fn import_win32_image_and_memory(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
        image_flags: ash::vk::ImageCreateFlags,
        usage: ash::vk::ImageUsageFlags,
    ) -> Result<RawImportedWin32Image, crate::device::GpuError> {
        use crate::device::GpuError;
        use ash::vk;

        if !gpu.features.external_memory_win32 {
            return Err(GpuError::UnsupportedFeatures(vec![
                "VK_KHR_external_memory_win32",
            ]));
        }
        let (vk_format, handle_type) =
            Self::prepare_import(desc).map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;

        // SAFETY: 已校验设备启用 `VK_KHR_external_memory_win32` 且描述符参数合法；
        // 导入前先查询物理设备外部图像格式支持与尺寸上限，失败时完整回滚已创建对象。
        unsafe {
            let merged_flags = image_flags | desc.resolved_vk_image_flags();
            let merged_usage = usage | vk::ImageUsageFlags::from_raw(desc.vk_usage_flags_raw);
            let image_type = desc.resolved_vk_image_type();
            let tiling = desc.resolved_vk_tiling();
            let samples = desc.resolved_vk_samples();
            let mut ext_fmt_info =
                vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle_type);
            let fmt_info = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(vk_format)
                .ty(image_type)
                .tiling(tiling)
                .usage(merged_usage)
                .flags(merged_flags)
                .push_next(&mut ext_fmt_info);
            let mut ext_fmt_props = vk::ExternalImageFormatProperties::default();
            let mut fmt_props = vk::ImageFormatProperties2::default().push_next(&mut ext_fmt_props);
            if let Err(err) = gpu.instance.get_physical_device_image_format_properties2(
                gpu.physical,
                &fmt_info,
                &mut fmt_props,
            ) {
                return Err(GpuError::InvalidArgument(format!(
                    "physical device does not support importing external format {vk_format:?} ({handle_type:?}): {err:?}"
                )));
            }
            let max_extent = fmt_props.image_format_properties.max_extent;
            let max_mips = fmt_props.image_format_properties.max_mip_levels;
            let max_layers = fmt_props.image_format_properties.max_array_layers;
            let ext_features = ext_fmt_props
                .external_memory_properties
                .external_memory_features;
            if !ext_features.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE) {
                return Err(GpuError::InvalidArgument(format!(
                    "external format {vk_format:?} ({handle_type:?}) lacks IMPORTABLE feature"
                )));
            }
            if desc.width > max_extent.width || desc.height > max_extent.height {
                return Err(GpuError::InvalidArgument(format!(
                    "external image extent {}x{} exceeds driver limit {}x{}",
                    desc.width, desc.height, max_extent.width, max_extent.height
                )));
            }
            if desc.mip_levels > max_mips {
                return Err(GpuError::InvalidArgument(format!(
                    "external image mip_levels {} exceeds driver limit {max_mips}",
                    desc.mip_levels
                )));
            }
            if desc.array_layers > max_layers {
                return Err(GpuError::InvalidArgument(format!(
                    "external image array_layers {} exceeds driver limit {max_layers}",
                    desc.array_layers
                )));
            }

            let device = &gpu.device;
            let mut ext_image_info =
                vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .flags(merged_flags)
                        .image_type(image_type)
                        .format(vk_format)
                        .extent(vk::Extent3D {
                            width: desc.width,
                            height: desc.height,
                            depth: 1,
                        })
                        .mip_levels(desc.mip_levels)
                        .array_layers(desc.array_layers)
                        .samples(samples)
                        .tiling(tiling)
                        .usage(merged_usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED)
                        .push_next(&mut ext_image_info),
                    None,
                )
                .map_err(GpuError::from)?;

            let requirements = device.get_image_memory_requirements(image);
            if desc.memory_offset > 0
                && requirements.alignment > 0
                && desc.memory_offset % requirements.alignment != 0
            {
                device.destroy_image(image, None);
                return Err(GpuError::InvalidArgument(format!(
                    "external memory_offset {} is not aligned to required alignment {}",
                    desc.memory_offset, requirements.alignment
                )));
            }
            let mut allowed_type_bits = requirements.memory_type_bits;
            let is_opaque = matches!(
                handle_type,
                vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32
                    | vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32_KMT
            );
            if !is_opaque {
                let ext_win32 = ash::khr::external_memory_win32::Device::new(&gpu.instance, device);
                let mut handle_props = vk::MemoryWin32HandlePropertiesKHR::default();
                if let Err(err) = ext_win32.get_memory_win32_handle_properties(
                    handle_type,
                    desc.raw_handle as vk::HANDLE,
                    &mut handle_props,
                ) {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
                allowed_type_bits &= handle_props.memory_type_bits;
            }
            let Some(type_index) = gpu.external_memory_type_index_for_bits(allowed_type_bits)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no driver-compatible memory type for imported Win32 external image".into(),
                ));
            };

            let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
                .handle_type(handle_type)
                .handle(desc.raw_handle as vk::HANDLE);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let alloc_size = requirements
                .size
                .saturating_add(desc.memory_offset)
                .max(desc.allocation_size);
            let mut alloc_info = vk::MemoryAllocateInfo::default()
                .allocation_size(alloc_size)
                .memory_type_index(type_index)
                .push_next(&mut import_win32);
            if desc.should_use_dedicated_allocation() {
                alloc_info = alloc_info.push_next(&mut dedicated);
            }

            let memory = match device.allocate_memory(&alloc_info, None) {
                Ok(mem) => mem,
                Err(err) => {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
            };
            if let Err(err) = device.bind_image_memory(image, memory, desc.memory_offset) {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
                return Err(GpuError::from(err));
            }

            Ok(RawImportedWin32Image {
                image,
                memory,
                vk_format,
            })
        }
    }

    /// 非 Windows 平台不支持 Win32 外部显存导入，返回明确的不支持错误。
    #[cfg(not(windows))]
    #[expect(
        dead_code,
        reason = "Keep unified internal signature on non-Windows for cfg callers"
    )]
    pub(crate) fn import_win32_image_and_memory(
        _gpu: &crate::device::Gpu,
        _desc: &ExternalImageDesc,
        _image_flags: ash::vk::ImageCreateFlags,
        _usage: ash::vk::ImageUsageFlags,
    ) -> Result<RawImportedWin32Image, crate::device::GpuError> {
        Err(crate::device::GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_memory_win32",
        ]))
    }

    /// 非阻塞导入 Win32 外部采样图像（支持 `memory_offset`、`heap_cache_key` 共享堆复用与动态格式探测），
    /// 不调用 `begin_single_time` / `end_single_time` / `queue_wait_idle`，布局过渡交由帧初命令缓冲区录制。
    #[cfg(windows)]
    pub(crate) fn import_win32_sampled_image_non_blocking(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
        heap_cache: &mut ExternalHeapCache,
    ) -> Result<ImportedNonBlockingWin32Image, crate::device::GpuError> {
        use crate::device::GpuError;
        use ash::vk;

        if !gpu.features.external_memory_win32 {
            return Err(GpuError::UnsupportedFeatures(vec![
                "VK_KHR_external_memory_win32",
            ]));
        }
        let (vk_format, handle_type, support) = Self::prepare_sampled_import_for_gpu(gpu, desc)?;

        // SAFETY: 已校验扩展、格式采样特性与描述符；任一步骤失败均完整回滚图像与堆引用。
        unsafe {
            let image_flags = desc.resolved_vk_image_flags();
            let usage = desc.resolved_vk_usage_flags() | vk::ImageUsageFlags::SAMPLED;
            let image_type = desc.resolved_vk_image_type();
            let tiling = desc.resolved_vk_tiling();
            let samples = desc.resolved_vk_samples();
            let mut ext_fmt_info =
                vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle_type);
            let fmt_info = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(vk_format)
                .ty(image_type)
                .tiling(tiling)
                .usage(usage)
                .flags(image_flags)
                .push_next(&mut ext_fmt_info);
            let mut ext_fmt_props = vk::ExternalImageFormatProperties::default();
            let mut fmt_props = vk::ImageFormatProperties2::default().push_next(&mut ext_fmt_props);
            if let Err(err) = gpu.instance.get_physical_device_image_format_properties2(
                gpu.physical,
                &fmt_info,
                &mut fmt_props,
            ) {
                return Err(GpuError::InvalidArgument(format!(
                    "physical device does not support importing external format {vk_format:?} ({handle_type:?}): {err:?}"
                )));
            }
            let max_extent = fmt_props.image_format_properties.max_extent;
            let max_mips = fmt_props.image_format_properties.max_mip_levels;
            let max_layers = fmt_props.image_format_properties.max_array_layers;
            let ext_features = ext_fmt_props
                .external_memory_properties
                .external_memory_features;
            if !ext_features.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE) {
                return Err(GpuError::InvalidArgument(format!(
                    "external format {vk_format:?} ({handle_type:?}) lacks IMPORTABLE feature"
                )));
            }
            if desc.width > max_extent.width || desc.height > max_extent.height {
                return Err(GpuError::InvalidArgument(format!(
                    "external image extent {}x{} exceeds driver limit {}x{}",
                    desc.width, desc.height, max_extent.width, max_extent.height
                )));
            }
            if desc.mip_levels > max_mips || desc.array_layers > max_layers {
                return Err(GpuError::InvalidArgument(format!(
                    "external image mips/layers {}/{} exceed driver limit {max_mips}/{max_layers}",
                    desc.mip_levels, desc.array_layers
                )));
            }

            let device = &gpu.device;
            let mut ext_image_info =
                vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .flags(image_flags)
                        .image_type(image_type)
                        .format(vk_format)
                        .extent(vk::Extent3D {
                            width: desc.width,
                            height: desc.height,
                            depth: 1,
                        })
                        .mip_levels(desc.mip_levels)
                        .array_layers(desc.array_layers)
                        .samples(samples)
                        .tiling(tiling)
                        .usage(usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED)
                        .push_next(&mut ext_image_info),
                    None,
                )
                .map_err(GpuError::from)?;

            let requirements = device.get_image_memory_requirements(image);
            if desc.memory_offset > 0
                && requirements.alignment > 0
                && desc.memory_offset % requirements.alignment != 0
            {
                device.destroy_image(image, None);
                return Err(GpuError::InvalidArgument(format!(
                    "external memory_offset {} is not aligned to required alignment {}",
                    desc.memory_offset, requirements.alignment
                )));
            }

            let mut allowed_type_bits = requirements.memory_type_bits;
            let is_opaque = matches!(
                handle_type,
                vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32
                    | vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32_KMT
            );
            if !is_opaque {
                let ext_win32 = ash::khr::external_memory_win32::Device::new(&gpu.instance, device);
                let mut handle_props = vk::MemoryWin32HandlePropertiesKHR::default();
                if let Err(err) = ext_win32.get_memory_win32_handle_properties(
                    handle_type,
                    desc.raw_handle as vk::HANDLE,
                    &mut handle_props,
                ) {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
                allowed_type_bits &= handle_props.memory_type_bits;
            }
            let Some(type_index) = gpu.external_memory_type_index_for_bits(allowed_type_bits)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no driver-compatible memory type for imported Win32 external image".into(),
                ));
            };

            let required_end = requirements.size.saturating_add(desc.memory_offset);
            let alloc_size = required_end.max(desc.allocation_size);

            let (memory, heap_lease) = if let Some(cache_key) = desc.heap_cache_key {
                if let Some(cached_size) = heap_cache.key_allocation_size(cache_key)
                    && (desc.memory_offset >= cached_size
                        || required_end > cached_size
                        || desc.allocation_size > cached_size)
                {
                    device.destroy_image(image, None);
                    return Err(GpuError::InvalidArgument(format!(
                        "external heap cache key {cache_key:#x} has size {cached_size} bytes, \
                         insufficient for offset {} + image size {} (desc allocation_size {})",
                        desc.memory_offset, requirements.size, desc.allocation_size
                    )));
                }
                match heap_cache.acquire_or_insert(cache_key, || {
                    let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
                        .handle_type(handle_type)
                        .handle(desc.raw_handle as vk::HANDLE);
                    let alloc_info = vk::MemoryAllocateInfo::default()
                        .allocation_size(alloc_size)
                        .memory_type_index(type_index)
                        .push_next(&mut import_win32);
                    let mem = device
                        .allocate_memory(&alloc_info, None)
                        .map_err(GpuError::from)?;
                    Ok((mem, alloc_size))
                }) {
                    Ok((lease_id, mem)) => (mem, Some(lease_id)),
                    Err(err) => {
                        device.destroy_image(image, None);
                        return Err(err);
                    }
                }
            } else {
                let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
                    .handle_type(handle_type)
                    .handle(desc.raw_handle as vk::HANDLE);
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
                let mut alloc_info = vk::MemoryAllocateInfo::default()
                    .allocation_size(alloc_size)
                    .memory_type_index(type_index)
                    .push_next(&mut import_win32);
                if desc.should_use_dedicated_allocation() {
                    alloc_info = alloc_info.push_next(&mut dedicated);
                }
                match device.allocate_memory(&alloc_info, None) {
                    Ok(mem) => (mem, None),
                    Err(err) => {
                        device.destroy_image(image, None);
                        return Err(GpuError::from(err));
                    }
                }
            };

            let cleanup_memory =
                |heap_cache: &mut ExternalHeapCache,
                 memory: vk::DeviceMemory,
                 heap_lease: Option<HeapLeaseId>| {
                    if let Some(lease_id) = heap_lease {
                        if let Some(freed) = heap_cache.release_lease(lease_id) {
                            device.free_memory(freed, None);
                        }
                    } else {
                        device.free_memory(memory, None);
                    }
                };

            if let Err(err) = device.bind_image_memory(image, memory, desc.memory_offset) {
                device.destroy_image(image, None);
                cleanup_memory(heap_cache, memory, heap_lease);
                return Err(GpuError::from(err));
            }

            let view = match device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk_format)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(support.aspect_mask())
                            .level_count(desc.mip_levels)
                            .layer_count(1),
                    ),
                None,
            ) {
                Ok(v) => v,
                Err(err) => {
                    device.destroy_image(image, None);
                    cleanup_memory(heap_cache, memory, heap_lease);
                    return Err(GpuError::from(err));
                }
            };

            Ok(ImportedNonBlockingWin32Image {
                image,
                memory,
                heap_lease,
                view,
                support,
                mip_levels: desc.mip_levels,
                array_layers: desc.array_layers,
            })
        }
    }

    /// 非 Windows 平台不支持 Win32 外部显存导入，返回结构化不支持错误。
    #[cfg(not(windows))]
    pub(crate) fn import_win32_sampled_image_non_blocking(
        _gpu: &crate::device::Gpu,
        _desc: &ExternalImageDesc,
        _heap_cache: &mut ExternalHeapCache,
    ) -> Result<ImportedNonBlockingWin32Image, crate::device::GpuError> {
        Err(crate::device::GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_memory_win32",
        ]))
    }

    /// 导入单色采样外部纹理，并在布局过渡提交阶段绑定可选的 Win32 跨 API 同步扩展
    /// （`VK_KHR_win32_keyed_mutex` 或 `VK_KHR_external_semaphore_win32`）。
    #[cfg(windows)]
    pub(crate) fn import_win32_sampled_image_synced(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
        sync: Option<Win32ExternalSyncBinding>,
    ) -> Result<(ash::vk::Image, ash::vk::DeviceMemory, ash::vk::ImageView), crate::device::GpuError>
    {
        use crate::device::GpuError;
        use ash::vk;

        if let Some(binding) = sync {
            binding.check_supported(gpu.win32_external_sync_capabilities())?;
            binding
                .validate()
                .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;
        }
        let (_, _, support) = Self::prepare_sampled_import_for_gpu(gpu, desc)?;

        let raw = Self::import_win32_image_and_memory(
            gpu,
            desc,
            vk::ImageCreateFlags::empty(),
            vk::ImageUsageFlags::SAMPLED,
        )?;
        // SAFETY: `raw.image` 与 `raw.memory` 已成功绑定，失败时立即销毁视图、图像与显存。
        // `u_atlas_rgba[]` 在 `uber.frag` 中为 `sampler2D`，多图层资源仅绑定 slice 0 为 `TYPE_2D`。
        unsafe {
            let view = match gpu.device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(raw.image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(raw.vk_format)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(support.aspect_mask())
                            .level_count(desc.mip_levels)
                            .layer_count(1),
                    ),
                None,
            ) {
                Ok(v) => v,
                Err(err) => {
                    gpu.device.destroy_image(raw.image, None);
                    gpu.device.free_memory(raw.memory, None);
                    return Err(GpuError::from(err));
                }
            };

            let imported_semaphore = match sync {
                Some(Win32ExternalSyncBinding::ExternalSemaphore(sem_desc)) => {
                    match Self::import_win32_semaphore(gpu, &sem_desc) {
                        Ok(sem) => Some(sem),
                        Err(err) => {
                            gpu.device.destroy_image_view(view, None);
                            gpu.device.destroy_image(raw.image, None);
                            gpu.device.free_memory(raw.memory, None);
                            return Err(err);
                        }
                    }
                }
                _ => None,
            };

            let barrier = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                .dst_queue_family_index(gpu.families.graphics)
                .image(raw.image)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(support.aspect_mask())
                        .level_count(desc.mip_levels)
                        .layer_count(desc.array_layers),
                )];
            let cmd = match gpu.begin_single_time() {
                Ok(cmd) => cmd,
                Err(err) => {
                    if let Some(sem) = imported_semaphore {
                        gpu.device.destroy_semaphore(sem.semaphore, None);
                    }
                    gpu.device.destroy_image_view(view, None);
                    gpu.device.destroy_image(raw.image, None);
                    gpu.device.free_memory(raw.memory, None);
                    return Err(err);
                }
            };
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barrier),
            );
            let submit_result = match (sync, imported_semaphore) {
                (Some(Win32ExternalSyncBinding::KeyedMutex(km)), _) => cmd.finish_with_keyed_mutex(
                    raw.memory,
                    km.acquire_key,
                    km.release_key,
                    km.timeout_ms,
                ),
                (Some(Win32ExternalSyncBinding::ExternalSemaphore(_)), Some(sem)) => cmd
                    // 使用 `ALL_COMMANDS` 等待外部信号量，避免 `TOP_OF_PIPE` 布局转换早于生产端完成信号就绪。
                    .finish_with_wait_semaphore(
                        sem.semaphore,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                    ),
                _ => gpu.end_single_time(cmd),
            };
            if let Some(sem) = imported_semaphore {
                gpu.device.destroy_semaphore(sem.semaphore, None);
            }
            if let Err(err) = submit_result {
                gpu.device.destroy_image_view(view, None);
                gpu.device.destroy_image(raw.image, None);
                gpu.device.free_memory(raw.memory, None);
                return Err(err);
            }
            Ok((raw.image, raw.memory, view))
        }
    }
}

/// Win32 外部显存导入的原始 `VkImage` 与 `VkDeviceMemory` 对。
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "Placeholder struct on non-Windows platforms")
)]
pub(crate) struct RawImportedWin32Image {
    pub(crate) image: ash::vk::Image,
    pub(crate) memory: ash::vk::DeviceMemory,
    pub(crate) vk_format: ash::vk::Format,
}

/// 非阻塞导入的 Win32 外部采样图像（可选关联共享堆租约，不占 Bindless 槽位）。
pub(crate) struct ImportedNonBlockingWin32Image {
    pub(crate) image: ash::vk::Image,
    pub(crate) memory: ash::vk::DeviceMemory,
    pub(crate) heap_lease: Option<HeapLeaseId>,
    pub(crate) view: ash::vk::ImageView,
    pub(crate) support: SampledFormatSupport,
    pub(crate) mip_levels: u32,
    pub(crate) array_layers: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_external_slots_allocate_all_256_and_reclaim() {
        let mut slots = ExtendedExternalSlots::new(64);
        assert_eq!(slots.capacity(), EXTENDED_EXTERNAL_SLOTS);
        assert_eq!(slots.used(), 0);

        let mut allocated = Vec::new();
        while let Some(s) = slots.allocate() {
            assert!(slots.owns(s));
            allocated.push(s);
        }
        assert_eq!(allocated.len(), EXTENDED_EXTERNAL_SLOTS as usize);
        assert_eq!(slots.used(), EXTENDED_EXTERNAL_SLOTS);
        assert_eq!(slots.allocate(), None);

        assert!(slots.release(allocated[137]));
        assert!(!slots.release(allocated[137]));
        assert_eq!(slots.used(), EXTENDED_EXTERNAL_SLOTS - 1);
        assert_eq!(slots.allocate(), Some(allocated[137]));
    }

    #[test]
    fn texture_inspector_channel_mask_and_exposure_work() {
        let mut params = TextureInspectorParams {
            channel_mask: ChannelMask::Red,
            exposure: 1.0, // 2^1 = 2x
            ..Default::default()
        };
        let out = params.evaluate_texel([0.25, 0.8, 0.1, 0.5]);
        assert!((out[0] - 0.5).abs() < 1e-5);
        assert_eq!(out[0], out[1]);
        assert_eq!(out[1], out[2]);
        assert_eq!(out[3], 1.0);

        params.channel_mask = ChannelMask::Alpha;
        let alpha_out = params.evaluate_texel([0.25, 0.8, 0.1, 0.4]);
        assert!((alpha_out[0] - 0.4).abs() < 1e-5);
    }

    #[test]
    fn external_image_desc_validates_parameters() {
        let valid = ExternalImageDesc {
            width: 1920,
            height: 1080,
            mip_levels: 1,
            array_layers: 1,
            vk_format_raw: 37,
            handle_kind: ExternalMemoryHandleKind::D3D11Texture,
            raw_handle: 0x1234,
            allocation_size: 1920 * 1080 * 4,
            memory_offset: 0,
            heap_cache_key: None,
            vk_image_flags_raw: 0,
            vk_usage_flags_raw: 0,
            vk_tiling_raw: ash::vk::ImageTiling::OPTIMAL.as_raw(),
            vk_samples_raw: ash::vk::SampleCountFlags::TYPE_1.as_raw(),
            vk_image_type_raw: ash::vk::ImageType::TYPE_2D.as_raw(),
        };
        assert!(valid.validate().is_ok());
        assert!(valid.handle_kind.requires_dedicated_allocation());

        let invalid = ExternalImageDesc {
            raw_handle: 0,
            ..valid
        };
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn texture_inspector_params_builds_gpu_payload() {
        let params = TextureInspectorParams {
            channel_mask: ChannelMask::Rgb,
            exposure: 1.5,
            gamma: 2.2,
            mip_level: 2.0,
            range_min: 0.1,
            range_max: 4.0,
            ..Default::default()
        };
        let payload = params.to_gpu_payload(
            [0.0, 0.0],
            [1.0, 1.0],
            crate::data::ExternalTextureFilter::Nearest,
            crate::pipeline::TextureAddressMode::ClampToEdge,
            true,
        );
        assert!(payload.image_linear_input());
        assert!(payload.image_has_inspector_params());
        assert_ne!(payload.flags & crate::data::IMAGE_FLAG_DISABLE_ALPHA, 0);
        assert_eq!(payload.image_inspector_range(), (0.1, 4.0));
        assert_eq!(payload.image_inspector_exposure(), 1.5);
        assert_eq!(payload.image_inspector_gamma(), 2.2);
        assert_eq!(payload.image_inspector_mip_level(), 2.0);
    }

    #[test]
    fn hdr_inspector_params_to_gpu_params_and_tone_maps_work() {
        let mut params = HdrInspectorParams {
            tone_map: HdrToneMapOp::ReinhardExtended,
            reinhard_white_point: 6.0,
            exposure_ev: 1.5,
            gamma: 2.2,
            srgb_output: true,
            source_srgb: true,
            range_enabled: true,
            range_min: 0.1,
            range_max: 2.5,
            mip_level: 3.0,
            channel_mode: HdrChannelMode::Rgb,
            alpha_mode: HdrAlphaMode::Premultiplied,
            snorm_remap: true,
            normal_mode: HdrNormalMode::Dxt5nm,
            flip_normal_green: true,
            diagnostics: HdrDiagnosticsConfig {
                enabled: true,
                highlight_nan: true,
                highlight_inf: true,
                highlight_negative: true,
                highlight_overexposed: true,
                overexposure_threshold: 1.5,
            },
        };
        let gpu = params.to_gpu_params();
        assert_eq!(
            gpu.tone_map_op,
            crate::data::INSPECTOR_TONEMAP_REINHARD_EXTENDED
        );
        assert_eq!(gpu.channel_mode, crate::data::INSPECTOR_CHANNEL_RGB);
        assert_eq!(gpu.alpha_mode, crate::data::INSPECTOR_ALPHA_PREMULTIPLIED);
        assert_eq!(gpu.normal_mode, crate::data::INSPECTOR_NORMAL_DXT5NM);
        assert_eq!(gpu.exposure_ev, 1.5);
        assert_eq!(gpu.gamma, 2.2);
        assert_eq!(gpu.reinhard_white_point, 6.0);
        assert_eq!(gpu.mip_level, 3.0);
        assert_eq!(gpu.range_min, 0.1);
        assert_eq!(gpu.range_max, 2.5);
        assert_eq!(gpu.overexposure_threshold, 1.5);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_SRGB_OUTPUT, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_SOURCE_SRGB, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_RANGE_ENABLED, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_SNORM_REMAP, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_FLIP_NORMAL_GREEN, 0);
        assert_ne!(gpu.flags & crate::data::INSPECTOR_FLAG_DIAG_ENABLED, 0);

        // 验证 5 种色调映射均在 [0, 1] 有限输出且无 NaN。
        params = HdrInspectorParams::default();
        for op in [
            HdrToneMapOp::Linear,
            HdrToneMapOp::AcesFilmic,
            HdrToneMapOp::AgX,
            HdrToneMapOp::KhronosPbrNeutral,
            HdrToneMapOp::ReinhardExtended,
        ] {
            params.tone_map = op;
            let px = params.evaluate_texel([4.0, 1.5, 0.25, 0.8], [0.5, 0.5]);
            assert!(px.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)));
            assert!((px[3] - 0.8).abs() < 1e-6);
        }
    }

    #[test]
    fn hdr_inspector_diagnostics_and_normal_reconstruction_match_spec() {
        let mut params = HdrInspectorParams {
            diagnostics: HdrDiagnosticsConfig {
                enabled: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            params.evaluate_texel([f32::NAN, 0.5, 0.5, 1.0], [0.5, 0.5]),
            [1.0, 0.0, 1.0, 1.0]
        );
        assert_eq!(
            params.evaluate_texel([f32::INFINITY, 0.5, 0.5, 1.0], [0.5, 0.5]),
            [0.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(
            params.evaluate_texel([-0.25, 0.5, 0.5, 1.0], [0.5, 0.5]),
            [72.0 / 255.0, 48.0 / 255.0, 1.0, 1.0]
        );
        // 过曝斑马纹：奇偶条纹交替。
        let stripe_on = params.evaluate_texel([2.0, 0.5, 0.5, 1.0], [0.5, 0.5]);
        assert_eq!(stripe_on, [1.0, 72.0 / 255.0, 24.0 / 255.0, 1.0]);
        let stripe_off = params.evaluate_texel([2.0, 0.5, 0.5, 1.0], [4.5, 0.5]);
        assert_ne!(stripe_off, stripe_on);
        assert_eq!(stripe_off[3], 1.0);

        // 法线 Z 重建：平面法线 (0.5, 0.5) -> (0, 0, 1) -> (0.5, 0.5, 1.0)。
        params.diagnostics.enabled = false;
        params.normal_mode = HdrNormalMode::RgReconstructZ;
        let flat_n = params.evaluate_texel([0.5, 0.5, 0.0, 1.0], [0.5, 0.5]);
        assert!((flat_n[0] - 0.5).abs() < 1e-5);
        assert!((flat_n[1] - 0.5).abs() < 1e-5);
        assert!((flat_n[2] - 1.0).abs() < 1e-5);
        assert_eq!(flat_n[3], 1.0);
    }

    #[test]
    fn external_image_desc_accepts_bgra8_and_rejects_undefined_format() {
        let bgra = ExternalImageDesc::from_format(
            1280,
            720,
            crate::external_texture::ExternalTextureFormat::Bgra8Unorm,
            ExternalMemoryHandleKind::D3D11Texture,
            0x2000,
            1280 * 720 * 4,
        );
        assert_eq!(bgra.vk_format_raw, ash::vk::Format::B8G8R8A8_UNORM.as_raw());
        assert_eq!(
            bgra.external_format(),
            Some(crate::external_texture::ExternalTextureFormat::Bgra8Unorm)
        );
        let (fmt, handle_ty) =
            ExternalMemoryImporter::prepare_sampled_import(&bgra).expect("Bgra8Unorm must pass");
        assert_eq!(fmt, ash::vk::Format::B8G8R8A8_UNORM);
        assert_eq!(
            handle_ty,
            ash::vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE
        );

        let undefined = ExternalImageDesc {
            vk_format_raw: ash::vk::Format::UNDEFINED.as_raw(),
            ..bgra
        };
        assert!(undefined.validate().is_err());

        // 取消 6 格式白名单后，Depth / BC7 等格式在静态准备阶段均放行，交由物理设备动态探测。
        let depth_sampled = ExternalImageDesc {
            vk_format_raw: ash::vk::Format::D32_SFLOAT.as_raw(),
            ..bgra
        };
        assert!(ExternalMemoryImporter::prepare_sampled_import(&depth_sampled).is_ok());
        assert!(is_depth_format(ash::vk::Format::D32_SFLOAT));
        assert_eq!(
            image_aspect_for_sampled_format(ash::vk::Format::D32_SFLOAT),
            ash::vk::ImageAspectFlags::DEPTH
        );

        let bc7_srgb = ExternalImageDesc {
            vk_format_raw: ash::vk::Format::BC7_SRGB_BLOCK.as_raw(),
            ..bgra
        };
        assert!(ExternalMemoryImporter::prepare_sampled_import(&bc7_srgb).is_ok());
        assert!(is_srgb_format(ash::vk::Format::BC7_SRGB_BLOCK));
    }

    #[test]
    fn win32_sync_binding_validates_handles_and_checks_capabilities() {
        let km = Win32ExternalSyncBinding::KeyedMutex(Win32KeyedMutexSync {
            acquire_key: 0,
            release_key: 1,
            timeout_ms: 1000,
        });
        assert!(km.validate().is_ok());
        assert_eq!(km.required_extension_name(), "VK_KHR_win32_keyed_mutex");

        let bad_sem = Win32ExternalSyncBinding::ExternalSemaphore(ExternalSemaphoreDesc {
            handle_kind: ExternalSemaphoreHandleKind::OpaqueWin32,
            raw_handle: 0,
            temporary: true,
        });
        assert!(bad_sem.validate().is_err());

        let valid_sem = Win32ExternalSyncBinding::ExternalSemaphore(ExternalSemaphoreDesc {
            handle_kind: ExternalSemaphoreHandleKind::D3D12Fence,
            raw_handle: 0x4444,
            temporary: false,
        });
        assert!(valid_sem.validate().is_ok());
        assert_eq!(
            valid_sem.required_extension_name(),
            "VK_KHR_external_semaphore_win32"
        );

        let mem_only = crate::device::Win32ExternalSyncCapabilities {
            external_memory_win32: true,
            external_semaphore_win32: false,
            win32_keyed_mutex: false,
        };
        assert!(matches!(
            km.check_supported(mem_only),
            Err(crate::device::GpuError::UnsupportedFeatures(ref list))
                if list.as_slice() == ["VK_KHR_win32_keyed_mutex"]
        ));
        assert!(matches!(
            valid_sem.check_supported(mem_only),
            Err(crate::device::GpuError::UnsupportedFeatures(ref list))
                if list.as_slice() == ["VK_KHR_external_semaphore_win32"]
        ));
    }
    #[test]
    fn external_image_desc_validates_memory_offset_mips_layers_and_dedicated_policy() {
        let placed = ExternalImageDesc::from_vk_format(
            512,
            512,
            ash::vk::Format::BC7_UNORM_BLOCK,
            ExternalMemoryHandleKind::D3D12Heap,
            0x3000,
            1024 * 1024,
        )
        .with_memory_offset(65536)
        .with_mip_levels(4)
        .with_array_layers(6)
        .with_heap_cache_key(0xDEAD_BEEF);

        assert!(placed.validate().is_ok());
        assert_eq!(placed.memory_offset, 65536);
        assert_eq!(placed.mip_levels, 4);
        assert_eq!(placed.array_layers, 6);
        assert_eq!(placed.heap_cache_key, Some(0xDEAD_BEEF));
        assert!(!placed.should_use_dedicated_allocation());

        // memory_offset >= allocation_size 必须拒绝。
        let bad_offset = ExternalImageDesc {
            memory_offset: placed.allocation_size,
            ..placed
        };
        assert!(bad_offset.validate().is_err());

        // D3D12Resource 仅在 0 偏移且无共享堆键时使用专用分配。
        let dedicated_res = ExternalImageDesc::from_vk_format(
            256,
            256,
            ash::vk::Format::R8G8B8A8_UNORM,
            ExternalMemoryHandleKind::D3D12Resource,
            0x4000,
            256 * 256 * 4,
        );
        assert!(dedicated_res.should_use_dedicated_allocation());
        assert!(
            !dedicated_res
                .with_memory_offset(4096)
                .should_use_dedicated_allocation()
        );
        assert!(
            !dedicated_res
                .with_heap_cache_key(7)
                .should_use_dedicated_allocation()
        );
    }

    #[test]
    fn external_heap_cache_ref_counting_eviction_and_aba_isolation() {
        let mut cache: ExternalHeapCache<u32> = ExternalHeapCache::new();
        let mut next_mem = 100u32;

        // 首次导入键 1 -> 创建内存 100，ref_count = 1。
        let (lease_a1, mem_a1) = cache
            .acquire_or_insert(1, || -> Result<(u32, u64), ()> {
                next_mem += 1;
                Ok((next_mem, 4096))
            })
            .expect("first acquire");
        assert_eq!(mem_a1, 101);
        assert_eq!(cache.active_key_count(), 1);
        assert_eq!(cache.live_lease_count(), 1);
        assert_eq!(cache.key_ref_count(1), Some(1));

        // 复用键 1 -> 不调用创建闭包，返回同一内存 101，ref_count = 2。
        let (lease_a2, mem_a2) = cache
            .acquire_or_insert(1, || -> Result<(u32, u64), ()> {
                panic!("should reuse cached heap");
            })
            .expect("second acquire");
        assert_eq!(lease_a2, lease_a1);
        assert_eq!(mem_a2, 101);
        assert_eq!(cache.key_ref_count(1), Some(2));

        // 释放一次引用 -> ref_count = 1，仍驻留。
        assert_eq!(cache.release_lease(lease_a1), None);
        assert_eq!(cache.key_ref_count(1), Some(1));

        // 在仍有在飞引用时驱逐键 1 -> 立即从 active_keys 移除，但暂不释放内存 101。
        let freed_now = cache.evict_heaps(&[1]);
        assert!(freed_now.is_empty());
        assert_eq!(cache.active_key_count(), 0);
        assert_eq!(cache.live_lease_count(), 1);

        // 同键 1 重新导入 -> 分配新租约与新内存 102（零 ABA 串扰）。
        let (lease_b, mem_b) = cache
            .acquire_or_insert(1, || -> Result<(u32, u64), ()> {
                next_mem += 1;
                Ok((next_mem, 8192))
            })
            .expect("re-acquire after evict");
        assert_ne!(lease_b, lease_a1);
        assert_eq!(mem_b, 102);
        assert_eq!(cache.active_key_count(), 1);
        assert_eq!(cache.live_lease_count(), 2);

        // 旧租约最后一次释放 -> 归零且已驱逐，立即返回旧内存 101 供释放。
        assert_eq!(cache.release_lease(lease_a2), Some(101));
        assert_eq!(cache.live_lease_count(), 1);

        // 新租约归零但未驱逐 -> 继续缓存驻留；随后显式驱逐即刻释放 102。
        assert_eq!(cache.release_lease(lease_b), None);
        assert_eq!(cache.key_ref_count(1), Some(0));
        assert_eq!(cache.evict_heaps(&[1]), vec![102]);
        assert_eq!(cache.active_key_count(), 0);
        assert_eq!(cache.live_lease_count(), 0);
    }

    #[test]
    fn sampled_format_support_probes_optimal_features_and_depth_nearest() {
        let color_props = ash::vk::FormatProperties {
            linear_tiling_features: ash::vk::FormatFeatureFlags::empty(),
            optimal_tiling_features: ash::vk::FormatFeatureFlags::SAMPLED_IMAGE
                | ash::vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR,
            buffer_features: ash::vk::FormatFeatureFlags::empty(),
        };
        let bc7_srgb =
            SampledFormatSupport::from_vk_properties(ash::vk::Format::BC7_SRGB_BLOCK, color_props);
        assert!(bc7_srgb.sampled_image);
        assert!(bc7_srgb.linear_filter);
        assert!(!bc7_srgb.is_depth);
        assert!(bc7_srgb.is_srgb);
        assert_eq!(bc7_srgb.aspect_mask(), ash::vk::ImageAspectFlags::COLOR);

        // 深度格式即使驱动报告线性过滤位也强制 NEAREST（linear_filter = false）与 DEPTH 方面。
        let depth =
            SampledFormatSupport::from_vk_properties(ash::vk::Format::D32_SFLOAT, color_props);
        assert!(depth.sampled_image);
        assert!(!depth.linear_filter);
        assert!(depth.is_depth);
        assert!(!depth.is_srgb);
        assert_eq!(depth.aspect_mask(), ash::vk::ImageAspectFlags::DEPTH);

        let unsupported = SampledFormatSupport::from_vk_properties(
            ash::vk::Format::R8G8B8A8_UNORM,
            ash::vk::FormatProperties::default(),
        );
        assert!(!unsupported.sampled_image);
    }

    #[test]
    fn choose_external_memory_type_falls_back_across_driver_heaps() {
        use ash::vk::{MemoryPropertyFlags as F, MemoryType};
        let types = [
            MemoryType::default().property_flags(F::DEVICE_LOCAL),
            MemoryType::default().property_flags(F::HOST_VISIBLE | F::HOST_COHERENT),
            MemoryType::default().property_flags(F::HOST_VISIBLE | F::HOST_CACHED),
        ];
        // 优先 DEVICE_LOCAL。
        assert_eq!(
            crate::device::choose_external_memory_type(&types, 0b111),
            Some(0)
        );
        // 仅允许宿主一致内存时回退至 index 1。
        assert_eq!(
            crate::device::choose_external_memory_type(&types, 0b110),
            Some(1)
        );
        // 仅允许非一致类型时回退至首个被允许位 index 2。
        assert_eq!(
            crate::device::choose_external_memory_type(&types, 0b100),
            Some(2)
        );
        // 空掩码返回 None。
        assert_eq!(crate::device::choose_external_memory_type(&types, 0), None);
    }

    #[test]
    fn external_image_desc_flags_usage_tiling_samples_type_and_heap_size() {
        use ash::vk;

        let base = ExternalImageDesc::from_vk_format(
            676,
            208,
            vk::Format::BC3_UNORM_BLOCK,
            ExternalMemoryHandleKind::D3D12Heap,
            0x5000,
            256 * 1024,
        );
        assert!(base.validate().is_ok());
        assert_eq!(
            base.resolved_vk_image_flags(),
            vk::ImageCreateFlags::empty()
        );
        assert_eq!(base.resolved_vk_usage_flags(), vk::ImageUsageFlags::SAMPLED);
        assert_eq!(base.resolved_vk_tiling(), vk::ImageTiling::OPTIMAL);
        assert_eq!(base.resolved_vk_samples(), vk::SampleCountFlags::TYPE_1);
        assert_eq!(base.resolved_vk_image_type(), vk::ImageType::TYPE_2D);

        let configured = base
            .with_mutable_format(true)
            .with_vk_usage_flags(
                vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::COLOR_ATTACHMENT
                    | vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::TRANSFER_DST,
            )
            .with_vk_tiling(vk::ImageTiling::LINEAR)
            .with_vk_samples(vk::SampleCountFlags::TYPE_4)
            .with_vk_image_type(vk::ImageType::TYPE_2D)
            .with_memory_offset(65536)
            .with_heap_cache_key(0xCAFE);
        assert!(configured.validate().is_ok());
        assert!(
            configured
                .resolved_vk_image_flags()
                .contains(vk::ImageCreateFlags::MUTABLE_FORMAT)
        );
        assert!(
            configured
                .resolved_vk_usage_flags()
                .contains(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        );
        assert!(
            configured
                .resolved_vk_usage_flags()
                .contains(vk::ImageUsageFlags::STORAGE)
        );
        assert!(
            configured
                .resolved_vk_usage_flags()
                .contains(vk::ImageUsageFlags::TRANSFER_DST)
        );
        assert_eq!(configured.resolved_vk_tiling(), vk::ImageTiling::LINEAR);
        assert_eq!(
            configured.resolved_vk_samples(),
            vk::SampleCountFlags::TYPE_4
        );
        assert!(
            !configured
                .with_mutable_format(false)
                .resolved_vk_image_flags()
                .contains(vk::ImageCreateFlags::MUTABLE_FORMAT)
        );

        let bad_samples = ExternalImageDesc {
            vk_samples_raw: vk::SampleCountFlags::TYPE_1.as_raw()
                | vk::SampleCountFlags::TYPE_4.as_raw(),
            ..base
        };
        assert!(bad_samples.validate().is_err());

        let mut cache: ExternalHeapCache<u32> = ExternalHeapCache::new();
        assert_eq!(cache.key_allocation_size(0xCAFE), None);
        let (lease, _) = cache
            .acquire_or_insert(0xCAFE, || Ok::<_, ()>((1, 256 * 1024)))
            .expect("insert heap");
        assert_eq!(cache.key_allocation_size(0xCAFE), Some(256 * 1024));
        let _ = cache.release_lease(lease);
        let _ = cache.evict_heaps(&[0xCAFE]);
        assert_eq!(cache.key_allocation_size(0xCAFE), None);
    }
}
