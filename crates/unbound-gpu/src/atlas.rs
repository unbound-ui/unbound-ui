//! GPU 侧字形与图像图集（按需分页懒分配）。
//!
//! 渲染器在主描述符集中绑定两组 Bindless 2D 纹理槽位：用于覆盖率字形的 `R8` 图集，
//! 以及用于彩色字形和图像的 `RGBA8` 图集。CPU 侧（`unbound-text` / `unbound-app`）负责货架装箱
//! 并决定每个字形或小图落在哪一页；本模块按需懒分配独立 2D GPU 纹理（首页 `512×512` 起步，
//! 按需按 `512 → 1024 → 2048` 翻倍扩容）并负责将像素搬运到对应位置。
//!
//! 冷启动时 R8 与 RGBA8 图集均不预分配第 0 页（0 页 = 0 MiB），全部层槽位在描述符中指向
//! 1×1 占位纹理；当 [`AtlasSet::upload_batch`] 首次写入任意层（含第 0 页）时按需懒创建对应
//! 2D 页并递增绑定代次，供渲染管线刷新 Bindless 描述符；长期空置的页可通过
//! [`AtlasTexture::free_page`] 释放并归还显存。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::staging_policy::{AdaptiveStagingTracker, StagingDecision, StagingShrinkPolicy};
use ash::vk;

/// 字形/图像同步图集持久化 Staging 缓冲区的最小常驻保底容量（256 KiB）。
const ATLAS_STAGING_MIN_RESIDENT_BYTES: u64 = 256 << 10;

/// 每个图集暴露的 Bindless 图层数量上限。
///
/// 必须与管线模块中的 `MAX_ATLAS_LAYERS` 一致：描述符数组大小在管线创建时固定。
pub const ATLAS_LAYERS: u32 = crate::pipeline::MAX_ATLAS_LAYERS;

/// 单张图集页的最大边长（纹素）。
pub const PAGE_SIZE: u32 = 2048;

/// 可变图集页尺寸阶梯（纹素边长）：首页 512 起步，写满后按需倍增至 1024 与 2048。
pub const ATLAS_PAGE_SIZE_TIERS: [u32; 3] = [512, 1024, 2048];

/// 单张图集页的初始边长（纹素）。
pub const INITIAL_PAGE_SIZE: u32 = ATLAS_PAGE_SIZE_TIERS[0];

/// 单张图集页的最大边长（纹素），等于 [`PAGE_SIZE`]。
pub const MAX_PAGE_SIZE: u32 = PAGE_SIZE;

/// 返回大于 `current` 的下一个图集页尺寸阶梯；已达最大尺寸时返回 `None`。
#[must_use]
pub const fn next_page_size_tier(current: u32) -> Option<u32> {
    if current < ATLAS_PAGE_SIZE_TIERS[0] {
        Some(ATLAS_PAGE_SIZE_TIERS[0])
    } else if current < ATLAS_PAGE_SIZE_TIERS[1] {
        Some(ATLAS_PAGE_SIZE_TIERS[1])
    } else if current < ATLAS_PAGE_SIZE_TIERS[2] {
        Some(ATLAS_PAGE_SIZE_TIERS[2])
    } else {
        None
    }
}

/// 返回能够容纳 `required_extent` 纹素边长的最小图集页尺寸阶梯；超出 [`MAX_PAGE_SIZE`] 时返回 `None`。
#[must_use]
pub const fn page_size_tier_for_extent(required_extent: u32) -> Option<u32> {
    if required_extent <= ATLAS_PAGE_SIZE_TIERS[0] {
        Some(ATLAS_PAGE_SIZE_TIERS[0])
    } else if required_extent <= ATLAS_PAGE_SIZE_TIERS[1] {
        Some(ATLAS_PAGE_SIZE_TIERS[1])
    } else if required_extent <= ATLAS_PAGE_SIZE_TIERS[2] {
        Some(ATLAS_PAGE_SIZE_TIERS[2])
    } else {
        None
    }
}

/// 按给定页边长计算纹素矩形 `(x, y, width, height)` 对应的归一化 UV 区域 `[u0, v0, u1, v1]`。
#[must_use]
pub const fn uv_rect_for_page_size(
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    page_size: u32,
) -> [f32; 4] {
    if page_size == 0 {
        return [0.0; 4];
    }
    let inv = 1.0 / page_size as f32;
    [
        x as f32 * inv,
        y as f32 * inv,
        x.saturating_add(width) as f32 * inv,
        y.saturating_add(height) as f32 * inv,
    ]
}

/// 当图集页保持左上角纹素坐标不变并从 `old_size` 扩容至 `new_size` 时，按比例重映射 UV 区域。
#[must_use]
pub const fn remap_uv_rect_for_page_resize(uv: [f32; 4], old_size: u32, new_size: u32) -> [f32; 4] {
    if old_size == 0 || new_size == 0 || old_size == new_size {
        return uv;
    }
    let scale = old_size as f32 / new_size as f32;
    [uv[0] * scale, uv[1] * scale, uv[2] * scale, uv[3] * scale]
}

/// 指定更新操作针对哪一个图集。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtlasKind {
    /// 单通道覆盖率图集（字形）。
    R8,
    /// 四通道彩色图集（Emoji、图像）。
    Rgba8,
}

impl AtlasKind {
    /// 该图集使用的 Vulkan 像素格式。
    #[must_use]
    pub const fn format(self) -> vk::Format {
        match self {
            Self::R8 => vk::Format::R8_UNORM,
            Self::Rgba8 => vk::Format::R8G8B8A8_UNORM,
        }
    }

    /// 每纹素占用的字节数。
    #[must_use]
    pub const fn bpp(self) -> u32 {
        match self {
            Self::R8 => 1,
            Self::Rgba8 => 4,
        }
    }

    /// 指定边长单张图集页（`page_size × page_size`）占用的估算显存字节数。
    #[must_use]
    pub const fn page_vram_bytes_for_size(self, page_size: u32) -> u64 {
        (page_size as u64)
            .saturating_mul(page_size as u64)
            .saturating_mul(self.bpp() as u64)
    }

    /// 初始档位单张图集页（`INITIAL_PAGE_SIZE × INITIAL_PAGE_SIZE`）占用的估算显存字节数。
    #[must_use]
    pub const fn initial_page_vram_bytes(self) -> u64 {
        self.page_vram_bytes_for_size(INITIAL_PAGE_SIZE)
    }

    /// 最大档位单张图集页（`PAGE_SIZE × PAGE_SIZE`）占用的估算显存字节数。
    #[must_use]
    pub const fn page_vram_bytes(self) -> u64 {
        self.page_vram_bytes_for_size(PAGE_SIZE)
    }
}

/// 计算指定已分配页数（按最大档位 `PAGE_SIZE`）对应的估算图集显存总字节数。
#[must_use]
pub const fn atlas_vram_bytes(r8_pages: u32, rgba_pages: u32) -> u64 {
    (r8_pages as u64)
        .saturating_mul(AtlasKind::R8.page_vram_bytes())
        .saturating_add((rgba_pages as u64).saturating_mul(AtlasKind::Rgba8.page_vram_bytes()))
}

/// 按给定单页边长计算指定已分配页数对应的估算图集显存总字节数。
#[must_use]
pub const fn atlas_vram_bytes_for_page_size(r8_pages: u32, rgba_pages: u32, page_size: u32) -> u64 {
    (r8_pages as u64)
        .saturating_mul(AtlasKind::R8.page_vram_bytes_for_size(page_size))
        .saturating_add(
            (rgba_pages as u64)
                .saturating_mul(AtlasKind::Rgba8.page_vram_bytes_for_size(page_size)),
        )
}

/// 返回图集页默认运行时图像用途标志（移除 `TRANSFER_SRC`，以恢复硬件隐式色彩压缩 DCC/CCS/AFBC）。
#[must_use]
pub const fn default_atlas_page_usage() -> vk::ImageUsageFlags {
    vk::ImageUsageFlags::from_raw(
        vk::ImageUsageFlags::SAMPLED.as_raw() | vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
    )
}

/// 按读回调试开关计算满尺图集页创建时使用的 Vulkan 图像用途标志。
#[must_use]
pub const fn atlas_page_usage(readback_enabled: bool) -> vk::ImageUsageFlags {
    if readback_enabled {
        vk::ImageUsageFlags::from_raw(
            default_atlas_page_usage().as_raw() | vk::ImageUsageFlags::TRANSFER_SRC.as_raw(),
        )
    } else {
        default_atlas_page_usage()
    }
}

/// 按目标页边长与读回调试开关计算图集页 Vulkan 图像用途标志。
///
/// 尚未达到上限 [`MAX_PAGE_SIZE`]（2048）的阶梯页（512/1024）需附带 `TRANSFER_SRC`，
/// 以便运行期 `512 → 1024 → 2048` 扩容时执行无损 GPU-to-GPU 像素迁移；
/// 满尺 2048 页不再继续扩容，默认省略 `TRANSFER_SRC` 以保留硬件隐式压缩（DCC/CCS/AFBC）。
#[must_use]
pub const fn atlas_page_usage_for_size(size: u32, readback_enabled: bool) -> vk::ImageUsageFlags {
    atlas_page_usage(readback_enabled || size < MAX_PAGE_SIZE)
}

/// 判断默认构造是否应开启图集读回用途（单元测试 `cfg(test)` 或环境变量 `UNBOUND_ATLAS_READBACK` 开启）。
fn default_readback_enabled() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(not(test))]
    {
        std::env::var_os("UNBOUND_ATLAS_READBACK").is_some_and(|v| v != "0" && !v.is_empty())
    }
}

/// 单张按需懒分配的可变尺寸独立 2D 图集页（`512×512 → 1024×1024 → 2048×2048`）。
#[derive(Debug)]
struct AtlasPage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    /// 当前图集页的边长（纹素，宽等于高）。
    size: u32,
    /// 该页创建时使用的 Vulkan 图像用途标志。
    usage: vk::ImageUsageFlags,
    /// 该页当前的 Vulkan 图像布局。
    ///
    /// 从未写入的页为 `UNDEFINED`；首次上传后转为 `SHADER_READ_ONLY_OPTIMAL`。
    /// 必须追踪布局，因为对同一页的第二次上传绝不能将 `old_layout` 声明为
    /// `UNDEFINED`，否则会丢弃该页中已有的字形或图像。
    layout: vk::ImageLayout,
    /// 驱动实际分配的设备本地显存字节数（`requirements.size`）。
    allocation_bytes: u64,
}

impl AtlasPage {
    /// 创建一张指定边长（`size × size`）的独立 2D 图集页及其设备本地显存与图像视图（初始布局为 `UNDEFINED`）。
    fn new_uninitialized(
        gpu: &Gpu,
        kind: AtlasKind,
        readback_enabled: bool,
        size: u32,
    ) -> Result<Self, GpuError> {
        let device = &gpu.device;
        let page_dim = page_size_tier_for_extent(size).unwrap_or(MAX_PAGE_SIZE);
        let usage = atlas_page_usage_for_size(page_dim, readback_enabled);
        // SAFETY: 在有效设备上创建 2D 图像、分配显存并创建视图；任一中途步骤失败均清理已创建句柄。
        unsafe {
            let image = device.create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(kind.format())
                    .extent(vk::Extent3D {
                        width: page_dim,
                        height: page_dim,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(usage)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )?;
            let requirements = device.get_image_memory_requirements(image);
            let Some(type_index) = gpu
                .memory_type_index_for_bits(requirements.memory_type_bits, MemoryKind::DeviceLocal)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation("no device-local memory".into()));
            };
            let memory = match device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(type_index),
                None,
            ) {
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
            let view = match device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(kind.format())
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(0)
                            .level_count(1)
                            .base_array_layer(0)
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
            Ok(Self {
                image,
                memory,
                view,
                size: page_dim,
                usage,
                layout: vk::ImageLayout::UNDEFINED,
                allocation_bytes: requirements.size,
            })
        }
    }

    /// 将新建图集页清零并转换至 `SHADER_READ_ONLY_OPTIMAL`，避免 Lavapipe 等驱动采样未初始化显存。
    ///
    /// # Safety
    /// `cmd` 必须处于合法录制状态且 `image` 归本图集持有。
    unsafe fn record_clear_to_read(gpu: &Gpu, cmd: vk::CommandBuffer, image: vk::Image) {
        let subresource_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);
        let to_clear = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::NONE)
            .src_access_mask(vk::AccessFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(subresource_range)];
        let to_read = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(subresource_range)];
        // SAFETY: 由调用方保证 `cmd` 处于录制状态且 `image` 合法。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_clear),
            );
            gpu.device.cmd_clear_color_image(
                cmd,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 0.0],
                },
                &[subresource_range],
            );
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        }
    }

    /// 扩容迁移时将旧页 `[0..src_size, 0..src_size]` 像素原地复制到新页左上角。
    ///
    /// # Safety
    /// 调用方须保证 `cmd` 处于合法录制状态，`src_image` 创建时包含 `TRANSFER_SRC`，
    /// 且 `dst_image` 创建时包含 `TRANSFER_DST`。
    unsafe fn record_copy_preserve(
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        src_image: vk::Image,
        src_layout: vk::ImageLayout,
        src_size: u32,
        dst_image: vk::Image,
    ) {
        let subresource_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);
        let src_to_copy = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .dst_stage_mask(vk::PipelineStageFlags2::COPY)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
            .old_layout(src_layout)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(src_image)
            .subresource_range(subresource_range);
        let dst_to_copy = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .dst_stage_mask(vk::PipelineStageFlags2::COPY)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(dst_image)
            .subresource_range(subresource_range);
        let barriers = [src_to_copy, dst_to_copy];
        let copy_region = [vk::ImageCopy::default()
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
                width: src_size,
                height: src_size,
                depth: 1,
            })];
        let src_to_read = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_READ)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(src_image)
            .subresource_range(subresource_range);
        let dst_to_read = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(dst_image)
            .subresource_range(subresource_range);
        let after_barriers = [src_to_read, dst_to_read];
        // SAFETY: 由调用方保证 `cmd` 处于录制状态且两张图像句柄合法。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barriers),
            );
            gpu.device.cmd_copy_image(
                cmd,
                src_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                dst_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &copy_region,
            );
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&after_barriers),
            );
        }
    }

    /// 创建一张指定边长（`size × size`）的独立 2D 图集页并通过单次命令完成清零初始化。
    fn new(
        gpu: &Gpu,
        kind: AtlasKind,
        readback_enabled: bool,
        size: u32,
    ) -> Result<Self, GpuError> {
        let mut page = Self::new_uninitialized(gpu, kind, readback_enabled, size)?;
        let cmd = match gpu.begin_single_time() {
            Ok(cmd) => cmd,
            Err(err) => {
                // SAFETY: 新建页尚未提交给任何命令缓冲区。
                unsafe { page.destroy(&gpu.device) };
                return Err(err);
            }
        };
        // SAFETY: `cmd` 归本调用所有且 `page.image` 刚创建完成。
        unsafe { Self::record_clear_to_read(gpu, *cmd, page.image) };
        if let Err(err) = gpu.end_single_time(cmd) {
            // SAFETY: 提交失败，新建页不再被 GPU 引用。
            unsafe { page.destroy(&gpu.device) };
            return Err(err);
        }
        page.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        Ok(page)
    }

    /// 销毁该页的视图、图像与显存。
    ///
    /// # Safety
    /// 设备必须仍处于存活且空闲状态，且该页不再被任何命令缓冲区或描述符引用。
    unsafe fn destroy(&self, device: &ash::Device) {
        // SAFETY: 由调用方保证设备存活且空闲。
        unsafe {
            device.destroy_image_view(self.view, None);
            device.destroy_image(self.image, None);
            device.free_memory(self.memory, None);
        }
    }
}

/// 单个已分配图集页的只读显存元信息。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtlasPageInfo {
    /// 页在绑定数组中的层下标。
    pub layer: u32,
    /// 页宽度（像素）。
    pub width: u32,
    /// 页高度（像素）。
    pub height: u32,
    /// Vulkan 像素格式。
    pub format: vk::Format,
    /// 驱动实际分配字节数（`requirements.size`）。
    pub allocation_bytes: u64,
    /// 理论估算字节数。
    pub estimated_bytes: u64,
}

/// 两个图集纹理之一（按需分页懒分配的独立 2D 纹理集合）。
///
/// 构造时不预分配任何页（包括第 0 页）；所有层在首次写入时由 [`Self::ensure_page_allocated`]
/// 按需懒创建，长期空置的页可通过 [`Self::free_page`] 释放并归还显存，使图集可在 `Arc`
/// 共享的同时维持零冷启动显存占用。
pub struct AtlasTexture {
    /// 允许按需扩展的最大层数上限。
    max_layers: u32,
    /// 按层索引存放的独立 2D 图集页；长度为 `max_layers`，构造时全为 `None`。
    pages: Mutex<Vec<Option<AtlasPage>>>,
    /// 当前已实际分配显存的页数（冷启动与全部释放后均为 `0`）。
    allocated_pages: AtomicU32,
    /// 绑定代次；每次新分配或释放单页均单调自增，供管线同步刷新 Bindless 描述符。
    binding_generation: AtomicU64,
    /// 新建图集页时是否附带 `TRANSFER_SRC` 读回用途标志（运行时默认关闭以恢复硬件隐式压缩）。
    readback_enabled: AtomicBool,
    kind: AtlasKind,
    /// 设备的共享句柄，使图集即便生命周期长于创建它的 [`Gpu`] 也能自行释放资源。
    lifetime: crate::device::DeviceLifetime,
    /// 图像释放后置为 true。
    ///
    /// 图集集合与应用层共享，因此渲染器会在设备销毁前显式释放图像；随后的 `Drop`
    /// 会发现图像已释放。该标志确保两条释放路径均幂等。
    freed: AtomicBool,
}

impl core::fmt::Debug for AtlasTexture {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AtlasTexture")
            .field("kind", &self.kind)
            .field("max_layers", &self.max_layers)
            .field(
                "allocated_pages",
                &self.allocated_pages.load(Ordering::Acquire),
            )
            .field(
                "binding_generation",
                &self.binding_generation.load(Ordering::Acquire),
            )
            .finish_non_exhaustive()
    }
}

impl AtlasTexture {
    /// 释放所有已分配的图集页（幂等：重复调用无副作用）。
    ///
    /// 渲染器在销毁设备前会显式释放图像；当图集生命周期长于设备时，则由 `Drop`
    /// 负责释放——除非设备已提前销毁，此时旧句柄已随设备失效，严禁再次触碰。
    pub fn free(&self) {
        if self.freed.swap(true, Ordering::AcqRel) {
            return;
        }
        let taken: Vec<AtlasPage> = self
            .pages
            .lock()
            .map(|mut pages| pages.iter_mut().filter_map(Option::take).collect())
            .unwrap_or_default();
        self.allocated_pages.store(0, Ordering::Release);
        if !self.lifetime.is_alive() {
            return;
        }
        let device = self.lifetime.device();
        for page in &taken {
            // SAFETY: 设备仍存活且页资源归本结构体独占；渲染器在调用前已等待设备空闲。
            unsafe {
                page.destroy(device);
            }
        }
    }
}

impl Drop for AtlasTexture {
    fn drop(&mut self) {
        // 图集可能比创建它的 `Gpu` 存活更久：应用层会在整个会话期间持有图集集合的 `Arc`。
        self.free();
    }
}

impl AtlasTexture {
    /// 创建按需分页图集，最大层数上限为 `layers`（至少为 1），冷启动不预分配任何页（含第 0 页）。
    ///
    /// 运行时默认关闭 `TRANSFER_SRC` 读回用途以恢复硬件隐式压缩；在 `cfg(test)` 单测或设置
    /// `UNBOUND_ATLAS_READBACK=1` 时默认开启。
    ///
    /// # Errors
    /// 保留 `Result` 签名以兼容既有调用方。
    pub fn new(gpu: &Gpu, kind: AtlasKind, layers: u32) -> Result<Self, GpuError> {
        Self::new_with_readback(gpu, kind, layers, default_readback_enabled())
    }

    /// 按显式读回调试开关创建按需分页图集（冷启动不预分配任何页）。
    ///
    /// # Errors
    /// 保留 `Result` 签名以兼容既有调用方。
    pub fn new_with_readback(
        gpu: &Gpu,
        kind: AtlasKind,
        layers: u32,
        readback_enabled: bool,
    ) -> Result<Self, GpuError> {
        let max_layers = layers.max(1);
        let mut pages = Vec::with_capacity(max_layers as usize);
        pages.resize_with(max_layers as usize, || None);
        Ok(Self {
            max_layers,
            pages: Mutex::new(pages),
            allocated_pages: AtomicU32::new(0),
            binding_generation: AtomicU64::new(1),
            readback_enabled: AtomicBool::new(readback_enabled),
            kind,
            lifetime: gpu.lifetime.clone(),
            freed: AtomicBool::new(false),
        })
    }

    /// 动态切换后续新分配图集页是否附带 `TRANSFER_SRC` 读回用途标志。
    pub fn set_readback_enabled(&self, enabled: bool) {
        self.readback_enabled.store(enabled, Ordering::Release);
    }

    /// 查询当前新分配图集页是否开启 `TRANSFER_SRC` 读回用途标志。
    #[must_use]
    pub fn is_readback_enabled(&self) -> bool {
        self.readback_enabled.load(Ordering::Acquire)
    }

    /// 返回指定已分配图集页创建时的 Vulkan 图像用途标志；未分配或越界时返回 `None`。
    #[must_use]
    pub fn page_usage(&self, layer: u32) -> Option<vk::ImageUsageFlags> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| page.usage))
    }

    /// 确保指定图层对应的 2D 图集页已分配（默认以初始档位 [`INITIAL_PAGE_SIZE`] `512×512` 起步）。
    ///
    /// 若该层尚未分配，则懒创建一张独立 2D 纹理，更新已分配页数与绑定代次，
    /// 并返回 `Ok(true)`；若该层此前已存在则返回 `Ok(false)`。
    ///
    /// # Errors
    /// 当 `layer >= max_layers`、图集已释放或底层 Vulkan 显存分配失败时返回错误。
    pub fn ensure_page_allocated(&self, gpu: &Gpu, layer: u32) -> Result<bool, GpuError> {
        let (changed, _old) = self.ensure_page_for_extent(gpu, layer, INITIAL_PAGE_SIZE, true)?;
        Ok(changed)
    }

    /// 确保指定图层已分配且边长足以容纳 `required_extent`。
    ///
    /// 若该层尚未分配，按 [`page_size_tier_for_extent`] 选择最小可用阶梯创建；
    /// 若已分配但尺寸小于所需阶梯，则按 `512 → 1024 → 2048` 翻倍重建。
    /// 当 `sync_copy` 为 `true` 且旧页包含 `TRANSFER_SRC` 时，会在内部单次命令内将旧像素迁移至新页并销毁旧页；
    /// 否则返回旧页 `Some(old_page)` 交由调用方挂入延迟销毁队列并按需录制 GPU 拷贝。
    ///
    /// # Errors
    /// 当层号或所需尺寸越界、图集已释放或显存分配失败时返回错误。
    fn ensure_page_for_extent(
        &self,
        gpu: &Gpu,
        layer: u32,
        required_extent: u32,
        sync_copy: bool,
    ) -> Result<(bool, Option<AtlasPage>), GpuError> {
        if layer >= self.max_layers {
            return Err(GpuError::Allocation(format!(
                "atlas layer {layer} is out of range ({} layers)",
                self.max_layers
            )));
        }
        let target_size = page_size_tier_for_extent(required_extent).ok_or_else(|| {
            GpuError::Allocation(format!(
                "atlas required extent {required_extent} exceeds max page size {MAX_PAGE_SIZE}"
            ))
        })?;
        let mut pages = self
            .pages
            .lock()
            .map_err(|_| GpuError::Allocation("atlas pages lock poisoned".into()))?;
        if self.freed.load(Ordering::Acquire) {
            return Err(GpuError::Allocation("atlas texture has been freed".into()));
        }
        let slot = &mut pages[layer as usize];
        let readback_enabled = self.readback_enabled.load(Ordering::Acquire);
        match slot.as_ref() {
            None => {
                let page = AtlasPage::new(gpu, self.kind, readback_enabled, target_size)?;
                *slot = Some(page);
                self.allocated_pages.fetch_add(1, Ordering::AcqRel);
                self.binding_generation.fetch_add(1, Ordering::AcqRel);
                Ok((true, None))
            }
            Some(existing) if existing.size >= target_size => Ok((false, None)),
            Some(existing) => {
                let old_size = existing.size;
                let can_copy_gpu = existing.usage.contains(vk::ImageUsageFlags::TRANSFER_SRC);
                let mut new_page = AtlasPage::new(gpu, self.kind, readback_enabled, target_size)?;
                if sync_copy {
                    if can_copy_gpu {
                        let cmd = match gpu.begin_single_time() {
                            Ok(cmd) => cmd,
                            Err(err) => {
                                // SAFETY: 新页尚未提交给任何命令缓冲区。
                                unsafe { new_page.destroy(&gpu.device) };
                                return Err(err);
                            }
                        };
                        // SAFETY: 旧页含有 `TRANSFER_SRC` 且新页刚创建完成并处于 `SHADER_READ_ONLY_OPTIMAL`。
                        unsafe {
                            AtlasPage::record_copy_preserve(
                                gpu,
                                *cmd,
                                existing.image,
                                existing.layout,
                                old_size,
                                new_page.image,
                            );
                        }
                        if let Err(err) = gpu.end_single_time(cmd) {
                            // SAFETY: 提交失败，新页不再被 GPU 引用。
                            unsafe { new_page.destroy(&gpu.device) };
                            return Err(err);
                        }
                        new_page.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
                    }
                    let old_page = slot.replace(new_page);
                    self.binding_generation.fetch_add(1, Ordering::AcqRel);
                    if let Some(old) = old_page
                        && self.lifetime.is_alive()
                    {
                        // SAFETY: 同步路径上 `end_single_time` 已完成等待，且未有在飞引用。
                        unsafe { old.destroy(self.lifetime.device()) };
                    }
                    Ok((true, None))
                } else {
                    let old_page = slot.replace(new_page);
                    self.binding_generation.fetch_add(1, Ordering::AcqRel);
                    Ok((true, old_page))
                }
            }
        }
    }

    /// 显式将已分配图层扩容至不小于 `target_size` 的下一个阶梯（`512 → 1024 → 2048`）。
    ///
    /// 若该层尚未分配则返回 `Ok(false)`；若已达到或超过目标尺寸则返回 `Ok(false)`。
    ///
    /// # Errors
    /// 当层号/尺寸越界或 Vulkan 分配/拷贝失败时返回错误。
    pub fn grow_page(&self, gpu: &Gpu, layer: u32, target_size: u32) -> Result<bool, GpuError> {
        if self.page_size(layer).is_none() {
            return Ok(false);
        }
        let (changed, _old) = self.ensure_page_for_extent(gpu, layer, target_size, true)?;
        Ok(changed)
    }

    /// 查询指定图层当前已分配的图集页边长（纹素）；未分配或越界时返回 `None`。
    #[must_use]
    pub fn page_size(&self, layer: u32) -> Option<u32> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| page.size))
    }

    /// 查询指定图层当前页边长；尚未分配时返回初始档位 [`INITIAL_PAGE_SIZE`]。
    #[must_use]
    pub fn page_size_or_initial(&self, layer: u32) -> u32 {
        self.page_size(layer).unwrap_or(INITIAL_PAGE_SIZE)
    }

    /// 按指定图层当前页尺寸计算纹素矩形对应的归一化 UV 区域 `[u0, v0, u1, v1]`。
    #[must_use]
    pub fn page_uv_rect(&self, layer: u32, x: u32, y: u32, width: u32, height: u32) -> [f32; 4] {
        uv_rect_for_page_size(x, y, width, height, self.page_size_or_initial(layer))
    }

    /// 返回指定图层当前已分配页的显存占用字节数（未分配时返回 `0`）。
    #[must_use]
    pub fn page_vram_bytes(&self, layer: u32) -> u64 {
        let Ok(pages) = self.pages.lock() else {
            return 0;
        };
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| page.allocation_bytes))
            .unwrap_or(0)
    }

    /// 在已有启动合并命令批次 `batch` 内按需懒分配指定图层并录制清零初始化，避免嵌套 `begin_single_time` 死锁。
    /// 若触发扩容替换了旧页，返回 `Ok(Some(old_page))` 交由调用方挂入延迟销毁队列。
    fn ensure_page_allocated_in_batch(
        &self,
        gpu: &Gpu,
        batch: &mut crate::device::StartupUploadBatch<'_>,
        layer: u32,
        required_extent: u32,
    ) -> Result<Option<AtlasPage>, GpuError> {
        if layer >= self.max_layers {
            return Err(GpuError::Allocation(format!(
                "atlas layer {layer} is out of range ({} layers)",
                self.max_layers
            )));
        }
        let target_size = page_size_tier_for_extent(required_extent).ok_or_else(|| {
            GpuError::Allocation(format!(
                "atlas required extent {required_extent} exceeds max page size {MAX_PAGE_SIZE}"
            ))
        })?;
        let mut pages = self
            .pages
            .lock()
            .map_err(|_| GpuError::Allocation("atlas pages lock poisoned".into()))?;
        if self.freed.load(Ordering::Acquire) {
            return Err(GpuError::Allocation("atlas texture has been freed".into()));
        }
        let slot = &mut pages[layer as usize];
        if let Some(existing) = slot.as_ref() {
            if existing.size >= target_size {
                return Ok(None);
            }
            let readback_enabled = self.readback_enabled.load(Ordering::Acquire);
            let mut new_page =
                AtlasPage::new_uninitialized(gpu, self.kind, readback_enabled, target_size)?;
            // SAFETY: `batch.cmd()` 处于合法录制状态且 `new_page.image` 刚创建完成。
            unsafe { AtlasPage::record_clear_to_read(gpu, batch.cmd(), new_page.image) };
            new_page.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            if existing.usage.contains(vk::ImageUsageFlags::TRANSFER_SRC) {
                // SAFETY: 旧页含有 `TRANSFER_SRC` 且 `batch.cmd()` 合法录制。
                unsafe {
                    AtlasPage::record_copy_preserve(
                        gpu,
                        batch.cmd(),
                        existing.image,
                        existing.layout,
                        existing.size,
                        new_page.image,
                    );
                }
            }
            let old_page = slot.replace(new_page);
            self.binding_generation.fetch_add(1, Ordering::AcqRel);
            return Ok(old_page);
        }
        let readback_enabled = self.readback_enabled.load(Ordering::Acquire);
        let mut page = AtlasPage::new_uninitialized(gpu, self.kind, readback_enabled, target_size)?;
        // SAFETY: `batch.cmd()` 处于合法录制状态且 `page.image` 刚创建完成。
        unsafe { AtlasPage::record_clear_to_read(gpu, batch.cmd(), page.image) };
        page.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        *slot = Some(page);
        self.allocated_pages.fetch_add(1, Ordering::AcqRel);
        self.binding_generation.fetch_add(1, Ordering::AcqRel);
        Ok(None)
    }

    /// 释放指定图层对应的空置图集页并同步扣减已分配页数、显存统计与递增绑定代次。
    ///
    /// 调用方须确保该层已不再被任何在飞命令缓冲区采样。若该层原本已分配并成功释放返回 `true`，
    /// 若越界、尚未分配或图集已整体释放则返回 `false`（幂等）。
    pub fn free_page(&self, layer: u32) -> bool {
        if layer >= self.max_layers {
            return false;
        }
        let taken = {
            let Ok(mut pages) = self.pages.lock() else {
                return false;
            };
            let Some(slot) = pages.get_mut(layer as usize) else {
                return false;
            };
            let page = slot.take();
            if page.is_some() {
                self.allocated_pages.fetch_sub(1, Ordering::AcqRel);
                self.binding_generation.fetch_add(1, Ordering::AcqRel);
            }
            page
        };
        let Some(page) = taken else {
            return false;
        };
        if self.lifetime.is_alive() {
            let device = self.lifetime.device();
            // SAFETY: 设备仍存活且页资源已从槽位独占取出；调用方保证该页不再被在飞命令缓冲区引用。
            unsafe {
                page.destroy(device);
            }
        }
        true
    }

    /// 返回指定图层的图像视图；若该层越界或尚未按需分配则返回 `None`。
    #[must_use]
    pub fn layer_view(&self, layer: u32) -> Option<vk::ImageView> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| page.view))
    }

    /// 返回该图集允许的最大图层上限。
    #[must_use]
    pub const fn layers(&self) -> u32 {
        self.max_layers
    }

    /// 返回当前已实际分配显存的图集页数。
    #[must_use]
    pub fn allocated_page_count(&self) -> u32 {
        self.allocated_pages.load(Ordering::Acquire)
    }

    /// 返回当前已分配页占用的驱动显存总字节数（优先累加 `requirements.size`）。
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        let Ok(pages) = self.pages.lock() else {
            return u64::from(self.allocated_page_count())
                .saturating_mul(self.kind.initial_page_vram_bytes());
        };
        pages
            .iter()
            .flatten()
            .fold(0u64, |acc, page| acc.saturating_add(page.allocation_bytes))
    }

    /// 枚举当前已分配的所有图集页只读元信息（按层下标升序）。
    #[must_use]
    pub fn allocated_pages(&self) -> Vec<AtlasPageInfo> {
        let Ok(pages) = self.pages.lock() else {
            return Vec::new();
        };
        let format = self.kind.format();
        pages
            .iter()
            .enumerate()
            .filter_map(|(layer, slot)| {
                slot.as_ref().map(|page| AtlasPageInfo {
                    layer: layer as u32,
                    width: page.size,
                    height: page.size,
                    format,
                    allocation_bytes: page.allocation_bytes,
                    estimated_bytes: self.kind.page_vram_bytes_for_size(page.size),
                })
            })
            .collect()
    }

    /// 返回该图集的绑定代次（每新增一页单调自增）。
    #[must_use]
    pub fn binding_generation(&self) -> u64 {
        self.binding_generation.load(Ordering::Acquire)
    }

    /// 获取指定已分配页的底层图像句柄与当前布局。
    fn page_image_and_layout(&self, layer: u32) -> Option<(vk::Image, vk::ImageLayout)> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| (page.image, page.layout)))
    }

    /// 记录指定图层的新布局。
    fn set_layout(&self, layer: u32, layout: vk::ImageLayout) {
        let Ok(mut pages) = self.pages.lock() else {
            return;
        };
        if let Some(Some(page)) = pages.get_mut(layer as usize) {
            page.layout = layout;
        }
    }

    /// 返回图集类型。
    #[must_use]
    pub const fn kind(&self) -> AtlasKind {
        self.kind
    }
}

/// 需要从 CPU 上传到图集某图层的矩形纹素区域。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasUpload {
    /// 接收像素的目标图集。
    pub kind: AtlasKind,
    /// 目标图集页索引。
    pub layer: u32,
    /// 图集页内的目标起始坐标。
    pub x: u32,
    pub y: u32,
    /// 上传区域的尺寸。
    pub width: u32,
    pub height: u32,
    /// 按行主序排列的纹素数据；长度为 `width * height * bpp` 字节。
    pub data: Vec<u8>,
}

impl AtlasUpload {
    /// 本次上传每纹素的字节数。
    #[must_use]
    pub const fn bpp(&self) -> u32 {
        self.kind.bpp()
    }

    /// 预期的载荷字节长度。
    #[must_use]
    pub fn expected_len(&self) -> usize {
        (self.width as usize) * (self.height as usize) * (self.bpp() as usize)
    }
}

/// 单批图集上传在暂存缓冲区中的布局方案。
///
/// 所有矩形均放入同一个暂存缓冲区，且每个涉及的图层仅记录一次，
/// 确保其布局转换只执行一次。
#[derive(Clone, Debug, PartialEq, Eq)]
struct BatchPlan {
    /// 每次上传在暂存缓冲区中的字节偏移；空矩形对应 `None`。
    offsets: Vec<Option<u64>>,
    /// 暂存缓冲区所需总字节大小。
    total: u64,
    /// 本批次涉及的所有 `(kind, layer)` 二元组（已去重）。
    layers: Vec<(AtlasKind, u32)>,
    /// 与 `layers` 一一对应的本批次最大目标边长 `max(x + width, y + height)`。
    max_extents: Vec<u32>,
}

/// 将一批上传请求排布到单个暂存缓冲区中。
///
/// 刻意设计为纯函数：排布逻辑最容易出错（如偏移未按纹素块对齐、同一图层被转换两次），
/// 因此适合在 CPU 端进行单元测试。
///
/// # Errors
/// 若上传参数不合法则返回 [`GpuError::Allocation`]。
fn plan_batch(
    layer_count: impl Fn(AtlasKind) -> u32,
    updates: &[AtlasUpload],
) -> Result<BatchPlan, GpuError> {
    let mut offsets: Vec<Option<u64>> = Vec::with_capacity(updates.len());
    let mut layers: Vec<(AtlasKind, u32)> = Vec::new();
    let mut max_extents: Vec<u32> = Vec::new();
    let mut total = 0u64;
    for upload in updates {
        let expected = upload.expected_len();
        if upload.data.len() < expected {
            return Err(GpuError::Allocation(format!(
                "atlas upload is {} bytes, expected {expected}",
                upload.data.len()
            )));
        }
        if upload.width == 0 || upload.height == 0 {
            offsets.push(None);
            continue;
        }
        let available = layer_count(upload.kind);
        if upload.layer >= available {
            return Err(GpuError::Allocation(format!(
                "atlas layer {} is out of range ({} layers)",
                upload.layer, available
            )));
        }
        let req_extent = upload
            .x
            .saturating_add(upload.width)
            .max(upload.y.saturating_add(upload.height));
        if req_extent > MAX_PAGE_SIZE {
            return Err(GpuError::Allocation(format!(
                "atlas upload extent {req_extent} exceeds max page size {MAX_PAGE_SIZE}"
            )));
        }
        // 拷贝偏移必须是纹素块大小的整数倍；4 字节对齐可同时覆盖 1 字节和 4 字节图集。
        total = (total + 3) & !3;
        offsets.push(Some(total));
        total += expected as u64;
        // 接收多个矩形的同一图层仅转换一次布局，并聚合最大目标边长以驱动阶梯扩容。
        if let Some(pos) = layers
            .iter()
            .position(|(kind, layer)| *kind == upload.kind && *layer == upload.layer)
        {
            max_extents[pos] = max_extents[pos].max(req_extent);
        } else {
            layers.push((upload.kind, upload.layer));
            max_extents.push(req_extent);
        }
    }
    Ok(BatchPlan {
        offsets,
        total,
        layers,
        max_extents,
    })
}

/// 渲染器绑定到描述符槽位中的一对图集。
pub struct AtlasSet {
    /// 覆盖率图集（R8）。
    pub r8: AtlasTexture,
    /// 彩色图集（RGBA8）。
    pub rgba: AtlasTexture,
    /// 是否已接入渲染器帧初异步上传管线（由 `Renderer::install_atlases` 开启）。
    ///
    /// 开启后 `upload_batch` 自动排入帧初主命令缓冲与异步 Staging 环，零 `end_single_time` 同步等待；
    /// 未绑定渲染器的独立图集读回测试仍走同步路径以保证即时读回语义。
    async_mode: AtomicBool,
    /// 所有上传批次复用的持久化暂存缓冲区与帧初异步 Staging 环状态。
    staging: Mutex<AtlasStagingState>,
}

/// 单个在飞帧槽位独占的图集异步 Staging 缓冲与自适应缩容追踪状态。
struct AtlasAsyncStagingSlot {
    slot: Option<StagingSlot>,
    tracker: AdaptiveStagingTracker,
    used_this_frame: bool,
}

impl AtlasAsyncStagingSlot {
    fn new() -> Self {
        Self {
            slot: None,
            tracker: AdaptiveStagingTracker::new(StagingShrinkPolicy::with_min_resident(
                ATLAS_STAGING_MIN_RESIDENT_BYTES,
            )),
            used_this_frame: false,
        }
    }
}

/// 图集 Staging 缓冲与帧初异步上传队列状态。
struct AtlasStagingState {
    /// 独立同步回退路径使用的持久化 Staging 槽位。
    slot: Option<StagingSlot>,
    tracker: AdaptiveStagingTracker,
    /// 按 `frames_in_flight` 分槽隔离的异步 Staging 环（懒分配显存）。
    async_slots: Vec<AtlasAsyncStagingSlot>,
    /// 待在帧初主命令缓冲区录制的图集上传批次。
    pending_uploads: Vec<AtlasUpload>,
    /// 因扩容/缩容/一次性大上传退役的旧 Staging 缓冲延迟销毁队列。
    deferred_staging: DeferredDestroyQueue<StagingSlot>,
    /// 因可变页阶梯扩容退役的旧图集页延迟销毁队列（保障在飞帧采样安全）。
    deferred_pages: DeferredDestroyQueue<AtlasPage>,
    /// 最近一次记录的帧编号与在飞帧数（用于异步入队路径扩容时的安全延迟销毁）。
    last_frame: u64,
    last_frames_in_flight: u32,
    /// 同步 `end_single_time` 上传次数统计。
    sync_upload_count: u64,
    /// 帧初异步命令缓冲录制上传次数统计。
    async_upload_count: u64,
}

impl AtlasStagingState {
    fn new() -> Self {
        Self {
            slot: None,
            tracker: AdaptiveStagingTracker::new(StagingShrinkPolicy::with_min_resident(
                ATLAS_STAGING_MIN_RESIDENT_BYTES,
            )),
            async_slots: Vec::new(),
            pending_uploads: Vec::new(),
            deferred_staging: DeferredDestroyQueue::new(),
            deferred_pages: DeferredDestroyQueue::new(),
            last_frame: 0,
            last_frames_in_flight: 1,
            sync_upload_count: 0,
            async_upload_count: 0,
        }
    }
}

/// 持久化暂存缓冲区持有的底层句柄。
///
/// 仅存储普通整数以在不编写 `unsafe impl` 的前提下保持 `Send + Sync`：
/// 映射地址以 `usize` 保存，在使用点再转回指针。
struct StagingSlot {
    raw: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
    allocation_size: u64,
    mapped: usize,
    host_coherent: bool,
    lifetime: crate::device::DeviceLifetime,
}

impl StagingSlot {
    fn from_buffer(gpu: &Gpu, buffer: Buffer) -> Self {
        Self {
            raw: buffer.raw,
            memory: buffer.memory,
            size: buffer.size,
            allocation_size: buffer.allocation_size,
            mapped: buffer.mapped as usize,
            host_coherent: buffer.host_coherent,
            lifetime: gpu.lifetime.clone(),
        }
    }

    fn as_buffer_view(&self) -> Buffer {
        Buffer {
            raw: self.raw,
            memory: self.memory,
            size: self.size,
            allocation_size: self.allocation_size,
            address: 0,
            mapped: self.mapped as *mut u8,
            host_visible: true,
            host_coherent: self.host_coherent,
        }
    }

    /// 销毁底层 Staging 缓冲区与显存。
    ///
    /// # Safety
    /// 调用方须确保已无在飞命令缓冲区引用该 Staging 缓冲区。
    unsafe fn destroy(&self) {
        if self.lifetime.is_alive() {
            // SAFETY: 设备仍存活且调用方保证无在飞 GPU 引用。
            unsafe {
                self.lifetime.destroy_buffer(&self.as_buffer_view());
            }
        }
    }
}

impl core::fmt::Debug for AtlasSet {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AtlasSet")
            .field("r8", &self.r8)
            .field("rgba", &self.rgba)
            .finish_non_exhaustive()
    }
}

impl Drop for AtlasSet {
    fn drop(&mut self) {
        self.free();
    }
}

/// 按 bindless 描述符数组实际可暴露的槽位钳制图集层数上限。
///
/// R8 占用全部 [`crate::pipeline::MAX_ATLAS_LAYERS`] 个槽位；RGBA 绑定共
/// [`crate::pipeline::MAX_RGBA_BINDLESS_SLOTS`] 个槽位，其中 `0..EXTERNAL_TEXTURE_BASE`
/// 为内部图集页，其余 [`crate::pipeline::EXTERNAL_TEXTURE_SLOTS`] 个留给调用方纹理。
/// RGBA 图集层数一旦超过 [`crate::pipeline::EXTERNAL_TEXTURE_BASE`] 就无法
/// 完整绑定：超出范围的页会采样到外部槽位，`Renderer::install_atlases` 也会
/// 拒绝这种不匹配。在此处钳制可保证所有调用方（它们通常请求 64 层上限）
/// 始终落在绑定范围内。
#[must_use]
pub(crate) fn atlas_layer_counts(layers: u32) -> (u32, u32) {
    (
        layers.clamp(1, crate::pipeline::MAX_ATLAS_LAYERS),
        layers.clamp(1, crate::pipeline::EXTERNAL_TEXTURE_BASE),
    )
}

impl AtlasSet {
    /// 创建覆盖率与彩色两个按需分页图集。
    ///
    /// `layers` 作为最大层数上限，冷启动不预分配第 0 页（0 页 R8 + 0 页 RGBA8 = 0 MiB），
    /// 首次写入对应层时按需懒分配；RGBA 图集上限为 [`crate::pipeline::EXTERNAL_TEXTURE_BASE`] 层，
    /// 因为该绑定剩余槽位属于外部纹理。
    ///
    /// # Errors
    /// 透传 Vulkan 内存分配错误。
    pub fn new(gpu: &Gpu, layers: u32) -> Result<Self, GpuError> {
        Self::new_with_readback(gpu, layers, default_readback_enabled())
    }

    /// 按显式读回调试开关创建覆盖率与彩色两个按需分页图集（冷启动不预分配第 0 页）。
    ///
    /// # Errors
    /// 透传 Vulkan 内存分配错误。
    pub fn new_with_readback(
        gpu: &Gpu,
        layers: u32,
        readback_enabled: bool,
    ) -> Result<Self, GpuError> {
        let (r8_layers, rgba_layers) = atlas_layer_counts(layers);
        Ok(Self {
            r8: AtlasTexture::new_with_readback(gpu, AtlasKind::R8, r8_layers, readback_enabled)?,
            rgba: AtlasTexture::new_with_readback(
                gpu,
                AtlasKind::Rgba8,
                rgba_layers,
                readback_enabled,
            )?,
            async_mode: AtomicBool::new(false),
            staging: Mutex::new(AtlasStagingState::new()),
        })
    }

    /// 动态切换后续新分配图集页是否附带 `TRANSFER_SRC` 读回用途标志。
    pub fn set_readback_enabled(&self, enabled: bool) {
        self.r8.set_readback_enabled(enabled);
        self.rgba.set_readback_enabled(enabled);
    }

    /// 查询当前新分配图集页是否开启 `TRANSFER_SRC` 读回用途标志。
    #[must_use]
    pub fn is_readback_enabled(&self) -> bool {
        self.r8.is_readback_enabled() && self.rgba.is_readback_enabled()
    }

    /// 释放指定图集类型的单个空置图集页并同步扣减显存统计与递增绑定代次。
    ///
    /// 若该层原本已分配并成功释放返回 `true`，若越界或尚未分配返回 `false`。
    pub fn free_page(&self, kind: AtlasKind, layer: u32) -> bool {
        self.get(kind).free_page(layer)
    }

    /// 查询指定图集与图层当前已分配的页边长（纹素）；未分配或越界时返回 `None`。
    #[must_use]
    pub fn page_size(&self, kind: AtlasKind, layer: u32) -> Option<u32> {
        self.get(kind).page_size(layer)
    }

    /// 查询指定图集与图层当前页边长；尚未分配时返回初始档位 [`INITIAL_PAGE_SIZE`]。
    #[must_use]
    pub fn page_size_or_initial(&self, kind: AtlasKind, layer: u32) -> u32 {
        self.get(kind).page_size_or_initial(layer)
    }

    /// 按指定图集与图层当前页尺寸计算纹素矩形对应的归一化 UV 区域 `[u0, v0, u1, v1]`。
    #[must_use]
    pub fn page_uv_rect(
        &self,
        kind: AtlasKind,
        layer: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> [f32; 4] {
        self.get(kind).page_uv_rect(layer, x, y, width, height)
    }

    /// 查询指定图集与图层当前已分配页的显存占用字节数（未分配时返回 `0`）。
    #[must_use]
    pub fn page_vram_bytes(&self, kind: AtlasKind, layer: u32) -> u64 {
        self.get(kind).page_vram_bytes(layer)
    }

    /// 显式将指定图集的已分配图层按阶梯（`512 → 1024 → 2048`）扩容至不小于 `target_size`。
    ///
    /// # Errors
    /// 当层号/尺寸越界或 Vulkan 分配/拷贝失败时返回错误。
    pub fn grow_page(
        &self,
        gpu: &Gpu,
        kind: AtlasKind,
        layer: u32,
        target_size: u32,
    ) -> Result<bool, GpuError> {
        self.get(kind).grow_page(gpu, layer, target_size)
    }

    /// 返回与 `kind` 匹配的图集引用。
    #[must_use]
    pub const fn get(&self, kind: AtlasKind) -> &AtlasTexture {
        match kind {
            AtlasKind::R8 => &self.r8,
            AtlasKind::Rgba8 => &self.rgba,
        }
    }

    /// 返回当前已实际分配页占用的估算显存总字节数（R8 + RGBA8）。
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        self.r8.vram_bytes().saturating_add(self.rgba.vram_bytes())
    }

    /// 返回两个图集组合后的绑定代次；每次新分配任意图集页均递增。
    #[must_use]
    pub fn binding_generation(&self) -> u64 {
        self.r8
            .binding_generation()
            .wrapping_add(self.rgba.binding_generation())
    }

    /// 返回当前已分配的 `(r8_pages, rgba_pages)` 页数。
    #[must_use]
    pub fn allocated_page_counts(&self) -> (u32, u32) {
        (
            self.r8.allocated_page_count(),
            self.rgba.allocated_page_count(),
        )
    }

    /// 释放两个图集的所有已分配页与持久化暂存缓冲区（幂等）。
    ///
    /// 渲染器在销毁设备前调用此方法：Vulkan 要求所有子对象必须在设备前销毁，
    /// 而应用层此时可能仍持有图集集合的 `Arc`。
    pub fn free(&self) {
        self.r8.free();
        self.rgba.free();
        // 暂存缓冲区归属于图集集合而非单个图集，因此也必须在此一并释放。
        if let Ok(mut state) = self.staging.lock() {
            state.pending_uploads.clear();
            if let Some(staging) = state.slot.take() {
                // SAFETY: 调用方已等待设备空闲，可直接销毁同步 Staging 缓冲。
                unsafe { staging.destroy() };
            }
            for async_slot in &mut state.async_slots {
                if let Some(staging) = async_slot.slot.take() {
                    // SAFETY: 调用方已等待设备空闲，可直接销毁异步 Staging 槽位缓冲。
                    unsafe { staging.destroy() };
                }
                async_slot.tracker.reset();
                async_slot.used_this_frame = false;
            }
            state.deferred_staging.drain_all_with(|staging| {
                // SAFETY: 调用方已等待设备空闲，可直接排空延迟销毁 Staging 缓冲。
                unsafe { staging.destroy() };
            });
            state.deferred_pages.drain_all_with(|page| {
                if self.r8.lifetime.is_alive() {
                    // SAFETY: 调用方已等待设备空闲，可直接销毁退役的旧图集页。
                    unsafe { page.destroy(self.r8.lifetime.device()) };
                }
            });
            state.tracker.reset();
        }
    }

    /// 开启帧初异步 Staging 环上传模式（由 `Renderer::install_atlases` 调用）。
    pub(crate) fn enable_async_uploads(&self, frames_in_flight: usize) {
        self.async_mode.store(true, Ordering::Release);
        if let Ok(mut state) = self.staging.lock() {
            let target = frames_in_flight.max(1);
            while state.async_slots.len() < target {
                state.async_slots.push(AtlasAsyncStagingSlot::new());
            }
        }
    }

    /// 返回是否已开启帧初异步 Staging 环上传模式。
    #[must_use]
    pub fn is_async_uploads_enabled(&self) -> bool {
        self.async_mode.load(Ordering::Acquire)
    }

    /// 返回当前排队待在帧初主命令缓冲区录制的图集上传矩形数量。
    #[must_use]
    pub fn pending_upload_count(&self) -> usize {
        self.staging
            .lock()
            .ok()
            .map_or(0, |state| state.pending_uploads.len())
    }

    /// 返回同步 `end_single_time` 上传次数统计（帧初异步模式下恒为 0）。
    #[must_use]
    pub fn sync_upload_count(&self) -> u64 {
        self.staging
            .lock()
            .ok()
            .map_or(0, |state| state.sync_upload_count)
    }

    /// 返回已通过帧初主命令缓冲区异步录制的图集上传矩形累计次数。
    #[must_use]
    pub fn async_upload_count(&self) -> u64 {
        self.staging
            .lock()
            .ok()
            .map_or(0, |state| state.async_upload_count)
    }

    /// 返回处于延迟销毁队列等待围栏退役的图集 Staging 缓冲字节数。
    #[must_use]
    pub fn deferred_staging_bytes(&self) -> u64 {
        self.staging.lock().ok().map_or(0, |state| {
            state
                .deferred_staging
                .iter()
                .fold(0u64, |acc, s| acc.saturating_add(s.size))
        })
    }

    /// 返回当前持久化及异步环 Staging 缓冲区（含延迟销毁队列）占用的宿主可见内存总字节数。
    #[must_use]
    pub fn staging_bytes(&self) -> u64 {
        self.staging.lock().ok().map_or(0, |state| {
            let sync_bytes = state.slot.as_ref().map_or(0, |s| s.size);
            let async_bytes = state
                .async_slots
                .iter()
                .filter_map(|slot| slot.slot.as_ref().map(|s| s.size))
                .fold(0u64, u64::saturating_add);
            let deferred_bytes = state
                .deferred_staging
                .iter()
                .fold(0u64, |acc, s| acc.saturating_add(s.size));
            sync_bytes
                .saturating_add(async_bytes)
                .saturating_add(deferred_bytes)
        })
    }

    /// 主动裁剪超过保底水位的持久化 Staging 缓冲区并立即释放，返回回收的字节数。
    pub fn trim_staging(&self) -> u64 {
        let Ok(mut state) = self.staging.lock() else {
            return 0;
        };
        let Some(cap) = state.slot.as_ref().map(|s| s.size) else {
            return 0;
        };
        if state.tracker.force_trim_target(cap).is_none() {
            return 0;
        }
        let Some(old) = state.slot.take() else {
            return 0;
        };
        let reclaimed = old.size;
        // SAFETY: 每批上传均以 `end_single_time` 同步等待完成，且当前持有 `self.staging` 互斥锁，无在飞拷贝引用。
        unsafe {
            old.destroy();
        }
        reclaimed
    }

    /// 将单个矩形纹素区域上传到对应图集。
    ///
    /// 像素经宿主可见暂存缓冲区通过单次 `vkCmdCopyBufferToImage` 拷贝到目标页。
    /// 拷贝在图形队列上录制并等待完成，确保 GPU 绝不会采样到半写入的字形。
    ///
    /// # Errors
    /// 当拷贝命令录制失败时返回 [`GpuError::Vulkan`]。
    pub fn upload(&self, gpu: &Gpu, upload: &AtlasUpload) -> Result<(), GpuError> {
        self.upload_batch(gpu, std::slice::from_ref(upload))
    }

    /// 通过**单次**队列往返批量上传多个矩形区域到图集。
    ///
    /// 录制拷贝前会先为本批次涉及的所有 `(kind, layer)` 按需懒分配对应 2D 图集页，
    /// 随后：
    ///
    /// * 仅使用**一个**暂存缓冲区容纳所有像素；
    /// * 仅录制**一个**命令缓冲区；
    /// * 将每个涉及的 `(kind, layer)` 独立 2D 页**一次性**转换到 `TRANSFER_DST_OPTIMAL`；
    /// * 上传后**一次性**转回 `SHADER_READ_ONLY_OPTIMAL`。
    ///
    /// 最终仅在末尾等待队列空闲一次。
    ///
    /// # Errors
    /// 上传参数不合法或按需分配失败时返回 [`GpuError::Allocation`]，录制拷贝失败时返回 [`GpuError::Vulkan`]。
    pub fn upload_batch(&self, gpu: &Gpu, updates: &[AtlasUpload]) -> Result<(), GpuError> {
        if self.async_mode.load(Ordering::Acquire) {
            return self.enqueue_upload_batch(gpu, updates);
        }
        // 1. 校验并将所有像素排布到单个暂存缓冲区中。
        let plan = plan_batch(|kind| self.get(kind).layers(), updates)?;
        let BatchPlan {
            offsets,
            total,
            layers,
            max_extents,
        } = plan;
        if total == 0 {
            return Ok(());
        }
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::AtlasUploadBegin,
        );

        // 2. 在录制拷贝命令前，确保本批次涉及的所有 `(kind, layer)` 图集页均已按需分配或按阶梯扩容，
        //    并捕获每页的独立 `vk::Image` 句柄与当前布局。
        let mut page_targets: Vec<(AtlasKind, u32, vk::Image, vk::ImageLayout)> =
            Vec::with_capacity(layers.len());
        for (idx, &(kind, layer)) in layers.iter().enumerate() {
            let atlas = self.get(kind);
            let required_extent = max_extents[idx];
            atlas.ensure_page_for_extent(gpu, layer, required_extent, true)?;
            let Some((image, layout)) = atlas.page_image_and_layout(layer) else {
                return Err(GpuError::Allocation(format!(
                    "atlas page ({kind:?}, {layer}) missing after allocation"
                )));
            };
            page_targets.push((kind, layer, image, layout));
        }

        // 按自适应策略管理持久化暂存缓冲区：支持低水位缩容与 >= 32 MiB 一次性直通。
        // 整个上传过程持有互斥锁：暂存区内容只需保持到 `end_single_time` 完成即可。
        let mut state = self
            .staging
            .lock()
            .map_err(|_| GpuError::Allocation("atlas staging poisoned".into()))?;
        let old_cap = state.slot.as_ref().map_or(0, |buffer| buffer.size);
        let mut oneshot_buffer: Option<Buffer> = None;
        match state.tracker.evaluate(old_cap, total) {
            StagingDecision::Reuse => {}
            StagingDecision::Grow { target_bytes } | StagingDecision::Shrink { target_bytes } => {
                if let Some(old) = state.slot.take() {
                    // SAFETY: 每批均以 `end_single_time` 结束并等待队列空闲，因此没有拷贝操作仍引用旧缓冲区。
                    unsafe {
                        old.destroy();
                    }
                }
                let buffer = gpu.create_buffer(
                    target_bytes,
                    vk::BufferUsageFlags::TRANSFER_SRC,
                    MemoryKind::HostVisible,
                    "atlas-staging",
                )?;
                state.slot = Some(StagingSlot {
                    raw: buffer.raw,
                    memory: buffer.memory,
                    size: buffer.size,
                    allocation_size: buffer.allocation_size,
                    mapped: buffer.mapped as usize,
                    host_coherent: buffer.host_coherent,
                    lifetime: gpu.lifetime.clone(),
                });
            }
            StagingDecision::OneShot { bytes } => {
                let buffer = gpu.create_buffer(
                    bytes,
                    vk::BufferUsageFlags::TRANSFER_SRC,
                    MemoryKind::HostVisible,
                    "atlas-oneshot-staging",
                )?;
                oneshot_buffer = Some(buffer);
            }
        }
        // 构造临时 `Buffer` 视图，以复用标准的刷写路径（对齐与一致性规则）而不重复代码。
        let staging_view = if let Some(ref tmp) = oneshot_buffer {
            Buffer {
                raw: tmp.raw,
                memory: tmp.memory,
                size: tmp.size,
                allocation_size: tmp.allocation_size,
                address: tmp.address,
                mapped: tmp.mapped,
                host_visible: tmp.host_visible,
                host_coherent: tmp.host_coherent,
            }
        } else {
            let staging = state
                .slot
                .as_ref()
                .ok_or_else(|| GpuError::Allocation("atlas staging missing".into()))?;
            Buffer {
                raw: staging.raw,
                memory: staging.memory,
                size: staging.size,
                allocation_size: staging.allocation_size,
                address: 0,
                mapped: staging.mapped as *mut u8,
                host_visible: true,
                host_coherent: staging.host_coherent,
            }
        };
        let staging_raw = staging_view.raw;
        let base = match staging_view.host_ptr(0) {
            Some(ptr) => ptr,
            None => {
                if let Some(tmp) = oneshot_buffer.take() {
                    // SAFETY: 一次性缓冲尚未提交给任何命令缓冲区。
                    unsafe { gpu.destroy_buffer(&tmp) };
                }
                return Err(GpuError::Allocation("atlas staging not mapped".into()));
            }
        };
        // SAFETY: 在拷贝运行前暂存缓冲区由本批次独占。
        unsafe {
            for (index, upload) in updates.iter().enumerate() {
                let Some(offset) = offsets[index] else {
                    continue;
                };
                let expected = upload.expected_len();
                // SAFETY: `offset + expected` 位于暂存缓冲区范围内，且当前由本批次独占。
                core::ptr::copy_nonoverlapping(
                    upload.data.as_ptr(),
                    base.add(offset as usize),
                    expected,
                );
            }
            // 对整段范围执行一次刷写：内存可能非宿主一致。
            gpu.flush(&staging_view, 0, total);
        }

        let cmd = match gpu.begin_single_time() {
            Ok(cmd) => cmd,
            Err(err) => {
                if let Some(tmp) = oneshot_buffer.take() {
                    // SAFETY: 一次性缓冲尚未提交给任何命令缓冲区。
                    unsafe { gpu.destroy_buffer(&tmp) };
                }
                return Err(err);
            }
        };
        // SAFETY: `cmd` 是属于本调用的新命令缓冲区。
        unsafe {
            let to_copy: Vec<vk::ImageMemoryBarrier2> = page_targets
                .iter()
                .map(|&(_, _, image, old_layout)| {
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::NONE)
                        .src_access_mask(vk::AccessFlags2::NONE)
                        .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        // 每页当前布局独立追踪，因此对同一页的后续上传会保留其中已有的字形。
                        .old_layout(old_layout)
                        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .image(image)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .base_mip_level(0)
                                .level_count(1)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                })
                .collect();
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_copy),
            );

            for (index, upload) in updates.iter().enumerate() {
                if upload.width == 0 || upload.height == 0 {
                    continue;
                }
                let Some(offset) = offsets[index] else {
                    continue;
                };
                let Some(&(_, _, image, _)) = page_targets
                    .iter()
                    .find(|&&(k, l, _, _)| k == upload.kind && l == upload.layer)
                else {
                    continue;
                };
                gpu.device.cmd_copy_buffer_to_image(
                    *cmd,
                    staging_raw,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[vk::BufferImageCopy::default()
                        .buffer_offset(offset)
                        .buffer_row_length(0)
                        .buffer_image_height(0)
                        .image_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .mip_level(0)
                                // 每页均为独立 2D 纹理（array_layers = 1），目标图层固定为 0。
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                        .image_offset(vk::Offset3D {
                            x: upload.x as i32,
                            y: upload.y as i32,
                            z: 0,
                        })
                        .image_extent(vk::Extent3D {
                            width: upload.width,
                            height: upload.height,
                            depth: 1,
                        })],
                );
            }

            // 转回着色器可读布局，以便图形队列采样。
            let to_read: Vec<vk::ImageMemoryBarrier2> = page_targets
                .iter()
                .map(|&(_, _, image, _)| {
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COPY)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_READ)
                        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .image(image)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .base_mip_level(0)
                                .level_count(1)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                })
                .collect();
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        }
        let end_res = gpu.end_single_time(cmd);
        if let Some(tmp) = oneshot_buffer.take() {
            // SAFETY: `end_single_time` 已等待队列空闲（或提交失败），一次性缓冲不再被 GPU 引用。
            unsafe { gpu.destroy_buffer(&tmp) };
        }
        end_res?;
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::AtlasUploadEnd,
        );
        state.sync_upload_count = state.sync_upload_count.saturating_add(1);

        // 至此所有涉及的图集页均已处于着色器可读状态。
        for (kind, layer) in layers {
            self.get(kind)
                .set_layout(layer, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        }

        // 暂存缓冲区保持存活，供下一批上传复用。
        Ok(())
    }

    /// 校验并将一批图集更新排入帧初异步上传队列（零 `end_single_time` 同步等待）。
    ///
    /// 入队前立即为涉及的新页执行按需懒分配以递增 `binding_generation()`，
    /// 确保渲染器在 `record_frame` 之前同步更新 Bindless 描述符。
    ///
    /// # Errors
    /// 上传参数非法、按需分页分配失败或互斥锁损坏时返回 [`GpuError`]。
    pub fn enqueue_upload_batch(&self, gpu: &Gpu, updates: &[AtlasUpload]) -> Result<(), GpuError> {
        let plan = plan_batch(|kind| self.get(kind).layers(), updates)?;
        if plan.total == 0 {
            return Ok(());
        }
        // 仅预分配尚未创建的图层以递增 `binding_generation()`；
        // 既有图层的阶梯扩容延后到持有 `cmd` 的 `record_pending_uploads_inner` 中执行，
        // 避免此处无命令缓冲区提前替换旧页导致丢弃旧像素拷贝。
        for (idx, &(kind, layer)) in plan.layers.iter().enumerate() {
            let atlas = self.get(kind);
            if atlas.page_size(layer).is_none() {
                let (_changed, _old_page) =
                    atlas.ensure_page_for_extent(gpu, layer, plan.max_extents[idx], false)?;
            }
        }
        let mut state = self
            .staging
            .lock()
            .map_err(|_| GpuError::Allocation("atlas staging poisoned".into()))?;
        for upload in updates {
            if upload.width == 0 || upload.height == 0 {
                continue;
            }
            state.pending_uploads.push(upload.clone());
        }
        Ok(())
    }

    /// 将当前排队的所有图集上传批次写入 `frame_slot` 对应的异步 Staging 环，
    /// 并录制非阻塞屏障转换与 `vkCmdCopyBufferToImage` 命令至帧初主命令缓冲区。
    ///
    /// # Errors
    /// 上传参数非法、分页分配失败或 Staging 缓冲创建失败时返回 [`GpuError`]。
    pub fn record_pending_uploads(
        &self,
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

    /// 使用一次性延迟回收 Staging 缓冲将排队中的图集上传录制到外部命令缓冲区（供非主帧读回路径复用）。
    ///
    /// # Errors
    /// 上传参数非法、分页分配失败或 Staging 缓冲创建失败时返回 [`GpuError`]。
    pub(crate) fn record_pending_uploads_oneshot(
        &self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        self.record_pending_uploads_inner(gpu, cmd, None, current_frame, frames_in_flight)
    }

    fn record_pending_uploads_inner(
        &self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: Option<usize>,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        let mut state = self
            .staging
            .lock()
            .map_err(|_| GpuError::Allocation("atlas staging poisoned".into()))?;
        state.last_frame = current_frame;
        state.last_frames_in_flight = frames_in_flight.max(1);
        if state.pending_uploads.is_empty() {
            return Ok(());
        }
        let plan = plan_batch(|kind| self.get(kind).layers(), &state.pending_uploads)?;
        let BatchPlan {
            offsets,
            total,
            layers,
            max_extents,
        } = plan;
        if total == 0 {
            state.pending_uploads.clear();
            return Ok(());
        }
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::AtlasUploadBegin,
        );

        let mut page_targets: Vec<(AtlasKind, u32, vk::Image, vk::ImageLayout)> =
            Vec::with_capacity(layers.len());
        for (idx, &(kind, layer)) in layers.iter().enumerate() {
            let atlas = self.get(kind);
            let (_changed, old_page) =
                atlas.ensure_page_for_extent(gpu, layer, max_extents[idx], false)?;
            if let Some(old) = old_page {
                if old.usage.contains(vk::ImageUsageFlags::TRANSFER_SRC)
                    && let Some((new_image, _)) = atlas.page_image_and_layout(layer)
                {
                    // SAFETY: 旧页含有 `TRANSFER_SRC` 且新页刚创建完成，均在围栏退役前保持存活。
                    unsafe {
                        AtlasPage::record_copy_preserve(
                            gpu, cmd, old.image, old.layout, old.size, new_image,
                        );
                    }
                }
                state.deferred_pages.defer_current_frame_submission(
                    current_frame,
                    frames_in_flight,
                    old,
                );
            }
            let Some((image, layout)) = atlas.page_image_and_layout(layer) else {
                return Err(GpuError::Allocation(format!(
                    "atlas page ({kind:?}, {layer}) missing after allocation"
                )));
            };
            page_targets.push((kind, layer, image, layout));
        }

        let mut oneshot_slot: Option<StagingSlot> = None;
        let staging_view: Buffer;
        let slot_idx_used: Option<usize>;

        if let Some(slot_hint) = frame_slot {
            let required_slots = (frames_in_flight.max(1) as usize).max(slot_hint + 1);
            while state.async_slots.len() < required_slots {
                state.async_slots.push(AtlasAsyncStagingSlot::new());
            }
            let slot_idx = slot_hint % state.async_slots.len();
            let old_cap = state.async_slots[slot_idx]
                .slot
                .as_ref()
                .map_or(0, |s| s.size);
            let decision = state.async_slots[slot_idx].tracker.evaluate(old_cap, total);
            match decision {
                StagingDecision::Reuse => {
                    let s = state.async_slots[slot_idx].slot.as_ref().ok_or_else(|| {
                        GpuError::Allocation("atlas async staging missing".into())
                    })?;
                    staging_view = s.as_buffer_view();
                    slot_idx_used = Some(slot_idx);
                }
                StagingDecision::Grow { target_bytes }
                | StagingDecision::Shrink { target_bytes } => {
                    let buffer = gpu.create_buffer(
                        target_bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "atlas-async-staging",
                    )?;
                    let new_slot = StagingSlot::from_buffer(gpu, buffer);
                    staging_view = new_slot.as_buffer_view();
                    if let Some(old) = state.async_slots[slot_idx].slot.replace(new_slot) {
                        state
                            .deferred_staging
                            .defer(current_frame, frames_in_flight, old);
                    }
                    slot_idx_used = Some(slot_idx);
                }
                StagingDecision::OneShot { bytes } => {
                    let buffer = gpu.create_buffer(
                        bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "atlas-async-oneshot-staging",
                    )?;
                    let tmp = StagingSlot::from_buffer(gpu, buffer);
                    staging_view = tmp.as_buffer_view();
                    oneshot_slot = Some(tmp);
                    slot_idx_used = None;
                }
            }
        } else {
            let buffer = gpu.create_buffer(
                total,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryKind::HostVisible,
                "atlas-readback-staging",
            )?;
            let tmp = StagingSlot::from_buffer(gpu, buffer);
            staging_view = tmp.as_buffer_view();
            oneshot_slot = Some(tmp);
            slot_idx_used = None;
        }

        let Some(base) = staging_view.host_ptr(0) else {
            if let Some(tmp) = oneshot_slot.take() {
                // SAFETY: 一次性缓冲尚未提交至任何命令缓冲区。
                unsafe { tmp.destroy() };
            }
            return Err(GpuError::Allocation(
                "atlas async staging not mapped".into(),
            ));
        };

        let updates = core::mem::take(&mut state.pending_uploads);
        let mut recorded_rects = 0u64;
        // SAFETY: 所有偏移均位于 `[0, total)` 内且目标 Staging 槽位在当前帧独占。
        unsafe {
            for (index, upload) in updates.iter().enumerate() {
                let Some(offset) = offsets[index] else {
                    continue;
                };
                let expected = upload.expected_len();
                core::ptr::copy_nonoverlapping(
                    upload.data.as_ptr(),
                    base.add(offset as usize),
                    expected,
                );
            }
        }
        // SAFETY: 本次写入区间 `[0..total)` 位于已映射的宿主可见 Staging 缓冲范围内。
        unsafe { gpu.flush(&staging_view, 0, total) };
        if let Some(slot_idx) = slot_idx_used {
            state.async_slots[slot_idx].used_this_frame = true;
        }

        let to_copy: Vec<vk::ImageMemoryBarrier2<'static>> = page_targets
            .iter()
            .map(|&(_, _, image, old_layout)| {
                let (src_stage, src_access) = if old_layout == vk::ImageLayout::UNDEFINED {
                    (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
                } else {
                    (
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COMPUTE_SHADER,
                        vk::AccessFlags2::SHADER_SAMPLED_READ,
                    )
                };
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(src_stage)
                    .src_access_mask(src_access)
                    .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(old_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(0)
                            .level_count(1)
                            .base_array_layer(0)
                            .layer_count(1),
                    )
            })
            .collect();

        let to_read: Vec<vk::ImageMemoryBarrier2<'static>> = page_targets
            .iter()
            .map(|&(_, _, image, _)| {
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COPY)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    )
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(0)
                            .level_count(1)
                            .base_array_layer(0)
                            .layer_count(1),
                    )
            })
            .collect();

        // SAFETY: `cmd` 处于帧初合法录制状态，源 Staging 缓冲与目标图集页在围栏退役前持续存活。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_copy),
            );
            for (index, upload) in updates.iter().enumerate() {
                if upload.width == 0 || upload.height == 0 {
                    continue;
                }
                let Some(offset) = offsets[index] else {
                    continue;
                };
                let Some(&(_, _, image, _)) = page_targets
                    .iter()
                    .find(|&&(k, l, _, _)| k == upload.kind && l == upload.layer)
                else {
                    continue;
                };
                gpu.device.cmd_copy_buffer_to_image(
                    cmd,
                    staging_view.raw,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[vk::BufferImageCopy::default()
                        .buffer_offset(offset)
                        .buffer_row_length(0)
                        .buffer_image_height(0)
                        .image_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .mip_level(0)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                        .image_offset(vk::Offset3D {
                            x: upload.x as i32,
                            y: upload.y as i32,
                            z: 0,
                        })
                        .image_extent(vk::Extent3D {
                            width: upload.width,
                            height: upload.height,
                            depth: 1,
                        })],
                );
                recorded_rects = recorded_rects.saturating_add(1);
            }
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        }

        for (kind, layer) in layers {
            self.get(kind)
                .set_layout(layer, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        }
        state.async_upload_count = state.async_upload_count.saturating_add(recorded_rects);
        if let Some(tmp) = oneshot_slot {
            state.deferred_staging.defer_current_frame_submission(
                current_frame,
                frames_in_flight,
                tmp,
            );
        }
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::AtlasUploadEnd,
        );
        Ok(())
    }

    /// 回收已完成在飞帧引用的图集延迟 Staging 缓冲，并在持续低水位时弹性缩容。
    pub(crate) fn reclaim_deferred(
        &self,
        gpu: &Gpu,
        completed_generation: u64,
        retired_frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) {
        let Ok(mut state) = self.staging.lock() else {
            return;
        };
        state.last_frame = current_frame;
        state.last_frames_in_flight = frames_in_flight.max(1);
        state
            .deferred_staging
            .drain_ready_with(completed_generation, |staging| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用该 Staging 缓冲。
                unsafe { staging.destroy() };
            });
        state
            .deferred_pages
            .drain_ready_with(completed_generation, |page| {
                if self.r8.lifetime.is_alive() {
                    // SAFETY: 对应在飞帧围栏已退役，GPU 不再采样或拷贝该旧图集页。
                    unsafe { page.destroy(self.r8.lifetime.device()) };
                }
            });
        if !state.async_slots.is_empty() {
            let slot_idx = retired_frame_slot % state.async_slots.len();
            let async_slot = &mut state.async_slots[slot_idx];
            let mut deferred_old: Option<StagingSlot> = None;
            if !async_slot.used_this_frame {
                let old_cap = async_slot.slot.as_ref().map_or(0, |s| s.size);
                if old_cap > 0
                    && let StagingDecision::Shrink { target_bytes } =
                        async_slot.tracker.evaluate(old_cap, 0)
                    && let Ok(buffer) = gpu.create_buffer(
                        target_bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "atlas-async-staging",
                    )
                {
                    let new_slot = StagingSlot::from_buffer(gpu, buffer);
                    deferred_old = async_slot.slot.replace(new_slot);
                }
            }
            async_slot.used_this_frame = false;
            if let Some(old) = deferred_old {
                state
                    .deferred_staging
                    .defer(current_frame, frames_in_flight, old);
            }
        }
    }

    /// 将尚未初始化的 R8/RGBA8 第 0 页清零并转换至着色器可读布局，直接录制到启动合并批次中。
    ///
    /// 该路径不触发 `queue_wait_idle`，可与占位纹理清白及首帧字形/图标上传共用单次命令提交。
    pub fn record_init_first_pages(
        &self,
        gpu: &Gpu,
        batch: &mut crate::device::StartupUploadBatch<'_>,
    ) {
        let mut pending: Vec<(AtlasKind, vk::Image)> = Vec::with_capacity(2);
        for kind in [AtlasKind::R8, AtlasKind::Rgba8] {
            if let Some((image, layout)) = self.get(kind).page_image_and_layout(0)
                && layout == vk::ImageLayout::UNDEFINED
            {
                pending.push((kind, image));
            }
        }
        if pending.is_empty() {
            // 第 0 页采用懒分配策略：冷启动尚无已分配页时无需清零显存，但仍标记启动阶段已完成以保持合并批次计数契约。
            batch.mark_recorded();
            return;
        }
        let cmd = batch.cmd();
        let to_clear: Vec<vk::ImageMemoryBarrier2> = pending
            .iter()
            .map(|&(_, image)| {
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::NONE)
                    .src_access_mask(vk::AccessFlags2::NONE)
                    .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(0)
                            .level_count(1)
                            .base_array_layer(0)
                            .layer_count(1),
                    )
            })
            .collect();
        let to_read: Vec<vk::ImageMemoryBarrier2> = pending
            .iter()
            .map(|&(_, image)| {
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(0)
                            .level_count(1)
                            .base_array_layer(0)
                            .layer_count(1),
                    )
            })
            .collect();
        let clear_range = [vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1)];
        // SAFETY: `cmd` 处于合法录制状态且首页图像均由本图集持有。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_clear),
            );
            for &(_, image) in &pending {
                gpu.device.cmd_clear_color_image(
                    cmd,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &vk::ClearColorValue {
                        float32: [0.0, 0.0, 0.0, 0.0],
                    },
                    &clear_range,
                );
            }
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        }
        for (kind, _) in pending {
            self.get(kind)
                .set_layout(0, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        }
        batch.mark_recorded();
    }

    /// 将一批图集矩形上传录制到启动合并批次 `batch` 中，避免触发中间 `queue_wait_idle`。
    ///
    /// 临时暂存缓冲区由 `batch` 托管，并在调用 [`crate::device::StartupUploadBatch::finish`]
    /// 单次提交完成后统一销毁。
    ///
    /// # Errors
    /// 上传参数非法、按需分页分配失败或暂存缓冲区创建失败时返回 [`GpuError`]。
    pub fn record_upload_batch(
        &self,
        gpu: &Gpu,
        batch: &mut crate::device::StartupUploadBatch<'_>,
        updates: &[AtlasUpload],
    ) -> Result<(), GpuError> {
        let plan = plan_batch(|kind| self.get(kind).layers(), updates)?;
        let BatchPlan {
            offsets,
            total,
            layers,
            max_extents,
        } = plan;
        if total == 0 {
            return Ok(());
        }
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::AtlasUploadBegin,
        );

        let mut page_targets: Vec<(AtlasKind, u32, vk::Image, vk::ImageLayout)> =
            Vec::with_capacity(layers.len());
        let mut retired_pages: Vec<AtlasPage> = Vec::new();
        for (idx, &(kind, layer)) in layers.iter().enumerate() {
            let atlas = self.get(kind);
            if let Some(old) =
                atlas.ensure_page_allocated_in_batch(gpu, batch, layer, max_extents[idx])?
            {
                retired_pages.push(old);
            }
            let Some((image, layout)) = atlas.page_image_and_layout(layer) else {
                return Err(GpuError::Allocation(format!(
                    "atlas page ({kind:?}, {layer}) missing after allocation"
                )));
            };
            page_targets.push((kind, layer, image, layout));
        }
        if !retired_pages.is_empty()
            && let Ok(mut state) = self.staging.lock()
        {
            let defer_frame = state.last_frame.saturating_add(1);
            let defer_in_flight = state.last_frames_in_flight.max(1);
            for old in retired_pages {
                state.deferred_pages.defer_current_frame_submission(
                    defer_frame,
                    defer_in_flight,
                    old,
                );
            }
        }

        let staging = gpu.create_buffer(
            total,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryKind::HostVisible,
            "atlas-startup-batch-staging",
        )?;
        let Some(base) = staging.host_ptr(0) else {
            // SAFETY: 暂存缓冲区尚未被任何命令缓冲区引用。
            unsafe { gpu.destroy_buffer(&staging) };
            return Err(GpuError::Allocation("atlas staging not mapped".into()));
        };
        // SAFETY: 本次拷贝写入全部位于 `[0, total)` 范围内且暂存缓冲区独占。
        unsafe {
            for (index, upload) in updates.iter().enumerate() {
                let Some(offset) = offsets[index] else {
                    continue;
                };
                let expected = upload.expected_len();
                core::ptr::copy_nonoverlapping(
                    upload.data.as_ptr(),
                    base.add(offset as usize),
                    expected,
                );
            }
            gpu.flush(&staging, 0, total);
        }

        let cmd = batch.cmd();
        let staging_raw = staging.raw;
        // SAFETY: `cmd` 处于录制状态，暂存缓冲区由 `batch` 托管至提交完成。
        unsafe {
            let to_copy: Vec<vk::ImageMemoryBarrier2> = page_targets
                .iter()
                .map(|&(_, _, image, old_layout)| {
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(if old_layout == vk::ImageLayout::UNDEFINED {
                            vk::PipelineStageFlags2::NONE
                        } else {
                            vk::PipelineStageFlags2::FRAGMENT_SHADER
                        })
                        .src_access_mask(if old_layout == vk::ImageLayout::UNDEFINED {
                            vk::AccessFlags2::NONE
                        } else {
                            vk::AccessFlags2::SHADER_SAMPLED_READ
                        })
                        .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .old_layout(old_layout)
                        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .image(image)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .base_mip_level(0)
                                .level_count(1)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                })
                .collect();
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_copy),
            );

            for (index, upload) in updates.iter().enumerate() {
                if upload.width == 0 || upload.height == 0 {
                    continue;
                }
                let Some(offset) = offsets[index] else {
                    continue;
                };
                let Some(&(_, _, image, _)) = page_targets
                    .iter()
                    .find(|&&(k, l, _, _)| k == upload.kind && l == upload.layer)
                else {
                    continue;
                };
                gpu.device.cmd_copy_buffer_to_image(
                    cmd,
                    staging_raw,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[vk::BufferImageCopy::default()
                        .buffer_offset(offset)
                        .buffer_row_length(0)
                        .buffer_image_height(0)
                        .image_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .mip_level(0)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                        .image_offset(vk::Offset3D {
                            x: upload.x as i32,
                            y: upload.y as i32,
                            z: 0,
                        })
                        .image_extent(vk::Extent3D {
                            width: upload.width,
                            height: upload.height,
                            depth: 1,
                        })],
                );
            }

            let to_read: Vec<vk::ImageMemoryBarrier2> = page_targets
                .iter()
                .map(|&(_, _, image, _)| {
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COPY)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .image(image)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .base_mip_level(0)
                                .level_count(1)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                })
                .collect();
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        }

        batch.track_staging(staging);
        batch.mark_recorded();
        for (kind, layer) in layers {
            self.get(kind)
                .set_layout(layer, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        }
        crate::breadcrumb::GpuPhaseBreadcrumb::record(
            crate::breadcrumb::GpuPhaseBreadcrumb::AtlasUploadEnd,
        );
        Ok(())
    }

    /// 从图集的指定已分配页回读一个矩形区域的纹素。
    ///
    /// 用于调试验证：证明像素已真正写入 GPU 图像而非仅停留在暂存缓冲区。
    ///
    /// # Errors
    /// 当图层越界、尚未分配或透传 Vulkan 调用错误时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub fn read_layer(
        &self,
        gpu: &Gpu,
        kind: AtlasKind,
        layer: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, GpuError> {
        let atlas = self.get(kind);
        if layer >= atlas.layers() {
            return Err(GpuError::Allocation("atlas layer out of range".into()));
        }
        let Some((image, old_layout)) = atlas.page_image_and_layout(layer) else {
            return Err(GpuError::Allocation(format!(
                "atlas layer {layer} is not allocated"
            )));
        };
        let bpp = kind.bpp();
        let bytes_per_row = width as u64 * u64::from(bpp);
        let size = bytes_per_row * u64::from(height);
        let staging = gpu.create_buffer(
            size,
            vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::HostVisible,
            "atlas-readback",
        )?;

        let cmd = gpu.begin_single_time()?;
        // SAFETY: 该命令缓冲区归本调用所有。
        unsafe {
            let barrier = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::NONE)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                .old_layout(old_layout)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .base_mip_level(0)
                        .level_count(1)
                        .base_array_layer(0)
                        .layer_count(1),
                )];
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barrier),
            );
            gpu.device.cmd_copy_image_to_buffer(
                *cmd,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                staging.raw,
                &[vk::BufferImageCopy::default()
                    .buffer_offset(0)
                    .buffer_row_length(0)
                    .buffer_image_height(0)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .mip_level(0)
                            .base_array_layer(0)
                            .layer_count(1),
                    )
                    .image_offset(vk::Offset3D {
                        x: x as i32,
                        y: y as i32,
                        z: 0,
                    })
                    .image_extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })],
            );
            // 转回着色器可读布局，使渲染器可继续采样。
            let to_read = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COPY)
                .src_access_mask(vk::AccessFlags2::TRANSFER_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_READ)
                .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .base_mip_level(0)
                        .level_count(1)
                        .base_array_layer(0)
                        .layer_count(1),
                )];
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        }
        gpu.end_single_time(cmd)?;
        self.get(kind)
            .set_layout(layer, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);

        let mut out = vec![0u8; size as usize];
        // SAFETY: 拷贝已完成；暂存缓冲区为宿主可见内存。
        unsafe {
            std::ptr::copy_nonoverlapping(staging.mapped, out.as_mut_ptr(), out.len());
            gpu.destroy_buffer(&staging);
        }
        Ok(out)
    }
}

/// 为重复图集上传保留的持久化暂存缓冲区。
///
/// 复用单个缓冲区可避免每批字形都向驱动申请内存。
#[derive(Debug)]
pub struct UploadStaging {
    buffer: Buffer,
}

impl UploadStaging {
    /// 分配 `capacity` 字节的暂存缓冲区。
    ///
    /// # Errors
    /// 透传分配错误。
    pub fn new(gpu: &Gpu, capacity: u64) -> Result<Self, GpuError> {
        let buffer = gpu.create_buffer(
            capacity.max(1),
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryKind::HostVisible,
            "atlas-staging",
        )?;
        Ok(Self { buffer })
    }

    /// 缓冲区容量（字节）。
    #[must_use]
    pub fn capacity(&self) -> u64 {
        self.buffer.size
    }

    /// 底层 Vulkan 缓冲区句柄。
    #[must_use]
    pub const fn raw(&self) -> vk::Buffer {
        self.buffer.raw
    }

    /// # Safety
    /// 设备必须处于空闲状态。
    pub unsafe fn destroy(&self, gpu: &Gpu) {
        // SAFETY: 调用方保证设备处于空闲状态，因此无任何命令缓冲区仍引用该缓冲区。
        unsafe {
            gpu.destroy_buffer(&self.buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_sizes_match_the_shader_contract() {
        assert_eq!(AtlasKind::R8.format(), vk::Format::R8_UNORM);
        assert_eq!(AtlasKind::Rgba8.format(), vk::Format::R8G8B8A8_UNORM);
        assert_eq!(AtlasKind::R8.bpp(), 1);
        assert_eq!(AtlasKind::Rgba8.bpp(), 4);
        // 着色器采样的图集页尺寸为 2048²。
        assert_eq!(PAGE_SIZE, 2048);
    }

    #[test]
    fn atlas_vram_bytes_math() {
        const MIB: u64 = 1024 * 1024;
        // 单页显存：R8 = 2048² × 1 = 4 MiB，RGBA8 = 2048² × 4 = 16 MiB。
        assert_eq!(AtlasKind::R8.page_vram_bytes(), 4 * MIB);
        assert_eq!(AtlasKind::Rgba8.page_vram_bytes(), 16 * MIB);

        // 冷启动仅预热第 0 页：1 页 R8 + 1 页 RGBA8 = 20 MiB。
        assert_eq!(atlas_vram_bytes(1, 1), 20 * MIB);
        // 零页状态（释放后）为 0 字节。
        assert_eq!(atlas_vram_bytes(0, 0), 0);
        // 满配（64 页 R8 = 256 MiB，48 页 RGBA8 = 768 MiB）= 1,024 MiB。
        let (max_r8, max_rgba) = atlas_layer_counts(ATLAS_LAYERS);
        assert_eq!(atlas_vram_bytes(max_r8, max_rgba), 1024 * MIB);
        // 中间按需扩展状态：3 页 R8 + 2 页 RGBA8 = 12 + 32 = 44 MiB。
        assert_eq!(atlas_vram_bytes(3, 2), 44 * MIB);
    }

    /// 窗口调用方请求完整 64 层，而 RGBA 绑定只有 48 个内部槽位，
    /// 直接传入 64 层会让每个窗口的 `install_atlases` 触发调试断言。
    #[test]
    fn the_rgba_atlas_stays_inside_its_bindless_range() {
        use crate::pipeline::{EXTERNAL_TEXTURE_BASE, MAX_ATLAS_LAYERS};

        let (r8, rgba) = atlas_layer_counts(ATLAS_LAYERS);
        assert_eq!(r8, MAX_ATLAS_LAYERS);
        assert_eq!(rgba, EXTERNAL_TEXTURE_BASE);
        assert!(
            rgba < MAX_ATLAS_LAYERS,
            "external textures need their slots"
        );

        // 较小的请求保持原值，过大的请求被钳制，
        // 零请求仍产出有效的（非零）页上限。
        assert_eq!(atlas_layer_counts(1), (1, 1));
        assert_eq!(atlas_layer_counts(4), (4, 4));
        assert_eq!(atlas_layer_counts(0), (1, 1));
        assert_eq!(
            atlas_layer_counts(EXTERNAL_TEXTURE_BASE),
            (EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_BASE)
        );
        assert_eq!(
            atlas_layer_counts(EXTERNAL_TEXTURE_BASE + 1),
            (EXTERNAL_TEXTURE_BASE + 1, EXTERNAL_TEXTURE_BASE)
        );
        assert_eq!(
            atlas_layer_counts(1000),
            (MAX_ATLAS_LAYERS, EXTERNAL_TEXTURE_BASE)
        );
    }

    #[test]
    fn an_upload_knows_its_payload_size() {
        let upload = AtlasUpload {
            kind: AtlasKind::Rgba8,
            layer: 0,
            x: 4,
            y: 8,
            width: 10,
            height: 6,
            data: vec![0; 10 * 6 * 4],
        };
        assert_eq!(upload.expected_len(), 240);
        assert_eq!(upload.data.len(), upload.expected_len());
    }

    #[test]
    fn the_layer_count_matches_the_bindless_descriptor_array() {
        // 管线绑定了 `MAX_ATLAS_LAYERS` 个槽位；图集层数不得少于此值，否则描述符写入会越界。
        assert_eq!(ATLAS_LAYERS, crate::pipeline::MAX_ATLAS_LAYERS);
    }

    /// 构造一个字形尺寸的上传请求。
    fn glyph(layer: u32) -> AtlasUpload {
        AtlasUpload {
            kind: AtlasKind::R8,
            layer,
            x: 0,
            y: 0,
            width: 8,
            height: 8,
            data: vec![0; 64],
        }
    }

    #[test]
    fn a_batch_packs_every_glyph_into_one_staging_buffer() {
        let updates = [glyph(0), glyph(0), glyph(1)];
        let plan = plan_batch(|_| 4, &updates).expect("a valid batch");
        // 前两个字形紧邻排布；第三个字形位于新图层但共享同一暂存缓冲区。
        assert_eq!(plan.offsets[0], Some(0));
        assert_eq!(plan.offsets[1], Some(64));
        assert_eq!(plan.offsets[2], Some(128));
        assert_eq!(plan.total, 192);
        // 两个不同图层各只记录一次。
        assert_eq!(plan.layers, vec![(AtlasKind::R8, 0), (AtlasKind::R8, 1)]);
    }

    #[test]
    fn a_batch_offset_is_always_a_multiple_of_the_texel_block() {
        // 彩色字形每纹素占 4 字节，若其前方的 1 字节覆盖率上传未对齐，会导致拷贝偏移错位。
        let mut colour = glyph(0);
        colour.kind = AtlasKind::Rgba8;
        colour.width = 1;
        colour.height = 1;
        colour.data = vec![0; 4];
        let updates = [glyph(0), colour];
        let plan = plan_batch(|_| 4, &updates).expect("a valid batch");
        for offset in plan.offsets.iter().flatten() {
            assert_eq!(offset % 4, 0, "the copy offset must be texel aligned");
        }
        // 彩色字形紧随 64 字节覆盖率字形之后，且满足 4 字节对齐。
        assert_eq!(plan.offsets[1], Some(64));
        assert_eq!(plan.total, 68);
    }

    #[test]
    fn an_empty_rectangle_takes_no_space_and_touches_no_layer() {
        let mut empty = glyph(0);
        empty.width = 0;
        empty.height = 0;
        empty.data = Vec::new();
        let updates = [empty, glyph(0)];
        let plan = plan_batch(|_| 4, &updates).expect("a valid batch");
        assert_eq!(plan.offsets[0], None);
        assert_eq!(plan.offsets[1], Some(0));
        assert_eq!(plan.total, 64);
        assert_eq!(plan.layers, vec![(AtlasKind::R8, 0)]);
    }

    #[test]
    fn a_malformed_batch_is_rejected() {
        let mut short = glyph(0);
        short.data = vec![0; 8];
        assert!(plan_batch(|_| 4, &[short]).is_err());
        assert!(plan_batch(|_| 4, &[glyph(9)]).is_err());
    }

    #[test]
    fn lazy_paging_defers_page_zero_expands_on_demand_and_frees_empty_pages() {
        const KIB: u64 = 1024;
        const MIB: u64 = 1024 * 1024;
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        let atlases = AtlasSet::new(&gpu, ATLAS_LAYERS).expect("atlas set");
        // 冷启动不预分配第 0 页：R8 与 RGBA8 物理页数均为 0。
        assert_eq!(atlases.allocated_page_counts(), (0, 0));
        assert_eq!(atlases.vram_bytes(), 0);
        assert!(atlases.r8.layer_view(0).is_none());
        assert!(atlases.r8.layer_view(1).is_none());
        assert!(atlases.rgba.layer_view(0).is_none());
        assert!(atlases.rgba.layer_view(1).is_none());
        let gen0 = atlases.binding_generation();

        // 首次上传到 R8 第 0 页应以 512×512 懒分配该页（256 KiB），同时 RGBA8 仍保持 0 页。
        let r8_page0 = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 0,
            y: 0,
            width: 4,
            height: 4,
            data: vec![0x55; 16],
        };
        atlases.upload(&gpu, &r8_page0).expect("upload r8 page 0");
        assert_eq!(atlases.allocated_page_counts(), (1, 0));
        assert_eq!(atlases.page_size(AtlasKind::R8, 0), Some(512));
        assert_eq!(atlases.vram_bytes(), 256 * KIB);
        assert!(atlases.r8.layer_view(0).is_some());
        assert!(atlases.rgba.layer_view(0).is_none());
        let gen_after_r8_0 = atlases.binding_generation();
        assert!(gen_after_r8_0 > gen0);

        // 上传到 R8 第 2 页应以 512×512 懒分配该页（累计 512 KiB），同时保持第 1 页未分配。
        let r8_upload = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 2,
            x: 16,
            y: 16,
            width: 4,
            height: 4,
            data: vec![0xAB; 16],
        };
        atlases.upload(&gpu, &r8_upload).expect("upload r8 page 2");
        assert_eq!(atlases.allocated_page_counts(), (2, 0));
        assert_eq!(atlases.page_size(AtlasKind::R8, 2), Some(512));
        assert_eq!(atlases.vram_bytes(), 512 * KIB);
        assert!(atlases.r8.layer_view(1).is_none());
        assert!(atlases.r8.layer_view(2).is_some());
        let gen1 = atlases.binding_generation();
        assert!(gen1 > gen_after_r8_0);

        let readback = atlases
            .read_layer(&gpu, AtlasKind::R8, 2, 16, 16, 4, 4)
            .expect("readback r8 page 2");
        assert!(readback.iter().all(|&b| b == 0xAB));

        // 重复上传同一页不新增页数且不递增代次。
        atlases
            .upload(&gpu, &r8_upload)
            .expect("re-upload r8 page 2");
        assert_eq!(atlases.allocated_page_counts(), (2, 0));
        assert_eq!(atlases.binding_generation(), gen1);

        // 上传到 RGBA8 第 1 页应以 512×512 懒分配 RGBA8 页（1 MiB）并递增代次。
        let rgba_upload = AtlasUpload {
            kind: AtlasKind::Rgba8,
            layer: 1,
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            data: [0x11, 0x22, 0x33, 0xFF].repeat(4),
        };
        atlases
            .upload(&gpu, &rgba_upload)
            .expect("upload rgba page 1");
        assert_eq!(atlases.allocated_page_counts(), (2, 1));
        assert_eq!(atlases.page_size(AtlasKind::Rgba8, 1), Some(512));
        assert_eq!(atlases.vram_bytes(), 512 * KIB + MIB);
        assert!(atlases.rgba.layer_view(0).is_none());
        assert!(atlases.rgba.layer_view(1).is_some());
        let gen2 = atlases.binding_generation();
        assert!(gen2 > gen1);

        // 通过 `free_page` 释放空置 RGBA8 页并同步扣减显存统计、递增绑定代次。
        assert!(atlases.free_page(AtlasKind::Rgba8, 1));
        assert!(!atlases.free_page(AtlasKind::Rgba8, 1));
        assert!(!atlases.free_page(AtlasKind::R8, ATLAS_LAYERS));
        assert_eq!(atlases.allocated_page_counts(), (2, 0));
        assert_eq!(atlases.vram_bytes(), 512 * KIB);
        assert!(atlases.rgba.layer_view(1).is_none());
        let gen3 = atlases.binding_generation();
        assert!(gen3 > gen2);

        // 释放后再次上传到同一层可正常重新分配并读回最新像素。
        let rgba_reupload = AtlasUpload {
            kind: AtlasKind::Rgba8,
            layer: 1,
            x: 4,
            y: 4,
            width: 2,
            height: 2,
            data: [0x44, 0x55, 0x66, 0xFF].repeat(4),
        };
        atlases
            .upload(&gpu, &rgba_reupload)
            .expect("re-upload rgba page 1 after free_page");
        assert_eq!(atlases.allocated_page_counts(), (2, 1));
        assert_eq!(atlases.vram_bytes(), 512 * KIB + MIB);
        let rgba_readback = atlases
            .read_layer(&gpu, AtlasKind::Rgba8, 1, 4, 4, 2, 2)
            .expect("readback rgba page 1");
        assert_eq!(rgba_readback, rgba_reupload.data);

        // 幂等释放后页数与显存统计归零。
        atlases.free();
        atlases.free();
        assert_eq!(atlases.allocated_page_counts(), (0, 0));
        assert_eq!(atlases.vram_bytes(), 0);
        assert!(atlases.r8.layer_view(0).is_none());
        gpu.destroy();
    }

    #[test]
    fn runtime_atlas_page_omits_transfer_src_unless_readback_enabled() {
        let runtime_usage = default_atlas_page_usage();
        assert!(runtime_usage.contains(vk::ImageUsageFlags::SAMPLED));
        assert!(runtime_usage.contains(vk::ImageUsageFlags::TRANSFER_DST));
        assert!(
            !runtime_usage.contains(vk::ImageUsageFlags::TRANSFER_SRC),
            "runtime atlas pages must omit TRANSFER_SRC to preserve hardware compression"
        );
        assert_eq!(atlas_page_usage(false), runtime_usage);
        assert!(atlas_page_usage(true).contains(vk::ImageUsageFlags::TRANSFER_SRC));
        assert!(atlas_page_usage_for_size(512, false).contains(vk::ImageUsageFlags::TRANSFER_SRC));
        assert!(atlas_page_usage_for_size(1024, false).contains(vk::ImageUsageFlags::TRANSFER_SRC));
        assert!(
            !atlas_page_usage_for_size(2048, false).contains(vk::ImageUsageFlags::TRANSFER_SRC)
        );
        assert!(atlas_page_usage_for_size(2048, true).contains(vk::ImageUsageFlags::TRANSFER_SRC));

        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        // 关闭读回开关时，512 阶梯页携带 `TRANSFER_SRC` 以便无损扩容拷贝，满尺 2048 页不包含 `TRANSFER_SRC`。
        let atlases = AtlasSet::new_with_readback(&gpu, 4, false).expect("runtime atlas set");
        assert!(!atlases.is_readback_enabled());
        let upload_page0 = AtlasUpload {
            kind: AtlasKind::Rgba8,
            layer: 0,
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            data: [0x10, 0x20, 0x30, 0xFF].repeat(4),
        };
        atlases
            .upload(&gpu, &upload_page0)
            .expect("upload page 0 at initial tier 512");
        let page0_usage = atlases
            .rgba
            .page_usage(0)
            .expect("page 0 should be allocated");
        assert!(page0_usage.contains(vk::ImageUsageFlags::TRANSFER_SRC));
        assert!(page0_usage.contains(vk::ImageUsageFlags::SAMPLED));
        assert!(page0_usage.contains(vk::ImageUsageFlags::TRANSFER_DST));
        atlases
            .grow_page(&gpu, AtlasKind::Rgba8, 0, MAX_PAGE_SIZE)
            .expect("grow page 0 to full size 2048");
        let page0_full_usage = atlases
            .rgba
            .page_usage(0)
            .expect("page 0 should remain allocated at 2048");
        assert!(!page0_full_usage.contains(vk::ImageUsageFlags::TRANSFER_SRC));

        // 打开运行期调试读回开关后，即使满尺 2048 页也按需附加 `TRANSFER_SRC` 且可完整读回。
        atlases.set_readback_enabled(true);
        assert!(atlases.is_readback_enabled());
        let upload_page1 = AtlasUpload {
            kind: AtlasKind::Rgba8,
            layer: 1,
            x: 2,
            y: 2,
            width: 2,
            height: 2,
            data: [0xAA, 0xBB, 0xCC, 0xFF].repeat(4),
        };
        atlases
            .upload(&gpu, &upload_page1)
            .expect("upload page 1 with transfer_src");
        let page1_usage = atlases
            .rgba
            .page_usage(1)
            .expect("page 1 should be allocated");
        assert!(page1_usage.contains(vk::ImageUsageFlags::TRANSFER_SRC));
        let readback = atlases
            .read_layer(&gpu, AtlasKind::Rgba8, 1, 2, 2, 2, 2)
            .expect("readback page 1");
        assert_eq!(readback, upload_page1.data);

        atlases.free();
        gpu.destroy();
    }

    #[test]
    fn tiered_page_size_constants_and_byte_math() {
        const KIB: u64 = 1024;
        const MIB: u64 = 1024 * 1024;

        assert_eq!(ATLAS_PAGE_SIZE_TIERS, [512, 1024, 2048]);
        assert_eq!(INITIAL_PAGE_SIZE, 512);
        assert_eq!(MAX_PAGE_SIZE, 2048);

        assert_eq!(next_page_size_tier(0), Some(512));
        assert_eq!(next_page_size_tier(512), Some(1024));
        assert_eq!(next_page_size_tier(1024), Some(2048));
        assert_eq!(next_page_size_tier(2048), None);

        assert_eq!(page_size_tier_for_extent(1), Some(512));
        assert_eq!(page_size_tier_for_extent(512), Some(512));
        assert_eq!(page_size_tier_for_extent(513), Some(1024));
        assert_eq!(page_size_tier_for_extent(1024), Some(1024));
        assert_eq!(page_size_tier_for_extent(1025), Some(2048));
        assert_eq!(page_size_tier_for_extent(2048), Some(2048));
        assert_eq!(page_size_tier_for_extent(2049), None);

        // 首页 512×512：R8 = 256 KiB，RGBA8 = 1 MiB。
        assert_eq!(AtlasKind::R8.initial_page_vram_bytes(), 256 * KIB);
        assert_eq!(AtlasKind::Rgba8.initial_page_vram_bytes(), MIB);
        assert_eq!(atlas_vram_bytes_for_page_size(1, 1, 512), 1280 * KIB);
        assert_eq!(atlas_vram_bytes_for_page_size(1, 1, 1024), 5 * MIB);
        assert_eq!(atlas_vram_bytes_for_page_size(1, 1, 2048), 20 * MIB);
    }

    #[test]
    fn uv_helpers_track_page_resize_and_stay_pixel_aligned() {
        let uv_512 = uv_rect_for_page_size(32, 64, 16, 16, 512);
        assert_eq!(
            uv_512,
            [32.0 / 512.0, 64.0 / 512.0, 48.0 / 512.0, 80.0 / 512.0]
        );

        let uv_1024 = remap_uv_rect_for_page_resize(uv_512, 512, 1024);
        assert_eq!(uv_1024, uv_rect_for_page_size(32, 64, 16, 16, 1024));

        let uv_2048 = remap_uv_rect_for_page_resize(uv_1024, 1024, 2048);
        assert_eq!(uv_2048, uv_rect_for_page_size(32, 64, 16, 16, 2048));
    }

    #[test]
    fn batch_plan_tracks_max_extent_and_rejects_oversized_upload() {
        let small = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 16,
            y: 16,
            width: 8,
            height: 8,
            data: vec![1; 64],
        };
        let wide = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 600,
            y: 20,
            width: 8,
            height: 8,
            data: vec![2; 64],
        };
        let plan = plan_batch(|_| 4, &[small, wide]).expect("valid tiered batch");
        assert_eq!(plan.layers, vec![(AtlasKind::R8, 0)]);
        assert_eq!(plan.max_extents, vec![608]);

        let oversized = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 2045,
            y: 0,
            width: 8,
            height: 8,
            data: vec![3; 64],
        };
        assert!(plan_batch(|_| 4, &[oversized]).is_err());
    }

    #[test]
    fn tiered_pages_start_at_512_grow_512_1024_2048_and_preserve_pixels() {
        const KIB: u64 = 1024;
        const MIB: u64 = 1024 * 1024;
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        let atlases = AtlasSet::new(&gpu, ATLAS_LAYERS).expect("atlas set");

        // 1. 首页 512×512 起步（R8 256 KiB）。
        let initial_marker = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 8,
            y: 8,
            width: 4,
            height: 4,
            data: vec![0x7E; 16],
        };
        atlases
            .upload(&gpu, &initial_marker)
            .expect("upload initial 512 page");
        assert_eq!(atlases.page_size(AtlasKind::R8, 0), Some(512));
        assert_eq!(atlases.vram_bytes(), 256 * KIB);
        assert_eq!(
            atlases.page_uv_rect(AtlasKind::R8, 0, 8, 8, 4, 4),
            [8.0 / 512.0, 8.0 / 512.0, 12.0 / 512.0, 12.0 / 512.0]
        );

        // 2. 写入超出 512 边界的矩形，触发 512 -> 1024 自动扩容并保留旧像素。
        let grow_1024 = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 600,
            y: 12,
            width: 4,
            height: 4,
            data: vec![0x3C; 16],
        };
        atlases
            .upload(&gpu, &grow_1024)
            .expect("upload triggering 1024 growth");
        assert_eq!(atlases.page_size(AtlasKind::R8, 0), Some(1024));
        assert_eq!(atlases.vram_bytes(), MIB);
        assert_eq!(
            atlases.page_uv_rect(AtlasKind::R8, 0, 8, 8, 4, 4),
            [8.0 / 1024.0, 8.0 / 1024.0, 12.0 / 1024.0, 12.0 / 1024.0]
        );
        let preserved_1024 = atlases
            .read_layer(&gpu, AtlasKind::R8, 0, 8, 8, 4, 4)
            .expect("read preserved pixels after 1024 growth");
        assert!(preserved_1024.iter().all(|&b| b == 0x7E));

        // 3. 写入超出 1024 边界的矩形，触发 1024 -> 2048 自动扩容并保留旧像素。
        let grow_2048 = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 1200,
            y: 16,
            width: 4,
            height: 4,
            data: vec![0x99; 16],
        };
        atlases
            .upload(&gpu, &grow_2048)
            .expect("upload triggering 2048 growth");
        assert_eq!(atlases.page_size(AtlasKind::R8, 0), Some(2048));
        assert_eq!(atlases.vram_bytes(), 4 * MIB);
        assert_eq!(
            atlases.page_uv_rect(AtlasKind::R8, 0, 8, 8, 4, 4),
            [8.0 / 2048.0, 8.0 / 2048.0, 12.0 / 2048.0, 12.0 / 2048.0]
        );
        let preserved_2048 = atlases
            .read_layer(&gpu, AtlasKind::R8, 0, 8, 8, 4, 4)
            .expect("read preserved pixels after 2048 growth");
        assert!(preserved_2048.iter().all(|&b| b == 0x7E));

        atlases.free();
        gpu.destroy();
    }

    #[test]
    fn multi_window_atlas_sets_grow_independently() {
        const KIB: u64 = 1024;
        const MIB: u64 = 1024 * 1024;
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        let win_a = AtlasSet::new(&gpu, ATLAS_LAYERS).expect("window a atlas set");
        let win_b = AtlasSet::new(&gpu, ATLAS_LAYERS).expect("window b atlas set");

        let a_init = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 0,
            y: 0,
            width: 4,
            height: 4,
            data: vec![0xAA; 16],
        };
        let b_init = AtlasUpload {
            kind: AtlasKind::R8,
            layer: 0,
            x: 0,
            y: 0,
            width: 4,
            height: 4,
            data: vec![0x55; 16],
        };
        win_a.upload(&gpu, &a_init).expect("win_a init");
        win_b.upload(&gpu, &b_init).expect("win_b init");

        // 仅窗口 A 扩容至 1024，窗口 B 必须保持 512 且像素互不干扰（ADR-0049）。
        win_a
            .grow_page(&gpu, AtlasKind::R8, 0, 1024)
            .expect("win_a grow 1024");
        assert_eq!(win_a.page_size(AtlasKind::R8, 0), Some(1024));
        assert_eq!(win_a.vram_bytes(), MIB);
        assert_eq!(win_b.page_size(AtlasKind::R8, 0), Some(512));
        assert_eq!(win_b.vram_bytes(), 256 * KIB);

        let a_px = win_a
            .read_layer(&gpu, AtlasKind::R8, 0, 0, 0, 4, 4)
            .expect("win_a read");
        let b_px = win_b
            .read_layer(&gpu, AtlasKind::R8, 0, 0, 0, 4, 4)
            .expect("win_b read");
        assert!(a_px.iter().all(|&b| b == 0xAA));
        assert!(b_px.iter().all(|&b| b == 0x55));

        win_a.free();
        win_b.free();
        gpu.destroy();
    }

    #[test]
    fn staging_slot_destroy_returns_shared_suballocation_without_double_free() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        let first = gpu
            .create_buffer(
                4096,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryKind::HostVisible,
                "staging-slot-shared-a",
            )
            .expect("first staging buffer");
        let second = gpu
            .create_buffer(
                4096,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryKind::HostVisible,
                "staging-slot-shared-b",
            )
            .expect("second staging buffer");
        assert_eq!(
            first.memory, second.memory,
            "small host-visible buffers should share a suballocator slab"
        );
        let stats_with_both = gpu.suballocator_stats();
        let initial_frees = stats_with_both.total_vk_frees;
        let used_with_both = stats_with_both.used_bytes;

        let slot_a = StagingSlot::from_buffer(&gpu, first);
        let slot_b = StagingSlot::from_buffer(&gpu, second);

        // SAFETY: 测试未向 GPU 提交任何引用这两个缓冲区的命令。
        unsafe {
            slot_a.destroy();
        }
        let stats_after_first = gpu.suballocator_stats();
        assert!(
            stats_after_first.used_bytes < used_with_both,
            "destroying slot_a must return its suballocation to the suballocator"
        );
        assert_eq!(
            stats_after_first.total_vk_frees, initial_frees,
            "shared slab must stay alive while slot_b is still active"
        );

        // SAFETY: 同上，且 slot_a 已先归还其子分配。
        unsafe {
            slot_b.destroy();
        }
        let stats_after_second = gpu.suballocator_stats();
        assert!(
            stats_after_second.total_vk_frees > initial_frees,
            "shared slab should be freed once both slot_a and slot_b return their suballocations"
        );

        gpu.destroy();
    }
}
