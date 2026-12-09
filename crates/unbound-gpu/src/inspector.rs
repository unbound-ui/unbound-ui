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
    /// 校验导入描述符的几何与句柄合法性。
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.width == 0 || self.height == 0 {
            return Err("external image dimensions must be non-zero");
        }
        if self.mip_levels == 0 || self.array_layers == 0 {
            return Err("external image mip_levels and array_layers must be >= 1");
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

    /// 校验外部图像描述符并返回对应的 Vulkan 格式与句柄标志。
    pub fn prepare_import(
        desc: &ExternalImageDesc,
    ) -> Result<(ash::vk::Format, ash::vk::ExternalMemoryHandleTypeFlags), &'static str> {
        desc.validate()?;
        let format = ash::vk::Format::from_raw(desc.vk_format_raw);
        let handle_type = Self::vk_handle_type(desc.handle_kind);
        Ok((format, handle_type))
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
        use crate::device::GpuError;
        use ash::vk;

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
            if let Err(err) = gpu.end_single_time(cmd) {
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
}
