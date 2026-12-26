#![forbid(unsafe_op_in_unsafe_fn)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::staging_policy::{AdaptiveStagingTracker, StagingDecision, StagingShrinkPolicy};
use ash::vk;

const ATLAS_STAGING_MIN_RESIDENT_BYTES: u64 = 256 << 10;

pub const ATLAS_LAYERS: u32 = crate::pipeline::MAX_ATLAS_LAYERS;

pub const PAGE_SIZE: u32 = 2048;

pub const ATLAS_PAGE_SIZE_TIERS: [u32; 3] = [512, 1024, 2048];

pub const INITIAL_PAGE_SIZE: u32 = ATLAS_PAGE_SIZE_TIERS[0];

pub const MAX_PAGE_SIZE: u32 = PAGE_SIZE;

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

#[must_use]
pub const fn remap_uv_rect_for_page_resize(uv: [f32; 4], old_size: u32, new_size: u32) -> [f32; 4] {
    if old_size == 0 || new_size == 0 || old_size == new_size {
        return uv;
    }
    let scale = old_size as f32 / new_size as f32;
    [uv[0] * scale, uv[1] * scale, uv[2] * scale, uv[3] * scale]
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtlasKind {
    R8,
    Rgba8,
}

impl AtlasKind {
    #[must_use]
    pub const fn format(self) -> vk::Format {
        match self {
            Self::R8 => vk::Format::R8_UNORM,
            Self::Rgba8 => vk::Format::R8G8B8A8_UNORM,
        }
    }

    #[must_use]
    pub const fn bpp(self) -> u32 {
        match self {
            Self::R8 => 1,
            Self::Rgba8 => 4,
        }
    }

    #[must_use]
    pub const fn page_vram_bytes_for_size(self, page_size: u32) -> u64 {
        (page_size as u64)
            .saturating_mul(page_size as u64)
            .saturating_mul(self.bpp() as u64)
    }

    #[must_use]
    pub const fn initial_page_vram_bytes(self) -> u64 {
        self.page_vram_bytes_for_size(INITIAL_PAGE_SIZE)
    }

    #[must_use]
    pub const fn page_vram_bytes(self) -> u64 {
        self.page_vram_bytes_for_size(PAGE_SIZE)
    }
}

#[must_use]
pub const fn atlas_vram_bytes(r8_pages: u32, rgba_pages: u32) -> u64 {
    (r8_pages as u64)
        .saturating_mul(AtlasKind::R8.page_vram_bytes())
        .saturating_add((rgba_pages as u64).saturating_mul(AtlasKind::Rgba8.page_vram_bytes()))
}

#[must_use]
pub const fn atlas_vram_bytes_for_page_size(r8_pages: u32, rgba_pages: u32, page_size: u32) -> u64 {
    (r8_pages as u64)
        .saturating_mul(AtlasKind::R8.page_vram_bytes_for_size(page_size))
        .saturating_add(
            (rgba_pages as u64)
                .saturating_mul(AtlasKind::Rgba8.page_vram_bytes_for_size(page_size)),
        )
}

#[must_use]
pub const fn default_atlas_page_usage() -> vk::ImageUsageFlags {
    vk::ImageUsageFlags::from_raw(
        vk::ImageUsageFlags::SAMPLED.as_raw() | vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
    )
}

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

#[must_use]
pub const fn atlas_page_usage_for_size(size: u32, readback_enabled: bool) -> vk::ImageUsageFlags {
    atlas_page_usage(readback_enabled || size < MAX_PAGE_SIZE)
}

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

#[derive(Debug)]
struct AtlasPage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    size: u32,
    usage: vk::ImageUsageFlags,
    layout: vk::ImageLayout,
    allocation_bytes: u64,
}

impl AtlasPage {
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

    unsafe fn destroy(&self, device: &ash::Device) {
        // SAFETY: 由调用方保证设备存活且空闲。
        unsafe {
            device.destroy_image_view(self.view, None);
            device.destroy_image(self.image, None);
            device.free_memory(self.memory, None);
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtlasPageInfo {
    pub layer: u32,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub allocation_bytes: u64,
    pub estimated_bytes: u64,
}

pub struct AtlasTexture {
    max_layers: u32,
    pages: Mutex<Vec<Option<AtlasPage>>>,
    allocated_pages: AtomicU32,
    binding_generation: AtomicU64,
    readback_enabled: AtomicBool,
    kind: AtlasKind,
    lifetime: crate::device::DeviceLifetime,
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
        self.free();
    }
}

impl AtlasTexture {
    pub fn new(gpu: &Gpu, kind: AtlasKind, layers: u32) -> Result<Self, GpuError> {
        Self::new_with_readback(gpu, kind, layers, default_readback_enabled())
    }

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

    pub fn set_readback_enabled(&self, enabled: bool) {
        self.readback_enabled.store(enabled, Ordering::Release);
    }

    #[must_use]
    pub fn is_readback_enabled(&self) -> bool {
        self.readback_enabled.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn page_usage(&self, layer: u32) -> Option<vk::ImageUsageFlags> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| page.usage))
    }

    pub fn ensure_page_allocated(&self, gpu: &Gpu, layer: u32) -> Result<bool, GpuError> {
        let (changed, _old) = self.ensure_page_for_extent(gpu, layer, INITIAL_PAGE_SIZE, true)?;
        Ok(changed)
    }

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

    pub fn grow_page(&self, gpu: &Gpu, layer: u32, target_size: u32) -> Result<bool, GpuError> {
        if self.page_size(layer).is_none() {
            return Ok(false);
        }
        let (changed, _old) = self.ensure_page_for_extent(gpu, layer, target_size, true)?;
        Ok(changed)
    }

    #[must_use]
    pub fn page_size(&self, layer: u32) -> Option<u32> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| page.size))
    }

    #[must_use]
    pub fn page_size_or_initial(&self, layer: u32) -> u32 {
        self.page_size(layer).unwrap_or(INITIAL_PAGE_SIZE)
    }

    #[must_use]
    pub fn page_uv_rect(&self, layer: u32, x: u32, y: u32, width: u32, height: u32) -> [f32; 4] {
        uv_rect_for_page_size(x, y, width, height, self.page_size_or_initial(layer))
    }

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

    #[must_use]
    pub fn layer_view(&self, layer: u32) -> Option<vk::ImageView> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| page.view))
    }

    #[must_use]
    pub const fn layers(&self) -> u32 {
        self.max_layers
    }

    #[must_use]
    pub fn allocated_page_count(&self) -> u32 {
        self.allocated_pages.load(Ordering::Acquire)
    }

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

    #[must_use]
    pub fn binding_generation(&self) -> u64 {
        self.binding_generation.load(Ordering::Acquire)
    }

    fn page_image_and_layout(&self, layer: u32) -> Option<(vk::Image, vk::ImageLayout)> {
        let pages = self.pages.lock().ok()?;
        pages
            .get(layer as usize)
            .and_then(|slot| slot.as_ref().map(|page| (page.image, page.layout)))
    }

    fn set_layout(&self, layer: u32, layout: vk::ImageLayout) {
        let Ok(mut pages) = self.pages.lock() else {
            return;
        };
        if let Some(Some(page)) = pages.get_mut(layer as usize) {
            page.layout = layout;
        }
    }

    #[must_use]
    pub const fn kind(&self) -> AtlasKind {
        self.kind
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasUpload {
    pub kind: AtlasKind,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl AtlasUpload {
    #[must_use]
    pub const fn bpp(&self) -> u32 {
        self.kind.bpp()
    }

    #[must_use]
    pub fn expected_len(&self) -> usize {
        (self.width as usize) * (self.height as usize) * (self.bpp() as usize)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BatchPlan {
    offsets: Vec<Option<u64>>,
    total: u64,
    layers: Vec<(AtlasKind, u32)>,
    max_extents: Vec<u32>,
}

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
        total = (total + 3) & !3;
        offsets.push(Some(total));
        total += expected as u64;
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

pub struct AtlasSet {
    pub r8: AtlasTexture,
    pub rgba: AtlasTexture,
    async_mode: AtomicBool,
    staging: Mutex<AtlasStagingState>,
}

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

struct AtlasStagingState {
    slot: Option<StagingSlot>,
    tracker: AdaptiveStagingTracker,
    async_slots: Vec<AtlasAsyncStagingSlot>,
    pending_uploads: Vec<AtlasUpload>,
    deferred_staging: DeferredDestroyQueue<StagingSlot>,
    deferred_pages: DeferredDestroyQueue<AtlasPage>,
    last_frame: u64,
    last_frames_in_flight: u32,
    sync_upload_count: u64,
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

#[must_use]
pub(crate) fn atlas_layer_counts(layers: u32) -> (u32, u32) {
    (
        layers.clamp(1, crate::pipeline::MAX_ATLAS_LAYERS),
        layers.clamp(1, crate::pipeline::EXTERNAL_TEXTURE_BASE),
    )
}

impl AtlasSet {
    pub fn new(gpu: &Gpu, layers: u32) -> Result<Self, GpuError> {
        Self::new_with_readback(gpu, layers, default_readback_enabled())
    }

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

    pub fn set_readback_enabled(&self, enabled: bool) {
        self.r8.set_readback_enabled(enabled);
        self.rgba.set_readback_enabled(enabled);
    }

    #[must_use]
    pub fn is_readback_enabled(&self) -> bool {
        self.r8.is_readback_enabled() && self.rgba.is_readback_enabled()
    }

    pub fn free_page(&self, kind: AtlasKind, layer: u32) -> bool {
        self.get(kind).free_page(layer)
    }

    #[must_use]
    pub fn page_size(&self, kind: AtlasKind, layer: u32) -> Option<u32> {
        self.get(kind).page_size(layer)
    }

    #[must_use]
    pub fn page_size_or_initial(&self, kind: AtlasKind, layer: u32) -> u32 {
        self.get(kind).page_size_or_initial(layer)
    }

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

    #[must_use]
    pub fn page_vram_bytes(&self, kind: AtlasKind, layer: u32) -> u64 {
        self.get(kind).page_vram_bytes(layer)
    }

    pub fn grow_page(
        &self,
        gpu: &Gpu,
        kind: AtlasKind,
        layer: u32,
        target_size: u32,
    ) -> Result<bool, GpuError> {
        self.get(kind).grow_page(gpu, layer, target_size)
    }

    #[must_use]
    pub const fn get(&self, kind: AtlasKind) -> &AtlasTexture {
        match kind {
            AtlasKind::R8 => &self.r8,
            AtlasKind::Rgba8 => &self.rgba,
        }
    }

    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        self.r8.vram_bytes().saturating_add(self.rgba.vram_bytes())
    }

    #[must_use]
    pub fn binding_generation(&self) -> u64 {
        self.r8
            .binding_generation()
            .wrapping_add(self.rgba.binding_generation())
    }

    #[must_use]
    pub fn allocated_page_counts(&self) -> (u32, u32) {
        (
            self.r8.allocated_page_count(),
            self.rgba.allocated_page_count(),
        )
    }

    pub fn free(&self) {
        self.r8.free();
        self.rgba.free();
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

    pub(crate) fn enable_async_uploads(&self, frames_in_flight: usize) {
        self.async_mode.store(true, Ordering::Release);
        if let Ok(mut state) = self.staging.lock() {
            let target = frames_in_flight.max(1);
            while state.async_slots.len() < target {
                state.async_slots.push(AtlasAsyncStagingSlot::new());
            }
        }
    }

    #[must_use]
    pub fn is_async_uploads_enabled(&self) -> bool {
        self.async_mode.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn pending_upload_count(&self) -> usize {
        self.staging
            .lock()
            .ok()
            .map_or(0, |state| state.pending_uploads.len())
    }

    #[must_use]
    pub fn sync_upload_count(&self) -> u64 {
        self.staging
            .lock()
            .ok()
            .map_or(0, |state| state.sync_upload_count)
    }

    #[must_use]
    pub fn async_upload_count(&self) -> u64 {
        self.staging
            .lock()
            .ok()
            .map_or(0, |state| state.async_upload_count)
    }

    #[must_use]
    pub fn deferred_staging_bytes(&self) -> u64 {
        self.staging.lock().ok().map_or(0, |state| {
            state
                .deferred_staging
                .iter()
                .fold(0u64, |acc, s| acc.saturating_add(s.size))
        })
    }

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

    pub fn upload(&self, gpu: &Gpu, upload: &AtlasUpload) -> Result<(), GpuError> {
        self.upload_batch(gpu, std::slice::from_ref(upload))
    }

    pub fn upload_batch(&self, gpu: &Gpu, updates: &[AtlasUpload]) -> Result<(), GpuError> {
        if self.async_mode.load(Ordering::Acquire) {
            return self.enqueue_upload_batch(gpu, updates);
        }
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

        for (kind, layer) in layers {
            self.get(kind)
                .set_layout(layer, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        }

        Ok(())
    }

    pub fn enqueue_upload_batch(&self, gpu: &Gpu, updates: &[AtlasUpload]) -> Result<(), GpuError> {
        let plan = plan_batch(|kind| self.get(kind).layers(), updates)?;
        if plan.total == 0 {
            return Ok(());
        }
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

#[derive(Debug)]
pub struct UploadStaging {
    buffer: Buffer,
}

impl UploadStaging {
    pub fn new(gpu: &Gpu, capacity: u64) -> Result<Self, GpuError> {
        let buffer = gpu.create_buffer(
            capacity.max(1),
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryKind::HostVisible,
            "atlas-staging",
        )?;
        Ok(Self { buffer })
    }

    #[must_use]
    pub fn capacity(&self) -> u64 {
        self.buffer.size
    }

    #[must_use]
    pub const fn raw(&self) -> vk::Buffer {
        self.buffer.raw
    }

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
        assert_eq!(PAGE_SIZE, 2048);
    }

    #[test]
    fn atlas_vram_bytes_math() {
        const MIB: u64 = 1024 * 1024;
        assert_eq!(AtlasKind::R8.page_vram_bytes(), 4 * MIB);
        assert_eq!(AtlasKind::Rgba8.page_vram_bytes(), 16 * MIB);

        assert_eq!(atlas_vram_bytes(1, 1), 20 * MIB);
        assert_eq!(atlas_vram_bytes(0, 0), 0);
        let (max_r8, max_rgba) = atlas_layer_counts(ATLAS_LAYERS);
        assert_eq!(atlas_vram_bytes(max_r8, max_rgba), 1024 * MIB);
        assert_eq!(atlas_vram_bytes(3, 2), 44 * MIB);
    }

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
        assert_eq!(ATLAS_LAYERS, crate::pipeline::MAX_ATLAS_LAYERS);
    }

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
        assert_eq!(plan.offsets[0], Some(0));
        assert_eq!(plan.offsets[1], Some(64));
        assert_eq!(plan.offsets[2], Some(128));
        assert_eq!(plan.total, 192);
        assert_eq!(plan.layers, vec![(AtlasKind::R8, 0), (AtlasKind::R8, 1)]);
    }

    #[test]
    fn a_batch_offset_is_always_a_multiple_of_the_texel_block() {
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
        assert_eq!(atlases.allocated_page_counts(), (0, 0));
        assert_eq!(atlases.vram_bytes(), 0);
        assert!(atlases.r8.layer_view(0).is_none());
        assert!(atlases.r8.layer_view(1).is_none());
        assert!(atlases.rgba.layer_view(0).is_none());
        assert!(atlases.rgba.layer_view(1).is_none());
        let gen0 = atlases.binding_generation();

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

        atlases
            .upload(&gpu, &r8_upload)
            .expect("re-upload r8 page 2");
        assert_eq!(atlases.allocated_page_counts(), (2, 0));
        assert_eq!(atlases.binding_generation(), gen1);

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

        assert!(atlases.free_page(AtlasKind::Rgba8, 1));
        assert!(!atlases.free_page(AtlasKind::Rgba8, 1));
        assert!(!atlases.free_page(AtlasKind::R8, ATLAS_LAYERS));
        assert_eq!(atlases.allocated_page_counts(), (2, 0));
        assert_eq!(atlases.vram_bytes(), 512 * KIB);
        assert!(atlases.rgba.layer_view(1).is_none());
        let gen3 = atlases.binding_generation();
        assert!(gen3 > gen2);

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
