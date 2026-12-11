//! 外部显存句柄导入协议、2D 纹理通道检视器参数与 3D 视口自定义渲染钩子（阶段 1 WP1）。
//!
//! 面向两大宿主的专业图形需求：
//! * **下游渲染工具**：需要零拷贝导入外部进程/帧捕获的 `VkImage`（Win32 `HANDLE` /
//!   D3D11/D3D12 共享纹理 / DXGI 句柄），并提供 R/G/B/A 单通道过滤、曝光、Gamma、Mip 层级、
//!   棋盘格背景与伪彩色范围映射；
//! * **下游资产应用（纯 Rust 资产管理器）**：需要同时驻留上百张缩略图纹理（256 槽扩展 Bindless
//!   分配器），并在 UI 矩形内嵌入自定义 3D 网格/材质球预览 Pass。

pub use crate::custom_pass::{
    CustomViewportPass, ViewportCamera3D, ViewportCameraConstraints, ViewportDepthMode, ViewportId,
    ViewportMsaa, ViewportPassContext, ViewportReadback, ViewportRenderPassDesc,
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
        }
    }

    /// 若 `vk_format_raw` 对应托管外部纹理格式则返回强类型枚举。
    #[must_use]
    pub const fn external_format(&self) -> Option<crate::external_texture::ExternalTextureFormat> {
        crate::external_texture::ExternalTextureFormat::from_vk_format(ash::vk::Format::from_raw(
            self.vk_format_raw,
        ))
    }

    /// 校验导入描述符的几何、格式与句柄合法性。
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

    /// 判断指定 `VkFormat` 是否受外部单色 2D Bindless 纹理采样导入路径支持（含 `B8G8R8A8_UNORM`）。
    #[must_use]
    pub const fn is_supported_sampled_format(format: ash::vk::Format) -> bool {
        matches!(
            format,
            ash::vk::Format::R8G8B8A8_UNORM
                | ash::vk::Format::B8G8R8A8_UNORM
                | ash::vk::Format::R8G8B8A8_SRGB
                | ash::vk::Format::B8G8R8A8_SRGB
                | ash::vk::Format::R16G16B16A16_SFLOAT
                | ash::vk::Format::R32_SFLOAT
        )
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

    /// 校验用于 Bindless 2D 采样的外部图像描述符（显式接受 `Bgra8Unorm` 等受支持格式）。
    pub fn prepare_sampled_import(
        desc: &ExternalImageDesc,
    ) -> Result<(ash::vk::Format, ash::vk::ExternalMemoryHandleTypeFlags), &'static str> {
        let (format, handle_type) = Self::prepare_import(desc)?;
        if !Self::is_supported_sampled_format(format) {
            return Err(
                "unsupported external sampled image format; expected R8G8B8A8/B8G8R8A8/R16G16B16A16_SFLOAT/R32_SFLOAT",
            );
        }
        Ok((format, handle_type))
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
        use crate::device::{GpuError, MemoryKind};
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
            let mut ext_fmt_info =
                vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle_type);
            let fmt_info = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(vk_format)
                .ty(vk::ImageType::TYPE_2D)
                .tiling(vk::ImageTiling::OPTIMAL)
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

            let device = &gpu.device;
            let mut ext_image_info =
                vk::ExternalMemoryImageCreateInfo::default().handle_types(handle_type);
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .flags(image_flags)
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(vk_format)
                        .extent(vk::Extent3D {
                            width: desc.width,
                            height: desc.height,
                            depth: 1,
                        })
                        .mip_levels(desc.mip_levels)
                        .array_layers(desc.array_layers)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED)
                        .push_next(&mut ext_image_info),
                    None,
                )
                .map_err(GpuError::from)?;

            let requirements = device.get_image_memory_requirements(image);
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
            let Some(type_index) =
                gpu.memory_type_index_for_bits(allowed_type_bits, MemoryKind::DeviceLocal)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no compatible device-local memory type for imported Win32 external image"
                        .into(),
                ));
            };

            let mut import_win32 = vk::ImportMemoryWin32HandleInfoKHR::default()
                .handle_type(handle_type)
                .handle(desc.raw_handle as vk::HANDLE);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let alloc_size = requirements.size.max(desc.allocation_size);
            let mut alloc_info = vk::MemoryAllocateInfo::default()
                .allocation_size(alloc_size)
                .memory_type_index(type_index)
                .push_next(&mut import_win32);
            if desc.handle_kind.requires_dedicated_allocation() {
                alloc_info = alloc_info.push_next(&mut dedicated);
            }

            let memory = match device.allocate_memory(&alloc_info, None) {
                Ok(mem) => mem,
                Err(err) => {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
            };
            if let Err(err) = device.bind_image_memory(image, memory, 0) {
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

    /// 导入单色采样外部纹理，创建 `VkImageView` 并过渡至 `SHADER_READ_ONLY_OPTIMAL`。
    #[cfg(windows)]
    pub(crate) fn import_win32_sampled_image(
        gpu: &crate::device::Gpu,
        desc: &ExternalImageDesc,
    ) -> Result<(ash::vk::Image, ash::vk::DeviceMemory, ash::vk::ImageView), crate::device::GpuError>
    {
        Self::import_win32_sampled_image_synced(gpu, desc, None)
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
        Self::prepare_sampled_import(desc)
            .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;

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
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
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
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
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
                    .finish_with_wait_semaphore(
                        sem.semaphore,
                        vk::PipelineStageFlags::FRAGMENT_SHADER,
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
    fn viewport_camera_orbit_clamps_pitch_and_computes_eye() {
        let mut cam = ViewportCamera3D::default();
        cam.orbit(unbound_math::Vec2::new(1.0, 100.0), 0.1);
        assert!(cam.orbit_pitch <= cam.constraints.max_pitch_rad + 1e-6);
        let eye = cam.eye_position();
        assert!(eye.iter().all(|v| v.is_finite()));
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

        let unsupported_sampled = ExternalImageDesc {
            vk_format_raw: ash::vk::Format::D32_SFLOAT.as_raw(),
            ..bgra
        };
        assert!(ExternalMemoryImporter::prepare_sampled_import(&unsupported_sampled).is_err());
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
}
