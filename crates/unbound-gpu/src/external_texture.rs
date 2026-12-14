//! 托管外部纹理生命周期管理器。
//!
//! 负责外部 Bindless 槽位（`48..304`）上由渲染器全权托管的纹理（支持 `Rgba8Unorm`、
//! `Rgba16Float`、`R32Float` 与多级 Mipmap 链）的创建、像素上传与原地覆写、
//! 采样器热切换、零拷贝模糊输出存储槽位分配、Win32 导入纹理托管以及基于
//! [`DeferredDestroyQueue`] 的安全延迟销毁。

use std::collections::HashMap;

use ash::vk;

use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::frame::align_up;
use crate::inspector::{ExternalHeapCache, HeapLeaseId, ImportedExternalTexture};
use crate::pipeline::{
    EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS, ExternalTextureFilter, ExternalTextureSlots,
    MAX_RGBA_BINDLESS_SLOTS, Pipelines, TextureAddressMode,
};
use crate::staging_policy::{AdaptiveStagingTracker, StagingDecision, StagingShrinkPolicy};

/// 每个在飞帧槽位持久化外部纹理 Staging 缓冲区的最小常驻保底容量（512 KiB）。
const DEFAULT_EXTERNAL_STAGING_MIN_RESIDENT_BYTES: u64 = 512 << 10;

/// 托管外部纹理的像素格式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExternalTextureFormat {
    /// 8 位无符号归一化 RGBA（每像素 4 字节，对应 `VK_FORMAT_R8G8B8A8_UNORM`）。
    #[default]
    Rgba8Unorm,
    /// 8 位无符号归一化 BGRA（每像素 4 字节，对应 `VK_FORMAT_B8G8R8A8_UNORM`，
    /// 直接承接 Windows WGC / D3D11 默认 BGRA 纹理而无需额外通道重排）。
    Bgra8Unorm,
    /// 16 位半精度浮点 HDR RGBA（每像素 8 字节，对应 `VK_FORMAT_R16G16B16A16_SFLOAT`）。
    Rgba16Float,
    /// 32 位单精度浮点单通道（每像素 4 字节，对应 `VK_FORMAT_R32_SFLOAT`）。
    R32Float,
}

impl ExternalTextureFormat {
    /// 返回单个像素占用的字节数（`Rgba8Unorm`/`Bgra8Unorm`/`R32Float` = 4、`Rgba16Float` = 8）。
    #[must_use]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8Unorm | Self::Bgra8Unorm | Self::R32Float => 4,
            Self::Rgba16Float => 8,
        }
    }

    /// 返回对应的 Vulkan `VkFormat` 枚举。
    #[must_use]
    pub const fn vk_format(self) -> vk::Format {
        match self {
            Self::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
            Self::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
            Self::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
            Self::R32Float => vk::Format::R32_SFLOAT,
        }
    }

    /// 从 Vulkan `VkFormat` 反向映射为受支持的 [`ExternalTextureFormat`]。
    #[must_use]
    pub const fn from_vk_format(format: vk::Format) -> Option<Self> {
        match format {
            vk::Format::R8G8B8A8_UNORM => Some(Self::Rgba8Unorm),
            vk::Format::B8G8R8A8_UNORM => Some(Self::Bgra8Unorm),
            vk::Format::R16G16B16A16_SFLOAT => Some(Self::Rgba16Float),
            vk::Format::R32_SFLOAT => Some(Self::R32Float),
            _ => None,
        }
    }

    /// 该格式是否天然处于线性色彩/数值空间（无需 `srgb_to_linear` 解码）。
    #[must_use]
    pub const fn is_linear(self) -> bool {
        !matches!(self, Self::Rgba8Unorm | Self::Bgra8Unorm)
    }
}

/// 渲染器托管的外部纹理描述。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ManagedExternalTextureDesc {
    /// 纹理宽度（像素，必须大于 0）。
    pub width: u32,
    /// 纹理高度（像素，必须大于 0）。
    pub height: u32,
    /// 标记 `Rgba8Unorm` 源像素语义是否为 sRGB（由片元着色器统一执行单次 `srgb_to_linear` 解码）。
    pub srgb: bool,
    /// 纹理像素格式（默认 [`ExternalTextureFormat::Rgba8Unorm`]）。
    pub format: ExternalTextureFormat,
    /// Mipmap 层级总数（默认 `1`）。
    pub mip_levels: u32,
    /// 纹理采样过滤模式（默认线性过滤）。
    pub filter: ExternalTextureFilter,
    /// 纹理 UV 寻址模式（默认边缘钳制，可切换为 `Repeat` 零缝隙平铺）。
    pub address_mode: TextureAddressMode,
}

impl ManagedExternalTextureDesc {
    /// 构造外部 RGBA8 纹理描述（默认线性过滤、边缘钳制、单 Mip）。
    #[must_use]
    pub const fn new(width: u32, height: u32, srgb: bool) -> Self {
        Self {
            width,
            height,
            srgb,
            format: ExternalTextureFormat::Rgba8Unorm,
            mip_levels: 1,
            filter: ExternalTextureFilter::Linear,
            address_mode: TextureAddressMode::ClampToEdge,
        }
    }

    /// 构造外部 BGRA8 纹理描述（默认线性过滤、边缘钳制、单 Mip，适配 Windows WGC / D3D11）。
    #[must_use]
    pub const fn new_bgra8(width: u32, height: u32, srgb: bool) -> Self {
        Self {
            width,
            height,
            srgb,
            format: ExternalTextureFormat::Bgra8Unorm,
            mip_levels: 1,
            filter: ExternalTextureFilter::Linear,
            address_mode: TextureAddressMode::ClampToEdge,
        }
    }

    /// 按指定像素格式构造外部纹理描述（默认线性过滤、边缘钳制、单 Mip）。
    #[must_use]
    pub const fn new_with_format(width: u32, height: u32, format: ExternalTextureFormat) -> Self {
        Self {
            width,
            height,
            srgb: false,
            format,
            mip_levels: 1,
            filter: ExternalTextureFilter::Linear,
            address_mode: TextureAddressMode::ClampToEdge,
        }
    }

    /// 设置外部纹理像素格式。
    #[must_use]
    pub const fn with_format(mut self, format: ExternalTextureFormat) -> Self {
        self.format = format;
        self
    }

    /// 设置外部纹理 Mipmap 层级总数。
    #[must_use]
    pub const fn with_mip_levels(mut self, mip_levels: u32) -> Self {
        self.mip_levels = mip_levels;
        self
    }

    /// 设置外部纹理采样过滤模式。
    #[must_use]
    pub const fn with_filter(mut self, filter: ExternalTextureFilter) -> Self {
        self.filter = filter;
        self
    }

    /// 设置外部纹理 UV 寻址模式。
    #[must_use]
    pub const fn with_address_mode(mut self, address_mode: TextureAddressMode) -> Self {
        self.address_mode = address_mode;
        self
    }

    /// 返回给定基础尺寸允许的最大 Mipmap 层级数（`0` 表示基础尺寸非法）。
    #[must_use]
    pub const fn max_mip_levels(width: u32, height: u32) -> u32 {
        if width == 0 || height == 0 {
            return 0;
        }
        let max_dim = if width > height { width } else { height };
        32 - max_dim.leading_zeros()
    }

    /// 计算第 `level` 级 Mipmap 的像素尺寸 `(w, h)`；若层级越界或基础尺寸为 0 则返回 `None`。
    #[must_use]
    pub const fn mip_extent(self, level: u32) -> Option<(u32, u32)> {
        if self.width == 0 || self.height == 0 || level >= self.mip_levels {
            return None;
        }
        let shift = if level > 31 { 31 } else { level };
        let w = self.width >> shift;
        let h = self.height >> shift;
        Some((if w == 0 { 1 } else { w }, if h == 0 { 1 } else { h }))
    }

    /// 计算单个 Mipmap 层级期望的字节长度。
    ///
    /// # Errors
    /// 当尺寸非法、层级越界或乘法溢出时返回 [`GpuError::InvalidArgument`]。
    pub fn expected_mip_byte_len(self, level: u32) -> Result<usize, GpuError> {
        let Some((w, h)) = self.mip_extent(level) else {
            return Err(GpuError::InvalidArgument(format!(
                "invalid mip level {level} for {}x{} (mip_levels={})",
                self.width, self.height, self.mip_levels
            )));
        };
        let bpp = self.format.bytes_per_pixel() as u64;
        u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|pixels| pixels.checked_mul(bpp))
            .and_then(|total| usize::try_from(total).ok())
            .ok_or_else(|| {
                GpuError::InvalidArgument(format!(
                    "managed external texture mip {level} byte size overflows usize for {w}x{h}"
                ))
            })
    }

    /// 计算该描述（含完整 Mipmap 链）对应的像素总字节长度，并校验尺寸与 Mip 层数合法性。
    ///
    /// # Errors
    /// 当宽高为 0、`mip_levels` 非法或字节总数溢出时返回 [`GpuError::InvalidArgument`]。
    pub fn expected_byte_len(self) -> Result<usize, GpuError> {
        if self.width == 0 || self.height == 0 {
            return Err(GpuError::InvalidArgument(format!(
                "managed external texture dimensions must be non-zero, got {}x{}",
                self.width, self.height
            )));
        }
        let max_mips = Self::max_mip_levels(self.width, self.height);
        if self.mip_levels == 0 || self.mip_levels > max_mips {
            return Err(GpuError::InvalidArgument(format!(
                "managed external texture mip_levels {} out of range 1..={max_mips} for {}x{}",
                self.mip_levels, self.width, self.height
            )));
        }
        let mut total = 0usize;
        for level in 0..self.mip_levels {
            let level_bytes = self.expected_mip_byte_len(level)?;
            total = total.checked_add(level_bytes).ok_or_else(|| {
                GpuError::InvalidArgument(format!(
                    "managed external texture mip chain byte size overflows usize for {}x{}",
                    self.width, self.height
                ))
            })?;
        }
        Ok(total)
    }

    /// 校验紧凑像素缓冲区长度（含全部 Mipmap 层）与纹理描述是否严格匹配。
    ///
    /// # Errors
    /// 当尺寸/Mip 非法或 `data.len()` 与期望字节数不一致时返回 [`GpuError::InvalidArgument`]。
    pub fn validate_bytes(self, data: &[u8]) -> Result<usize, GpuError> {
        let expected = self.expected_byte_len()?;
        if data.len() != expected {
            return Err(GpuError::InvalidArgument(format!(
                "managed external texture ({:?}, {}x{}, {} mips) expects {expected} bytes, got {}",
                self.format,
                self.width,
                self.height,
                self.mip_levels,
                data.len()
            )));
        }
        Ok(expected)
    }

    /// 校验 RGBA8 像素切片长度与纹理描述是否严格匹配。
    ///
    /// # Errors
    /// 当格式非 `Rgba8Unorm`、尺寸非法或字节数不匹配时返回 [`GpuError::InvalidArgument`]。
    pub fn validate_rgba(self, rgba: &[u8]) -> Result<usize, GpuError> {
        if self.format != ExternalTextureFormat::Rgba8Unorm {
            return Err(GpuError::InvalidArgument(format!(
                "validate_rgba requires Rgba8Unorm format, got {:?}",
                self.format
            )));
        }
        self.validate_bytes(rgba)
    }

    /// 校验 BGRA8 像素切片长度与纹理描述是否严格匹配。
    ///
    /// # Errors
    /// 当格式非 `Bgra8Unorm`、尺寸非法或字节数不匹配时返回 [`GpuError::InvalidArgument`]。
    pub fn validate_bgra(self, bgra: &[u8]) -> Result<usize, GpuError> {
        if self.format != ExternalTextureFormat::Bgra8Unorm {
            return Err(GpuError::InvalidArgument(format!(
                "validate_bgra requires Bgra8Unorm format, got {:?}",
                self.format
            )));
        }
        self.validate_bytes(bgra)
    }

    /// 将多级 Mipmap 切片组校验并打包为紧凑缓冲区。
    ///
    /// # Errors
    /// 当 `mips.len() != self.mip_levels` 或任一 Mip 长度不匹配时返回 [`GpuError::InvalidArgument`]。
    pub fn pack_mip_slices(self, mips: &[&[u8]]) -> Result<Vec<u8>, GpuError> {
        let total = self.expected_byte_len()?;
        if mips.len() != self.mip_levels as usize {
            return Err(GpuError::InvalidArgument(format!(
                "managed external texture expects {} mip slices, got {}",
                self.mip_levels,
                mips.len()
            )));
        }
        let mut packed = Vec::with_capacity(total);
        for (idx, slice) in mips.iter().enumerate() {
            let expected = self.expected_mip_byte_len(idx as u32)?;
            if slice.len() != expected {
                return Err(GpuError::InvalidArgument(format!(
                    "managed external texture mip {idx} expects {expected} bytes, got {}",
                    slice.len()
                )));
            }
            packed.extend_from_slice(slice);
        }
        Ok(packed)
    }

    /// 计算该描述（含像素格式与全部 Mipmap 层级）对应的总像素字节数（饱和运算，不溢出）。
    ///
    /// 当宽高或 `mip_levels` 为 `0` 时返回 `0`；若 `mip_levels` 超出最大合法层级，则按
    /// [`Self::max_mip_levels`] 钳位。
    #[must_use]
    pub const fn total_bytes(self) -> u64 {
        if self.width == 0 || self.height == 0 || self.mip_levels == 0 {
            return 0;
        }
        let max_mips = Self::max_mip_levels(self.width, self.height);
        let levels = if self.mip_levels > max_mips {
            max_mips
        } else {
            self.mip_levels
        };
        let bpp = self.format.bytes_per_pixel() as u64;
        let mut total = 0u64;
        let mut level = 0u32;
        while level < levels {
            let shift = if level > 31 { 31 } else { level };
            let w = self.width >> shift;
            let h = self.height >> shift;
            let mip_w = if w == 0 { 1 } else { w } as u64;
            let mip_h = if h == 0 { 1 } else { h } as u64;
            let level_bytes = mip_w.saturating_mul(mip_h).saturating_mul(bpp);
            total = total.saturating_add(level_bytes);
            level += 1;
        }
        total
    }

    /// 返回该纹理对应的 Vulkan 像素格式。
    #[must_use]
    pub const fn vk_format(self) -> vk::Format {
        self.format.vk_format()
    }
}

/// 根据物理设备对目标像素格式的线性过滤能力解析实际生效的采样过滤模式。
///
/// 当请求 [`ExternalTextureFilter::Linear`] 但物理设备对该浮点格式不支持
/// `VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR` 时，安全降级为
/// [`ExternalTextureFilter::Nearest`]，避免触发 Vulkan Validation 报错。
#[must_use]
pub const fn resolve_effective_filter(
    format: ExternalTextureFormat,
    requested: ExternalTextureFilter,
    supports_linear: bool,
) -> ExternalTextureFilter {
    match (format, requested) {
        (
            ExternalTextureFormat::R32Float | ExternalTextureFormat::Rgba16Float,
            ExternalTextureFilter::Linear,
        ) if !supports_linear => ExternalTextureFilter::Nearest,
        _ => requested,
    }
}

/// 查询物理设备是否支持指定外部纹理格式的线性过滤采样。
#[must_use]
const fn supports_linear_filter(gpu: &Gpu, format: ExternalTextureFormat) -> bool {
    match format {
        ExternalTextureFormat::Rgba8Unorm | ExternalTextureFormat::Bgra8Unorm => true,
        ExternalTextureFormat::Rgba16Float => gpu.rgba16_float_filter_linear(),
        ExternalTextureFormat::R32Float => gpu.r32_float_filter_linear(),
    }
}

/// 渲染器托管的单个外部纹理及其底层 Vulkan 资源。
#[derive(Debug)]
struct ManagedExternalTexture {
    desc: ManagedExternalTextureDesc,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    storage_capable: bool,
    /// 当前底层图像布局（新建为 `UNDEFINED`，帧初异步拷贝完成后转为 `SHADER_READ_ONLY_OPTIMAL`）。
    layout: vk::ImageLayout,
    /// 驱动实际分配的设备本地显存字节数（`requirements.size`）。
    allocation_bytes: u64,
    /// 可选语义调试标签（由带标签上传入口写入，不破坏 `ManagedExternalTextureDesc` 的 `Copy` 约束）。
    debug_label: Option<String>,
}

impl ManagedExternalTexture {
    /// 释放纹理视图、图像与绑定的显存。
    ///
    /// # Safety
    /// 调用方须确保已无在飞命令缓冲区引用该纹理。
    unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: 调用方保证已无在飞命令缓冲区引用该纹理。
        unsafe {
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

/// 待在帧初命令缓冲区中录制的非阻塞外部导入纹理布局过渡记录。
#[derive(Copy, Clone, Debug)]
struct PendingImportedTransition {
    image: vk::Image,
    aspect_mask: vk::ImageAspectFlags,
    mip_levels: u32,
    array_layers: u32,
}

/// 托管的 Win32 零拷贝导入外部纹理资源包装（供延迟销毁队列回收，支持共享堆引用计数释放）。
#[derive(Debug)]
struct OwnedImportedTexture {
    imported: ImportedExternalTexture,
    heap_lease: Option<HeapLeaseId>,
}

impl OwnedImportedTexture {
    /// # Safety
    /// 调用方须确保已无在飞命令缓冲区引用该导入纹理。
    unsafe fn destroy(self, gpu: &Gpu, heap_cache: &mut ExternalHeapCache) {
        // SAFETY: 调用方保证已无在飞命令缓冲区引用该导入纹理。
        unsafe {
            gpu.device.destroy_image_view(self.imported.view, None);
            gpu.device.destroy_image(self.imported.image, None);
            if let Some(lease_id) = self.heap_lease {
                if let Some(freed_mem) = heap_cache.release_lease(lease_id) {
                    gpu.device.free_memory(freed_mem, None);
                }
            } else {
                gpu.device.free_memory(self.imported.memory, None);
            }
        }
    }
}

/// 构造覆盖全部 Mipmap 层级的颜色图像内存屏障。
#[expect(
    clippy::too_many_arguments,
    reason = "Maps 1-to-1 to Vulkan image barrier parameters"
)]
fn external_image_barrier(
    image: vk::Image,
    old_layout: vk::ImageLayout,
    new_layout: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
    mip_levels: u32,
) -> vk::ImageMemoryBarrier2<'static> {
    vk::ImageMemoryBarrier2::default()
        .src_stage_mask(src_stage)
        .src_access_mask(src_access)
        .dst_stage_mask(dst_stage)
        .dst_access_mask(dst_access)
        .old_layout(old_layout)
        .new_layout(new_layout)
        .image(image)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(mip_levels.max(1))
                .layer_count(1),
        )
}

/// 创建托管外部纹理的底层 Vulkan 图像、显存与图像视图。
fn create_managed_external_image(
    gpu: &Gpu,
    desc: ManagedExternalTextureDesc,
) -> Result<ManagedExternalTexture, GpuError> {
    create_managed_external_image_with_usage(
        gpu,
        desc,
        vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
        false,
    )
}

/// 创建支持计算存储写入的托管外部纹理。
fn create_managed_external_storage_image(
    gpu: &Gpu,
    desc: ManagedExternalTextureDesc,
) -> Result<ManagedExternalTexture, GpuError> {
    create_managed_external_image_with_usage(
        gpu,
        desc,
        vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::STORAGE
            | vk::ImageUsageFlags::TRANSFER_DST,
        true,
    )
}

fn create_managed_external_image_with_usage(
    gpu: &Gpu,
    desc: ManagedExternalTextureDesc,
    usage: vk::ImageUsageFlags,
    storage_capable: bool,
) -> Result<ManagedExternalTexture, GpuError> {
    desc.expected_byte_len()?;
    let format = desc.vk_format();
    // SAFETY: 顺序创建图像、显存与视图；任意步骤失败都会回滚已创建对象。
    unsafe {
        let device = &gpu.device;
        let image = device
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(format)
                    .extent(vk::Extent3D {
                        width: desc.width,
                        height: desc.height,
                        depth: 1,
                    })
                    .mip_levels(desc.mip_levels)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(usage)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )
            .map_err(GpuError::from)?;
        let requirements = device.get_image_memory_requirements(image);
        let type_index = match gpu
            .memory_type_index_for_bits(requirements.memory_type_bits, MemoryKind::DeviceLocal)
        {
            Some(index) => index,
            None => {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no device-local memory for managed external texture".into(),
                ));
            }
        };
        let memory = match device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(type_index),
            None,
        ) {
            Ok(memory) => memory,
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
        let view = match device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .level_count(desc.mip_levels)
                        .layer_count(1),
                ),
            None,
        ) {
            Ok(view) => view,
            Err(err) => {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
                return Err(GpuError::from(err));
            }
        };
        Ok(ManagedExternalTexture {
            desc,
            image,
            memory,
            view,
            storage_capable,
            layout: vk::ImageLayout::UNDEFINED,
            allocation_bytes: requirements.size,
            debug_label: None,
        })
    }
}

/// 排队等待在帧初主命令缓冲区录制的异步外部纹理像素上传任务。
#[derive(Debug)]
struct PendingExternalUpload {
    slot: u32,
    desc: ManagedExternalTextureDesc,
    data: Vec<u8>,
}

/// 单个在飞帧槽位独占的持久化外部纹理 Staging 缓冲与自适应缩容状态。
#[derive(Debug)]
struct ExternalStagingSlot {
    buffer: Option<Buffer>,
    tracker: AdaptiveStagingTracker,
    used_this_frame: bool,
}

impl ExternalStagingSlot {
    fn new() -> Self {
        Self {
            buffer: None,
            tracker: AdaptiveStagingTracker::new(StagingShrinkPolicy::with_min_resident(
                DEFAULT_EXTERNAL_STAGING_MIN_RESIDENT_BYTES,
            )),
            used_this_frame: false,
        }
    }
}

/// 为指定外部纹理描述构建覆盖全部 Mipmap 层级的 `VkBufferImageCopy` 区域列表。
fn build_mip_copy_regions(
    desc: ManagedExternalTextureDesc,
    base_offset: u64,
) -> Result<Vec<vk::BufferImageCopy>, GpuError> {
    let mut regions = Vec::with_capacity(desc.mip_levels as usize);
    let mut offset = base_offset;
    for level in 0..desc.mip_levels {
        let Some((mip_w, mip_h)) = desc.mip_extent(level) else {
            return Err(GpuError::InvalidArgument(format!(
                "invalid mip level {level}"
            )));
        };
        let level_bytes = desc.expected_mip_byte_len(level)? as u64;
        regions.push(
            vk::BufferImageCopy::default()
                .buffer_offset(offset)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(level)
                        .base_array_layer(0)
                        .layer_count(1),
                )
                .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                .image_extent(vk::Extent3D {
                    width: mip_w,
                    height: mip_h,
                    depth: 1,
                }),
        );
        offset = offset.saturating_add(level_bytes);
    }
    Ok(regions)
}

/// 将 RGBA8 像素上传命令直接录制到启动合并批次中（零中间 `queue_wait_idle`）。
#[allow(dead_code)]
pub(crate) fn record_upload_rgba8_to_image(
    gpu: &Gpu,
    batch: &mut crate::device::StartupUploadBatch<'_>,
    image: vk::Image,
    desc: ManagedExternalTextureDesc,
    old_layout: vk::ImageLayout,
    pixels: &[u8],
) -> Result<(), GpuError> {
    let expected = desc.total_bytes() as usize;
    if pixels.len() != expected {
        return Err(GpuError::InvalidArgument(format!(
            "external texture pixel length mismatch: expected {expected} bytes, got {}",
            pixels.len()
        )));
    }
    let staging = gpu.create_buffer(
        expected as u64,
        vk::BufferUsageFlags::TRANSFER_SRC,
        MemoryKind::HostVisible,
        "external-texture-startup-staging",
    )?;
    let Some(dst) = staging.host_ptr(0) else {
        // SAFETY: 暂存缓冲区尚未被命令缓冲区引用。
        unsafe { gpu.destroy_buffer(&staging) };
        return Err(GpuError::Allocation(
            "external texture staging buffer is not host-mapped".into(),
        ));
    };
    let mut regions = Vec::with_capacity(desc.mip_levels as usize);
    let mut buffer_offset = 0u64;
    for level in 0..desc.mip_levels {
        let Some((mip_w, mip_h)) = desc.mip_extent(level) else {
            // SAFETY: 暂存缓冲区尚未被命令缓冲区引用。
            unsafe { gpu.destroy_buffer(&staging) };
            return Err(GpuError::InvalidArgument(format!(
                "invalid mip level {level} for external texture"
            )));
        };
        regions.push(
            vk::BufferImageCopy::default()
                .buffer_offset(buffer_offset)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(level)
                        .base_array_layer(0)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D {
                    width: mip_w,
                    height: mip_h,
                    depth: 1,
                }),
        );
        buffer_offset += u64::from(mip_w) * u64::from(mip_h) * 4;
    }
    let (src_stage, src_access) = if old_layout == vk::ImageLayout::UNDEFINED {
        (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
    } else {
        (
            vk::PipelineStageFlags2::FRAGMENT_SHADER,
            vk::AccessFlags2::SHADER_SAMPLED_READ,
        )
    };
    let to_copy = [external_image_barrier(
        image,
        old_layout,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        src_stage,
        src_access,
        vk::PipelineStageFlags2::COPY,
        vk::AccessFlags2::TRANSFER_WRITE,
        desc.mip_levels,
    )];
    let to_shader_read = [external_image_barrier(
        image,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        vk::PipelineStageFlags2::COPY,
        vk::AccessFlags2::TRANSFER_WRITE,
        vk::PipelineStageFlags2::FRAGMENT_SHADER,
        vk::AccessFlags2::SHADER_SAMPLED_READ,
        desc.mip_levels,
    )];
    let cmd = batch.cmd();
    // SAFETY: `dst` 指向已映射暂存缓冲区，`cmd` 处于合法录制状态，暂存缓冲由 `batch` 托管至提交完成。
    unsafe {
        core::ptr::copy_nonoverlapping(pixels.as_ptr(), dst, pixels.len());
        gpu.flush(&staging, 0, expected as u64);
        gpu.device.cmd_pipeline_barrier2(
            cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&to_copy),
        );
        gpu.device.cmd_copy_buffer_to_image(
            cmd,
            staging.raw,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &regions,
        );
        gpu.device.cmd_pipeline_barrier2(
            cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&to_shader_read),
        );
    }
    batch.track_staging(staging);
    batch.mark_recorded();
    Ok(())
}

/// 托管外部纹理子管理器：维护活跃纹理表、Win32 导入纹理表、帧初异步 Staging 环与延迟销毁队列。
#[derive(Debug)]
pub(crate) struct ExternalTextureManager {
    managed: HashMap<u32, ManagedExternalTexture>,
    imported: HashMap<u32, OwnedImportedTexture>,
    slot_generations: HashMap<u32, u64>,
    next_generation: u64,
    deferred_destroys: DeferredDestroyQueue<(u32, ManagedExternalTexture)>,
    deferred_imported_destroys: DeferredDestroyQueue<(u32, OwnedImportedTexture)>,
    pending_imported_transitions: Vec<PendingImportedTransition>,
    /// 按 `frames_in_flight` 分槽隔离的持久化异步 Staging 环（懒分配显存）。
    staging_slots: Vec<ExternalStagingSlot>,
    /// 待在帧初主命令缓冲区批量录制的外部纹理像素上传队列。
    pending_uploads: Vec<PendingExternalUpload>,
    /// 因扩容/缩容/一次性大图退役的旧 Staging 缓冲延迟销毁队列。
    deferred_staging: DeferredDestroyQueue<Buffer>,
    /// 同步阻塞上传计数（帧初异步化后恒为 0）。
    sync_upload_count: u64,
    /// 已通过帧初主命令缓冲区异步录制的外部纹理上传累计次数。
    async_upload_count: u64,
}

impl Default for ExternalTextureManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ExternalTextureManager {
    /// 创建空的托管外部纹理管理器（默认 2 个在飞帧 Staging 槽位，懒分配显存）。
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::new_with_frames(2)
    }

    /// 按在飞帧数创建托管外部纹理管理器（各槽位 Staging 缓冲按需懒分配）。
    #[must_use]
    pub(crate) fn new_with_frames(frames_in_flight: usize) -> Self {
        let slot_count = frames_in_flight.max(1);
        let mut staging_slots = Vec::with_capacity(slot_count);
        for _ in 0..slot_count {
            staging_slots.push(ExternalStagingSlot::new());
        }
        Self {
            managed: HashMap::new(),
            imported: HashMap::new(),
            slot_generations: HashMap::new(),
            next_generation: 0,
            deferred_destroys: DeferredDestroyQueue::new(),
            deferred_imported_destroys: DeferredDestroyQueue::new(),
            pending_imported_transitions: Vec::new(),
            staging_slots,
            pending_uploads: Vec::new(),
            deferred_staging: DeferredDestroyQueue::new(),
            sync_upload_count: 0,
            async_upload_count: 0,
        }
    }

    /// 返回当前排队待在帧初录制的外部纹理上传任务数量。
    #[must_use]
    pub(crate) fn pending_upload_count(&self) -> usize {
        self.pending_uploads.len()
    }

    /// 返回同步阻塞上传次数（异步化后恒为 0）。
    #[must_use]
    pub(crate) const fn sync_upload_count(&self) -> u64 {
        self.sync_upload_count
    }

    /// 返回通过帧初主命令缓冲区异步录制的外部纹理上传累计次数。
    #[must_use]
    pub(crate) const fn async_upload_count(&self) -> u64 {
        self.async_upload_count
    }

    /// 返回外部纹理异步 Staging 环及延迟销毁队列占用的宿主可见总字节数。
    #[must_use]
    pub(crate) fn staging_bytes(&self) -> u64 {
        let active = self
            .staging_slots
            .iter()
            .filter_map(|s| s.buffer.as_ref().map(|b| b.size))
            .fold(0u64, u64::saturating_add);
        active.saturating_add(self.deferred_staging_bytes())
    }

    /// 返回处于延迟销毁队列等待围栏退役的外部纹理 Staging 缓冲字节数。
    #[must_use]
    pub(crate) fn deferred_staging_bytes(&self) -> u64 {
        self.deferred_staging
            .iter()
            .fold(0u64, |acc, buf| acc.saturating_add(buf.size))
    }

    /// 将像素上传任务推入帧初异步队列；若同一槽位已有未录制任务则原地覆写合批。
    fn enqueue_upload(&mut self, slot: u32, desc: ManagedExternalTextureDesc, data: Vec<u8>) {
        if let Some(existing) = self.pending_uploads.iter_mut().find(|u| u.slot == slot) {
            existing.desc = desc;
            existing.data = data;
        } else {
            self.pending_uploads
                .push(PendingExternalUpload { slot, desc, data });
        }
    }

    fn bump_slot_generation(&mut self, slot: u32) -> u64 {
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.slot_generations.insert(slot, self.next_generation);
        self.next_generation
    }

    /// 查询指定外部纹理槽位当前的单调递增代次（消除句柄值复用 ABA 风险）。
    #[must_use]
    pub(crate) fn slot_generation(&self, slot: u32) -> Option<u64> {
        if self.contains(slot) {
            self.slot_generations.get(&slot).copied()
        } else {
            None
        }
    }

    /// 检查 `slot` 是否属于当前托管或导入的外部纹理。
    #[must_use]
    pub(crate) fn contains(&self, slot: u32) -> bool {
        self.managed.contains_key(&slot) || self.imported.contains_key(&slot)
    }

    /// 登记通过 Win32 零拷贝导入的外部纹理资源，使其随槽位释放与渲染器销毁自动回收。
    #[cfg_attr(
        not(windows),
        expect(dead_code, reason = "only used by Win32 external image import")
    )]
    pub(crate) fn register_imported(&mut self, imported: ImportedExternalTexture) {
        let slot = imported.bindless_slot;
        self.imported.insert(
            slot,
            OwnedImportedTexture {
                imported,
                heap_lease: None,
            },
        );
        self.bump_slot_generation(slot);
    }

    /// 登记非阻塞导入的外部纹理，并将初始 `UNDEFINED -> SHADER_READ_ONLY_OPTIMAL` 屏障推入帧初录制队列。
    #[cfg_attr(
        not(windows),
        expect(
            dead_code,
            reason = "only used by Win32 non-blocking external image import"
        )
    )]
    pub(crate) fn register_imported_non_blocking(
        &mut self,
        imported: ImportedExternalTexture,
        heap_lease: Option<HeapLeaseId>,
        aspect_mask: vk::ImageAspectFlags,
        mip_levels: u32,
        array_layers: u32,
    ) {
        let slot = imported.bindless_slot;
        self.pending_imported_transitions
            .push(PendingImportedTransition {
                image: imported.image,
                aspect_mask,
                mip_levels: mip_levels.max(1),
                array_layers: array_layers.max(1),
            });
        self.imported.insert(
            slot,
            OwnedImportedTexture {
                imported,
                heap_lease,
            },
        );
        self.bump_slot_generation(slot);
    }

    /// 将所有新导入但尚未完成初始布局过渡的外部纹理屏障批量录制至帧初命令缓冲区（零阻塞同步）。
    pub(crate) fn record_pending_transitions(&mut self, gpu: &Gpu, cmd: vk::CommandBuffer) {
        if self.pending_imported_transitions.is_empty() {
            return;
        }
        let pending = core::mem::take(&mut self.pending_imported_transitions);
        let barriers: Vec<vk::ImageMemoryBarrier2<'_>> = pending
            .iter()
            .map(|t| {
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .src_access_mask(vk::AccessFlags2::NONE)
                    .dst_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    )
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .dst_queue_family_index(gpu.families.graphics)
                    .image(t.image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(t.aspect_mask)
                            .level_count(t.mip_levels)
                            .layer_count(t.array_layers),
                    )
            })
            .collect();
        // SAFETY: `cmd` 处于帧初录制状态，所有导入图像句柄均在活跃表中存活。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barriers),
            );
        }
    }

    /// 查询指定外部槽位对应的托管纹理描述；若槽位未托管则返回 `None`。
    #[must_use]
    pub(crate) fn desc(&self, slot: u32) -> Option<ManagedExternalTextureDesc> {
        self.managed.get(&slot).map(|tex| tex.desc)
    }

    /// 查询指定托管外部纹理的图像视图。
    #[must_use]
    pub(crate) fn slot_view(&self, slot: u32) -> Option<vk::ImageView> {
        self.managed
            .get(&slot)
            .map(|tex| tex.view)
            .or_else(|| self.imported.get(&slot).map(|imp| imp.imported.view))
    }

    /// 查询指定托管外部纹理的底层图像句柄与图像视图。
    #[must_use]
    pub(crate) fn slot_image_and_view(&self, slot: u32) -> Option<(vk::Image, vk::ImageView)> {
        self.managed
            .get(&slot)
            .map(|tex| (tex.image, tex.view))
            .or_else(|| {
                self.imported
                    .get(&slot)
                    .map(|imp| (imp.imported.image, imp.imported.view))
            })
    }

    /// 当前处于延迟销毁队列中等待在飞帧退役的托管外部纹理数量。
    #[must_use]
    pub(crate) fn pending_destroys(&self) -> usize {
        self.deferred_destroys.len() + self.deferred_imported_destroys.len()
    }

    pub(crate) fn active_count(&self) -> usize {
        self.managed.len() + self.imported.len()
    }

    /// 枚举当前所有活跃托管外部纹理及延迟销毁队列字节数。
    #[must_use]
    pub(crate) fn entry_infos(&self) -> (Vec<ExternalTextureEntryInfo>, u64) {
        let mut entries: Vec<ExternalTextureEntryInfo> = self
            .managed
            .iter()
            .map(|(&slot, entry)| ExternalTextureEntryInfo {
                slot,
                desc: entry.desc,
                storage_capable: entry.storage_capable,
                allocation_bytes: entry.allocation_bytes,
                estimated_bytes: entry.desc.total_bytes(),
                debug_label: entry.debug_label.clone(),
            })
            .collect();
        entries.sort_unstable_by_key(|e| e.slot);
        let deferred = self.deferred_destroys.iter().fold(0u64, |acc, (_, entry)| {
            acc.saturating_add(entry.allocation_bytes)
        });
        (entries, deferred)
    }

    /// 当前活跃及延迟销毁队列中所有托管外部纹理占用的显存总字节数。
    #[must_use]
    pub(crate) fn vram_bytes(&self) -> u64 {
        let active = self
            .managed
            .values()
            .fold(0u64, |acc, tex| acc.saturating_add(tex.allocation_bytes));
        let deferred = self.deferred_destroys.iter().fold(0u64, |acc, (_, tex)| {
            acc.saturating_add(tex.allocation_bytes)
        });
        active.saturating_add(deferred)
    }

    /// 上传通用格式像素数据（支持 `Rgba8Unorm`/`Bgra8Unorm`/`Rgba16Float`/`R32Float` 与多级 Mipmap 链）并托管槽位。
    pub(crate) fn upload_texture(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        desc: ManagedExternalTextureDesc,
        data: &[u8],
    ) -> Result<u32, GpuError> {
        self.upload_texture_labeled(gpu, pipelines, external_slots, desc, data, None)
    }

    /// 上传通用格式像素数据并附加可选语义调试标签（空字符串归一化为 `None`）。
    pub(crate) fn upload_texture_labeled(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        desc: ManagedExternalTextureDesc,
        data: &[u8],
        debug_label: Option<&str>,
    ) -> Result<u32, GpuError> {
        desc.validate_bytes(data)?;
        let slot = external_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "all {EXTERNAL_TEXTURE_SLOTS} external bindless slots are in use"
            ))
        })?;
        let texture = match create_managed_external_image(gpu, desc) {
            Ok(tex) => tex,
            Err(error) => {
                external_slots.release(slot);
                return Err(error);
            }
        };
        let effective_filter = resolve_effective_filter(
            desc.format,
            desc.filter,
            supports_linear_filter(gpu, desc.format),
        );
        let sampler = pipelines.sampler_for(effective_filter, desc.address_mode);
        if let Err(error) = pipelines.bind_external_texture(gpu, slot, texture.view, sampler) {
            // SAFETY: 描述符绑定失败，无帧引用该纹理，可立即销毁。
            unsafe { texture.destroy(gpu) };
            external_slots.release(slot);
            return Err(error);
        }
        let mut texture = texture;
        texture.desc.filter = effective_filter;
        texture.debug_label = debug_label
            .filter(|label| !label.is_empty())
            .map(str::to_owned);
        self.managed.insert(slot, texture);
        self.bump_slot_generation(slot);
        // 像素拷贝推入帧初异步队列，由 `record_pending_uploads` 统一经 Staging 环录制，零同步阻塞。
        self.enqueue_upload(slot, desc, data.to_vec());
        Ok(slot)
    }

    /// 上传 RGBA8 像素并由管理器全权托管该外部 Bindless 纹理槽。
    pub(crate) fn upload_rgba8(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        desc: ManagedExternalTextureDesc,
        rgba: &[u8],
    ) -> Result<u32, GpuError> {
        desc.validate_rgba(rgba)?;
        self.upload_texture(gpu, pipelines, external_slots, desc, rgba)
    }

    /// 上传 BGRA8 像素并由管理器全权托管该外部 Bindless 纹理槽。
    pub(crate) fn upload_bgra8(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        desc: ManagedExternalTextureDesc,
        bgra: &[u8],
    ) -> Result<u32, GpuError> {
        desc.validate_bgra(bgra)?;
        self.upload_texture(gpu, pipelines, external_slots, desc, bgra)
    }

    /// 动态切换已托管外部纹理槽的采样过滤与 UV 寻址模式（零像素重传）。
    pub(crate) fn set_sampler(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        slot: u32,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot ({EXTERNAL_TEXTURE_BASE}..{MAX_RGBA_BINDLESS_SLOTS})"
            )));
        }
        if let Some(texture) = self.managed.get_mut(&slot) {
            let effective_filter = resolve_effective_filter(
                texture.desc.format,
                filter,
                supports_linear_filter(gpu, texture.desc.format),
            );
            let sampler = pipelines.sampler_for(effective_filter, address_mode);
            pipelines.bind_external_texture(gpu, slot, texture.view, sampler)?;
            texture.desc.filter = effective_filter;
            texture.desc.address_mode = address_mode;
            return Ok(());
        }
        if let Some(imported) = self.imported.get(&slot) {
            let sampler = pipelines.sampler_for(filter, address_mode);
            pipelines.bind_external_texture(gpu, slot, imported.imported.view, sampler)?;
            return Ok(());
        }
        Err(GpuError::InvalidArgument(format!(
            "bindless slot {slot} is not a managed external texture"
        )))
    }

    /// 对已托管外部纹理槽执行同尺寸/同格式/同 Mip 数的原地像素覆写（排入帧初异步 Staging 队列）。
    pub(crate) fn update_texture(
        &mut self,
        _gpu: &Gpu,
        slot: u32,
        data: &[u8],
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot ({EXTERNAL_TEXTURE_BASE}..{MAX_RGBA_BINDLESS_SLOTS})"
            )));
        }
        let Some(texture) = self.managed.get(&slot) else {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not a managed external texture"
            )));
        };
        let desc = texture.desc;
        desc.validate_bytes(data)?;
        self.enqueue_upload(slot, desc, data.to_vec());
        Ok(())
    }

    /// 对已托管外部纹理槽按逐级 Mipmap 切片执行原地像素覆写（排入帧初异步 Staging 队列）。
    pub(crate) fn update_texture_mips(
        &mut self,
        _gpu: &Gpu,
        slot: u32,
        mips: &[&[u8]],
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot ({EXTERNAL_TEXTURE_BASE}..{MAX_RGBA_BINDLESS_SLOTS})"
            )));
        }
        let Some(texture) = self.managed.get(&slot) else {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not a managed external texture"
            )));
        };
        let desc = texture.desc;
        let packed = desc.pack_mip_slices(mips)?;
        self.enqueue_upload(slot, desc, packed);
        Ok(())
    }

    /// 对已托管外部 RGBA8 纹理槽执行同尺寸原地像素覆写（排入帧初异步 Staging 队列）。
    pub(crate) fn update_rgba8(
        &mut self,
        gpu: &Gpu,
        slot: u32,
        rgba: &[u8],
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot ({EXTERNAL_TEXTURE_BASE}..{MAX_RGBA_BINDLESS_SLOTS})"
            )));
        }
        let Some(texture) = self.managed.get(&slot) else {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not a managed external texture"
            )));
        };
        texture.desc.validate_rgba(rgba)?;
        self.update_texture(gpu, slot, rgba)
    }

    /// 对已托管外部 BGRA8 纹理槽执行同尺寸原地像素覆写（排入帧初异步 Staging 队列）。
    pub(crate) fn update_bgra8(
        &mut self,
        gpu: &Gpu,
        slot: u32,
        bgra: &[u8],
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot ({EXTERNAL_TEXTURE_BASE}..{MAX_RGBA_BINDLESS_SLOTS})"
            )));
        }
        let Some(texture) = self.managed.get(&slot) else {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not a managed external texture"
            )));
        };
        texture.desc.validate_bgra(bgra)?;
        self.update_texture(gpu, slot, bgra)
    }

    /// 将托管或导入外部纹理连同其 Bindless 槽位推入延迟销毁队列。
    ///
    /// 本方法不立即覆写描述符也不提前归还槽位，留待 [`Self::reclaim_deferred`] 在对应在飞帧
    /// 围栏退役后严格按 `unbind_external_texture` → `destroy` → `external_slots.release` 顺序执行，
    /// 防止触发 `VUID-vkUpdateDescriptorSets-None-03047` 或在飞帧采样到复用槽位的 `UNDEFINED` 图像。
    pub(crate) fn destroy_texture(
        &mut self,
        frame_index: u64,
        frames_in_flight: u32,
        slot: u32,
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot"
            )));
        }
        if let Some(texture) = self.managed.remove(&slot) {
            self.slot_generations.remove(&slot);
            self.pending_uploads.retain(|u| u.slot != slot);
            self.deferred_destroys
                .defer(frame_index, frames_in_flight, (slot, texture));
            return Ok(());
        }
        if let Some(imported) = self.imported.remove(&slot) {
            self.slot_generations.remove(&slot);
            self.pending_imported_transitions
                .retain(|t| t.image != imported.imported.image);
            self.deferred_imported_destroys
                .defer(frame_index, frames_in_flight, (slot, imported));
            return Ok(());
        }
        Err(GpuError::InvalidArgument(format!(
            "bindless slot {slot} is not a managed external texture"
        )))
    }

    /// 复用同尺寸可存储模糊输出槽位，或分配新的托管外部存储纹理槽位。
    ///
    /// 返回 `(dst_slot, dst_newly_created)`。
    pub(crate) fn ensure_blur_output_slot(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        output_slot: Option<u32>,
        dst_w: u32,
        dst_h: u32,
    ) -> Result<(u32, bool), GpuError> {
        if let Some(existing_slot) = output_slot
            && let Some(existing) = self.managed.get(&existing_slot)
            && existing.storage_capable
            && existing.desc.width == dst_w
            && existing.desc.height == dst_h
            && existing.desc.format == ExternalTextureFormat::Rgba8Unorm
        {
            return Ok((existing_slot, false));
        }
        let slot = self.allocate_blur_output_slot(gpu, pipelines, external_slots, dst_w, dst_h)?;
        Ok((slot, true))
    }

    /// 分配支持计算存储写入的托管外部模糊输出纹理并绑定至新 Bindless 槽位。
    fn allocate_blur_output_slot(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        dst_w: u32,
        dst_h: u32,
    ) -> Result<u32, GpuError> {
        let slot = external_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "all {EXTERNAL_TEXTURE_SLOTS} external bindless slots are in use"
            ))
        })?;
        let desc = ManagedExternalTextureDesc::new(dst_w, dst_h, false);
        let texture = match create_managed_external_storage_image(gpu, desc) {
            Ok(tex) => tex,
            Err(error) => {
                external_slots.release(slot);
                return Err(error);
            }
        };
        let sampler = pipelines.sampler_for(desc.filter, desc.address_mode);
        if let Err(error) = pipelines.bind_external_texture(gpu, slot, texture.view, sampler) {
            // SAFETY: 绑定失败且无帧引用，可立即销毁纹理对象。
            unsafe { texture.destroy(gpu) };
            external_slots.release(slot);
            return Err(error);
        }
        self.managed.insert(slot, texture);
        self.bump_slot_generation(slot);
        Ok(slot)
    }

    /// 将当前排队的所有外部纹理像素上传任务写入 `frame_slot` 对应的持久化异步 Staging 环，
    /// 并录制非阻塞屏障转换与 `vkCmdCopyBufferToImage` 命令（零 `end_single_time` 同步等待）。
    pub(crate) fn record_pending_uploads(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        self.record_pending_uploads_inner(
            gpu,
            cmd,
            Some(frame_slot),
            current_frame,
            frames_in_flight,
        )
    }

    /// 使用一次性延迟回收 Staging 缓冲将排队中的外部纹理像素上传录制到外部命令缓冲区（供非主帧读回路径复用，零 `end_single_time`）。
    pub(crate) fn record_pending_uploads_oneshot(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        self.record_pending_uploads_inner(gpu, cmd, None, current_frame, frames_in_flight)
    }

    fn record_pending_uploads_inner(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: Option<usize>,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        if self.pending_uploads.is_empty() {
            return Ok(());
        }
        let copy_align = gpu
            .properties
            .limits
            .optimal_buffer_copy_offset_alignment
            .max(16);

        // 先计算存活上传任务的偏移排布与总 Staging 字节数，确保扩容失败时不丢失批次。
        let mut plan: Vec<(usize, u64, Vec<vk::BufferImageCopy>)> =
            Vec::with_capacity(self.pending_uploads.len());
        let mut total_bytes = 0u64;
        for (idx, upload) in self.pending_uploads.iter().enumerate() {
            if !self.managed.contains_key(&upload.slot) || upload.data.is_empty() {
                continue;
            }
            let offset = align_up(total_bytes, copy_align);
            let regions = build_mip_copy_regions(upload.desc, offset)?;
            total_bytes = offset.saturating_add(upload.data.len() as u64);
            plan.push((idx, offset, regions));
        }
        if plan.is_empty() || total_bytes == 0 {
            self.pending_uploads.clear();
            return Ok(());
        }

        let mut oneshot_buffer: Option<Buffer> = None;
        let staging_raw: vk::Buffer;
        let mapped_base: *mut u8;
        let slot_idx_used: Option<usize>;

        if let Some(slot_hint) = frame_slot {
            let required_slots = (frames_in_flight.max(1) as usize).max(slot_hint + 1);
            while self.staging_slots.len() < required_slots {
                self.staging_slots.push(ExternalStagingSlot::new());
            }
            let slot_idx = slot_hint % self.staging_slots.len();
            let old_cap = self.staging_slots[slot_idx]
                .buffer
                .as_ref()
                .map_or(0, |b| b.size);
            let decision = self.staging_slots[slot_idx]
                .tracker
                .evaluate(old_cap, total_bytes);
            match decision {
                StagingDecision::Reuse => {
                    let buf = self.staging_slots[slot_idx]
                        .buffer
                        .as_ref()
                        .ok_or_else(|| {
                            GpuError::Allocation("external texture staging slot missing".into())
                        })?;
                    mapped_base = buf.host_ptr(0).ok_or_else(|| {
                        GpuError::Allocation("external texture staging buffer not mapped".into())
                    })?;
                    staging_raw = buf.raw;
                    slot_idx_used = Some(slot_idx);
                }
                StagingDecision::Grow { target_bytes }
                | StagingDecision::Shrink { target_bytes } => {
                    let new_buf = gpu.create_buffer(
                        target_bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "external-texture-async-staging",
                    )?;
                    let Some(ptr) = new_buf.host_ptr(0) else {
                        // SAFETY: 新建缓冲区尚未提交至任何命令缓冲区。
                        unsafe { gpu.destroy_buffer(&new_buf) };
                        return Err(GpuError::Allocation(
                            "external texture staging buffer not mapped".into(),
                        ));
                    };
                    staging_raw = new_buf.raw;
                    mapped_base = ptr;
                    if let Some(old_buf) = self.staging_slots[slot_idx].buffer.replace(new_buf) {
                        self.deferred_staging
                            .defer(current_frame, frames_in_flight, old_buf);
                    }
                    slot_idx_used = Some(slot_idx);
                }
                StagingDecision::OneShot { bytes } => {
                    let tmp = gpu.create_buffer(
                        bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "external-texture-oneshot-staging",
                    )?;
                    let Some(ptr) = tmp.host_ptr(0) else {
                        // SAFETY: 一次性缓冲区尚未提交至任何命令缓冲区。
                        unsafe { gpu.destroy_buffer(&tmp) };
                        return Err(GpuError::Allocation(
                            "external texture oneshot staging buffer not mapped".into(),
                        ));
                    };
                    staging_raw = tmp.raw;
                    mapped_base = ptr;
                    oneshot_buffer = Some(tmp);
                    slot_idx_used = None;
                }
            }
        } else {
            let tmp = gpu.create_buffer(
                total_bytes,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryKind::HostVisible,
                "external-texture-readback-staging",
            )?;
            let Some(ptr) = tmp.host_ptr(0) else {
                // SAFETY: 一次性缓冲区尚未提交至任何命令缓冲区。
                unsafe { gpu.destroy_buffer(&tmp) };
                return Err(GpuError::Allocation(
                    "external texture readback staging buffer not mapped".into(),
                ));
            };
            staging_raw = tmp.raw;
            mapped_base = ptr;
            oneshot_buffer = Some(tmp);
            slot_idx_used = None;
        }

        let pending = core::mem::take(&mut self.pending_uploads);
        // SAFETY: 所有偏移均在 `[0, total_bytes)` 范围内，且目标 Staging 槽位在当前帧独占。
        unsafe {
            for &(idx, offset, _) in &plan {
                let data = &pending[idx].data;
                core::ptr::copy_nonoverlapping(
                    data.as_ptr(),
                    mapped_base.add(offset as usize),
                    data.len(),
                );
            }
        }
        if let Some(ref tmp) = oneshot_buffer {
            // SAFETY: 本次写入区间 `[0..total_bytes)` 位于已映射的宿主可见 Staging 缓冲范围内。
            unsafe { gpu.flush(tmp, 0, total_bytes) };
        } else if let Some(slot_idx) = slot_idx_used
            && let Some(ref buf) = self.staging_slots[slot_idx].buffer
        {
            // SAFETY: 本次写入区间 `[0..total_bytes)` 位于已映射的宿主可见 Staging 缓冲范围内。
            unsafe { gpu.flush(buf, 0, total_bytes) };
            self.staging_slots[slot_idx].used_this_frame = true;
        }

        let mut to_copy: Vec<vk::ImageMemoryBarrier2<'static>> = Vec::with_capacity(plan.len());
        let mut to_read: Vec<vk::ImageMemoryBarrier2<'static>> = Vec::with_capacity(plan.len());
        let mut copy_ops: Vec<(vk::Image, Vec<vk::BufferImageCopy>)> =
            Vec::with_capacity(plan.len());

        for (idx, _, regions) in plan {
            let upload = &pending[idx];
            let Some(tex) = self.managed.get_mut(&upload.slot) else {
                continue;
            };
            let (src_stage, src_access) = if tex.layout == vk::ImageLayout::UNDEFINED {
                (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
            } else {
                (
                    vk::PipelineStageFlags2::FRAGMENT_SHADER
                        | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                )
            };
            to_copy.push(external_image_barrier(
                tex.image,
                tex.layout,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                src_stage,
                src_access,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_WRITE,
                tex.desc.mip_levels,
            ));
            to_read.push(external_image_barrier(
                tex.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_WRITE,
                vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                tex.desc.mip_levels,
            ));
            tex.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            copy_ops.push((tex.image, regions));
        }

        if !copy_ops.is_empty() {
            // SAFETY: `cmd` 处于帧初录制状态，所有源缓冲与目标图像均存活至该帧围栏退役。
            unsafe {
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_copy),
                );
                for (image, regions) in &copy_ops {
                    gpu.device.cmd_copy_buffer_to_image(
                        cmd,
                        staging_raw,
                        *image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        regions,
                    );
                }
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_read),
                );
            }
            self.async_upload_count = self
                .async_upload_count
                .saturating_add(copy_ops.len() as u64);
        }

        if let Some(tmp) = oneshot_buffer {
            self.deferred_staging.defer_current_frame_submission(
                current_frame,
                frames_in_flight,
                tmp,
            );
        }
        Ok(())
    }

    /// 回收已完成全部在飞帧引用的延迟销毁外部纹理与 Staging 缓冲，并在持续低水位时弹性缩容。
    ///
    /// 当延迟销毁纹理的在飞帧围栏退役后，严格按
    /// `unbind_external_texture` → `destroy` → `external_slots.release` 顺序执行，
    /// 确保不会触发 `VUID-vkUpdateDescriptorSets-None-03047`。
    #[expect(
        clippy::too_many_arguments,
        reason = "deferred reclamation requires device, pipelines, slot allocator, heap cache, and frame generation metadata"
    )]
    pub(crate) fn reclaim_deferred(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        heap_cache: &mut ExternalHeapCache,
        completed_generation: u64,
        retired_frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) {
        self.deferred_destroys
            .drain_ready_with(completed_generation, |(slot, texture)| {
                let _ = pipelines.unbind_external_texture(gpu, slot);
                // SAFETY: 对应在飞帧围栏已退役且描述符已解绑，GPU 不再引用该纹理。
                unsafe { texture.destroy(gpu) };
                external_slots.release(slot);
            });
        self.deferred_imported_destroys.drain_ready_with(
            completed_generation,
            |(slot, imported)| {
                let _ = pipelines.unbind_external_texture(gpu, slot);
                // SAFETY: 对应在飞帧围栏已退役且描述符已解绑，GPU 不再引用该导入纹理。
                unsafe { imported.destroy(gpu, heap_cache) };
                external_slots.release(slot);
            },
        );
        self.deferred_staging
            .drain_ready_with(completed_generation, |buffer| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再读取该 Staging 缓冲。
                unsafe { gpu.destroy_buffer(&buffer) };
            });
        if !self.staging_slots.is_empty() {
            let slot_idx = retired_frame_slot % self.staging_slots.len();
            let slot = &mut self.staging_slots[slot_idx];
            if !slot.used_this_frame {
                let old_cap = slot.buffer.as_ref().map_or(0, |b| b.size);
                if old_cap > 0
                    && let StagingDecision::Shrink { target_bytes } =
                        slot.tracker.evaluate(old_cap, 0)
                    && let Ok(new_buf) = gpu.create_buffer(
                        target_bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "external-texture-async-staging",
                    )
                    && let Some(old_buf) = slot.buffer.replace(new_buf)
                {
                    self.deferred_staging
                        .defer(current_frame, frames_in_flight, old_buf);
                }
            }
            slot.used_this_frame = false;
        }
    }

    /// 销毁全部存活及延迟销毁队列中的托管外部纹理与异步 Staging 缓冲。
    ///
    /// # Safety
    /// 调用方须确保设备已空闲且引用这些视图的描述符集已销毁。
    pub(crate) unsafe fn destroy(&mut self, gpu: &Gpu, heap_cache: &mut ExternalHeapCache) {
        self.slot_generations.clear();
        self.pending_imported_transitions.clear();
        self.pending_uploads.clear();
        for slot in &mut self.staging_slots {
            if let Some(buf) = slot.buffer.take() {
                // SAFETY: 设备已空闲，可直接销毁 Staging 缓冲。
                unsafe { gpu.destroy_buffer(&buf) };
            }
            slot.tracker.reset();
            slot.used_this_frame = false;
        }
        self.deferred_staging.drain_all_with(|buffer| {
            // SAFETY: 设备已空闲，可立即排空全部延迟销毁 Staging 缓冲。
            unsafe { gpu.destroy_buffer(&buffer) };
        });
        for (_, texture) in self.managed.drain() {
            // SAFETY: 设备已空闲，可直接销毁托管外部纹理。
            unsafe { texture.destroy(gpu) };
        }
        for (_, imported) in self.imported.drain() {
            // SAFETY: 设备已空闲，可直接销毁 Win32 导入外部纹理。
            unsafe { imported.destroy(gpu, heap_cache) };
        }
        self.deferred_destroys.drain_all_with(|(_, texture)| {
            // SAFETY: 设备已空闲，可立即排空全部延迟销毁对象。
            unsafe { texture.destroy(gpu) };
        });
        self.deferred_imported_destroys
            .drain_all_with(|(_, imported)| {
                // SAFETY: 设备已空闲，可立即排空全部延迟销毁导入对象。
                unsafe { imported.destroy(gpu, heap_cache) };
            });
    }
}

/// 单个托管外部纹理的只读显存元信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternalTextureEntryInfo {
    pub slot: u32,
    pub desc: ManagedExternalTextureDesc,
    pub storage_capable: bool,
    pub allocation_bytes: u64,
    pub estimated_bytes: u64,
    pub debug_label: Option<String>,
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{
        ExternalTextureFormat, ExternalTextureManager, ManagedExternalTextureDesc,
        resolve_effective_filter,
    };
    use crate::device::GpuError;
    use crate::pipeline::{EXTERNAL_TEXTURE_BASE, ExternalTextureFilter};

    #[test]
    fn managed_external_desc_validates_dimensions_and_byte_length() {
        let linear = ManagedExternalTextureDesc::new(4, 3, false);
        assert_eq!(linear.vk_format(), vk::Format::R8G8B8A8_UNORM);
        assert_eq!(linear.expected_byte_len().unwrap(), 48);
        assert_eq!(linear.validate_rgba(&[0u8; 48]).unwrap(), 48);

        let srgb = ManagedExternalTextureDesc::new(2, 2, true);
        // 统一使用 R8G8B8A8_UNORM，由片元着色器统一执行单次 srgb_to_linear 解码。
        assert_eq!(srgb.vk_format(), vk::Format::R8G8B8A8_UNORM);
        assert_eq!(srgb.expected_byte_len().unwrap(), 16);

        // 0 宽高必须返回 InvalidArgument。
        assert!(matches!(
            ManagedExternalTextureDesc::new(0, 4, false).validate_rgba(&[]),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            ManagedExternalTextureDesc::new(4, 0, true).validate_rgba(&[]),
            Err(GpuError::InvalidArgument(_))
        ));

        // 字节长度不足或超出均必须返回 InvalidArgument。
        assert!(matches!(
            linear.validate_rgba(&[0u8; 47]),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            linear.validate_rgba(&[0u8; 49]),
            Err(GpuError::InvalidArgument(_))
        ));

        // 极大尺寸触发乘法溢出时也必须安全返回 InvalidArgument。
        assert!(matches!(
            ManagedExternalTextureDesc::new(u32::MAX, u32::MAX, false).expected_byte_len(),
            Err(GpuError::InvalidArgument(_))
        ));
    }

    #[test]
    fn managed_external_desc_supports_hdr_r32f_and_mip_chains() {
        let hdr =
            ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
                .with_mip_levels(3);
        assert_eq!(hdr.vk_format(), vk::Format::R16G16B16A16_SFLOAT);
        assert!(hdr.format.is_linear());
        // 4x4*8 (128) + 2x2*8 (32) + 1x1*8 (8) = 168 字节
        assert_eq!(hdr.expected_byte_len().unwrap(), 168);
        assert_eq!(hdr.mip_extent(0), Some((4, 4)));
        assert_eq!(hdr.mip_extent(1), Some((2, 2)));
        assert_eq!(hdr.mip_extent(2), Some((1, 1)));
        assert_eq!(hdr.mip_extent(3), None);

        let r32f =
            ManagedExternalTextureDesc::new_with_format(4, 2, ExternalTextureFormat::R32Float)
                .with_mip_levels(3);
        assert_eq!(r32f.vk_format(), vk::Format::R32_SFLOAT);
        // 4x2*4 (32) + 2x1*4 (8) + 1x1*4 (4) = 44 字节
        assert_eq!(r32f.expected_byte_len().unwrap(), 44);

        // 超过最大层级数或 0 级均返回 InvalidArgument。
        assert!(matches!(
            hdr.with_mip_levels(4).expected_byte_len(),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            hdr.with_mip_levels(0).expected_byte_len(),
            Err(GpuError::InvalidArgument(_))
        ));
    }

    #[test]
    fn external_texture_manager_starts_empty() {
        let manager = ExternalTextureManager::new();
        assert!(!manager.contains(EXTERNAL_TEXTURE_BASE));
        assert_eq!(manager.desc(EXTERNAL_TEXTURE_BASE), None);
        assert_eq!(manager.slot_view(EXTERNAL_TEXTURE_BASE), None);
        assert_eq!(manager.slot_image_and_view(EXTERNAL_TEXTURE_BASE), None);
        assert_eq!(manager.pending_destroys(), 0);

        let default_manager = ExternalTextureManager::default();
        assert_eq!(default_manager.pending_destroys(), 0);
    }

    #[test]
    fn managed_external_desc_total_bytes_covers_formats_and_mip_chains() {
        // Rgba8Unorm 单层与多级 Mipmap。
        let rgba8_single = ManagedExternalTextureDesc::new(4, 3, false);
        assert_eq!(rgba8_single.total_bytes(), 48);
        let rgba8_mips = ManagedExternalTextureDesc::new(4, 4, false).with_mip_levels(3);
        // 4x4*4 (64) + 2x2*4 (16) + 1x1*4 (4) = 84 字节
        assert_eq!(rgba8_mips.total_bytes(), 84);

        // Rgba16Float 8K 单层与多级 Mipmap。
        let hdr_8k = ManagedExternalTextureDesc::new_with_format(
            7680,
            4320,
            ExternalTextureFormat::Rgba16Float,
        );
        assert_eq!(hdr_8k.total_bytes(), 265_420_800);
        let hdr_mips =
            ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float)
                .with_mip_levels(3);
        // 4x4*8 (128) + 2x2*8 (32) + 1x1*8 (8) = 168 字节
        assert_eq!(hdr_mips.total_bytes(), 168);

        // R32Float 单层与多级 Mipmap。
        let r32f_single =
            ManagedExternalTextureDesc::new_with_format(16, 8, ExternalTextureFormat::R32Float);
        assert_eq!(r32f_single.total_bytes(), 512);
        let r32f_mips =
            ManagedExternalTextureDesc::new_with_format(4, 2, ExternalTextureFormat::R32Float)
                .with_mip_levels(3);
        // 4x2*4 (32) + 2x1*4 (8) + 1x1*4 (4) = 44 字节
        assert_eq!(r32f_mips.total_bytes(), 44);

        // 非法零尺寸或零 Mip 返回 0；越界 Mip 层数按最大合法层级钳位。
        assert_eq!(
            ManagedExternalTextureDesc::new(0, 4, false).total_bytes(),
            0
        );
        assert_eq!(
            ManagedExternalTextureDesc::new(4, 0, false).total_bytes(),
            0
        );
        assert_eq!(hdr_mips.with_mip_levels(0).total_bytes(), 0);
        assert_eq!(hdr_mips.with_mip_levels(10).total_bytes(), 168);
    }

    #[test]
    fn resolve_effective_filter_downgrades_unsupported_float_linear() {
        // 不支持线性过滤时，浮点格式 Linear 请求必须安全降级为 Nearest。
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::R32Float,
                ExternalTextureFilter::Linear,
                false,
            ),
            ExternalTextureFilter::Nearest
        );
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::Rgba16Float,
                ExternalTextureFilter::Linear,
                false,
            ),
            ExternalTextureFilter::Nearest
        );

        // 支持线性过滤时，保留 Linear 请求。
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::R32Float,
                ExternalTextureFilter::Linear,
                true,
            ),
            ExternalTextureFilter::Linear
        );
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::Rgba16Float,
                ExternalTextureFilter::Linear,
                true,
            ),
            ExternalTextureFilter::Linear
        );

        // 显式请求 Nearest 时保持 Nearest；Rgba8Unorm 保留请求值。
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::R32Float,
                ExternalTextureFilter::Nearest,
                true,
            ),
            ExternalTextureFilter::Nearest
        );
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::Rgba16Float,
                ExternalTextureFilter::Nearest,
                false,
            ),
            ExternalTextureFilter::Nearest
        );
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::Rgba8Unorm,
                ExternalTextureFilter::Linear,
                true,
            ),
            ExternalTextureFilter::Linear
        );
        assert_eq!(
            resolve_effective_filter(
                ExternalTextureFormat::Rgba8Unorm,
                ExternalTextureFilter::Nearest,
                true,
            ),
            ExternalTextureFilter::Nearest
        );
    }

    #[test]
    fn managed_external_desc_supports_bgra8_unorm() {
        assert_eq!(
            ExternalTextureFormat::Bgra8Unorm.vk_format(),
            vk::Format::B8G8R8A8_UNORM
        );
        assert_eq!(ExternalTextureFormat::Bgra8Unorm.bytes_per_pixel(), 4);
        assert!(!ExternalTextureFormat::Bgra8Unorm.is_linear());
        assert_eq!(
            ExternalTextureFormat::from_vk_format(vk::Format::B8G8R8A8_UNORM),
            Some(ExternalTextureFormat::Bgra8Unorm)
        );
        assert_eq!(
            ExternalTextureFormat::from_vk_format(vk::Format::UNDEFINED),
            None
        );

        let bgra = ManagedExternalTextureDesc::new_bgra8(4, 3, true);
        assert_eq!(bgra.format, ExternalTextureFormat::Bgra8Unorm);
        assert_eq!(bgra.vk_format(), vk::Format::B8G8R8A8_UNORM);
        assert_eq!(bgra.expected_byte_len().unwrap(), 48);
        assert_eq!(bgra.validate_bgra(&[0u8; 48]).unwrap(), 48);
        assert!(matches!(
            bgra.validate_bgra(&[0u8; 44]),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            bgra.validate_rgba(&[0u8; 48]),
            Err(GpuError::InvalidArgument(_))
        ));
    }
}
