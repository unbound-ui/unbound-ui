//! 托管外部 RGBA8 纹理生命周期管理器。
//!
//! 负责外部 Bindless 槽位（`48..304`）上由渲染器全权托管的 RGBA8 纹理的创建、
//! 像素上传与原地覆写、采样器热切换、零拷贝模糊输出存储槽位分配以及基于
//! [`DeferredDestroyQueue`] 的安全延迟销毁。

use std::collections::HashMap;

use ash::vk;

use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Gpu, GpuError, MemoryKind};
use crate::frame::image_barrier;
use crate::pipeline::{
    EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS, ExternalTextureFilter, ExternalTextureSlots,
    MAX_RGBA_BINDLESS_SLOTS, Pipelines, TextureAddressMode,
};

/// 渲染器托管的外部 RGBA8 纹理描述。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ManagedExternalTextureDesc {
    /// 纹理宽度（像素，必须大于 0）。
    pub width: u32,
    /// 纹理高度（像素，必须大于 0）。
    pub height: u32,
    /// 标记源像素语义是否为 sRGB（底层统一按 `R8G8B8A8_UNORM` 创建，由片元着色器统一执行单次 `srgb_to_linear` 解码）。
    pub srgb: bool,
    /// 纹理采样过滤模式（默认线性过滤）。
    pub filter: ExternalTextureFilter,
    /// 纹理 UV 寻址模式（默认边缘钳制，可切换为 `Repeat` 零缝隙平铺）。
    pub address_mode: TextureAddressMode,
}

impl ManagedExternalTextureDesc {
    /// 构造外部 RGBA8 纹理描述（默认线性过滤 + 边缘钳制）。
    #[must_use]
    pub const fn new(width: u32, height: u32, srgb: bool) -> Self {
        Self {
            width,
            height,
            srgb,
            filter: ExternalTextureFilter::Linear,
            address_mode: TextureAddressMode::ClampToEdge,
        }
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

    /// 计算该描述对应的 RGBA8 像素字节长度，并校验尺寸合法性与乘法不溢出。
    ///
    /// # Errors
    /// 当宽高任意一维为 0 或字节总数溢出时返回 [`GpuError::InvalidArgument`]。
    pub fn expected_byte_len(self) -> Result<usize, GpuError> {
        if self.width == 0 || self.height == 0 {
            return Err(GpuError::InvalidArgument(format!(
                "managed external texture dimensions must be non-zero, got {}x{}",
                self.width, self.height
            )));
        }
        let bytes = u64::from(self.width)
            .checked_mul(u64::from(self.height))
            .and_then(|pixels| pixels.checked_mul(4))
            .and_then(|total| usize::try_from(total).ok())
            .ok_or_else(|| {
                GpuError::InvalidArgument(format!(
                    "managed external texture byte size overflows usize for {}x{}",
                    self.width, self.height
                ))
            })?;
        Ok(bytes)
    }

    /// 校验 RGBA8 像素切片长度与纹理描述是否严格匹配。
    ///
    /// # Errors
    /// 当尺寸非法或 `rgba.len()` 不等于 `width * height * 4` 时返回 [`GpuError::InvalidArgument`]。
    pub fn validate_rgba(self, rgba: &[u8]) -> Result<usize, GpuError> {
        let expected = self.expected_byte_len()?;
        if rgba.len() != expected {
            return Err(GpuError::InvalidArgument(format!(
                "managed external texture expects {expected} RGBA8 bytes for {}x{}, got {}",
                self.width,
                self.height,
                rgba.len()
            )));
        }
        Ok(expected)
    }

    /// 返回该纹理对应的 Vulkan 像素格式。
    ///
    /// 外部 RGBA8 纹理统一采用 `R8G8B8A8_UNORM`（与内部 RGBA 图集页保持一致），
    /// 由 `uber.frag` 的 `PRIM_IMAGE` 分支统一执行单次 `srgb_to_linear` 解码，
    /// 避免硬件 sRGB 采样与着色器重复解码叠加造成双重压暗。
    #[must_use]
    pub const fn vk_format(self) -> vk::Format {
        let _ = self.srgb;
        vk::Format::R8G8B8A8_UNORM
    }
}

/// 渲染器托管的单个外部 RGBA8 纹理及其底层 Vulkan 资源。
#[derive(Debug)]
struct ManagedExternalTexture {
    desc: ManagedExternalTextureDesc,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    storage_capable: bool,
    /// 驱动实际分配的设备本地显存字节数（`requirements.size`）。
    allocation_bytes: u64,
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

/// 创建托管外部 RGBA8 纹理的底层 Vulkan 图像、显存与图像视图。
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

/// 创建支持计算存储写入的托管外部 RGBA8 纹理。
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
                    .mip_levels(1)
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
                        .level_count(1)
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
            allocation_bytes: requirements.size,
        })
    }
}

/// 经临时 Staging 缓冲区将紧凑 RGBA8 像素上传至目标图像并转换为 `SHADER_READ_ONLY_OPTIMAL`。
fn upload_rgba8_to_image(
    gpu: &Gpu,
    image: vk::Image,
    width: u32,
    height: u32,
    old_layout: vk::ImageLayout,
    rgba: &[u8],
) -> Result<(), GpuError> {
    let staging = gpu.create_buffer(
        rgba.len() as u64,
        vk::BufferUsageFlags::TRANSFER_SRC,
        MemoryKind::HostVisible,
        "managed-external-staging",
    )?;
    // SAFETY: `staging` 由本次调用独占，写入并刷写后经一次性命令缓冲区拷贝并等待完成再释放。
    let upload_result = unsafe {
        if !gpu.write_host(&staging, 0, rgba) {
            Err(GpuError::Allocation(
                "managed external staging buffer is not host mapped".into(),
            ))
        } else {
            let (src_stage, src_access) = if old_layout == vk::ImageLayout::UNDEFINED {
                (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
            } else {
                (
                    vk::PipelineStageFlags2::FRAGMENT_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                )
            };
            let to_copy = [image_barrier(
                image,
                old_layout,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                src_stage,
                src_access,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_WRITE,
                false,
            )];
            let to_shader_read = [image_barrier(
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_WRITE,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            )];
            let cmd = gpu.begin_single_time()?;
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_copy),
            );
            gpu.device.cmd_copy_buffer_to_image(
                *cmd,
                staging.raw,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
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
                    .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                    .image_extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })],
            );
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_shader_read),
            );
            gpu.end_single_time(cmd)
        }
    };
    // SAFETY: `end_single_time` 已等待图形队列完成或命令从未提交，暂存缓冲区可安全销毁。
    unsafe {
        gpu.destroy_buffer(&staging);
    }
    upload_result
}

/// 托管外部 RGBA8 纹理子管理器：维护活跃纹理表与按帧代次延迟销毁队列。
#[derive(Debug, Default)]
pub(crate) struct ExternalTextureManager {
    managed: HashMap<u32, ManagedExternalTexture>,
    deferred_destroys: DeferredDestroyQueue<ManagedExternalTexture>,
}

impl ExternalTextureManager {
    /// 创建空的托管外部纹理管理器。
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            managed: HashMap::new(),
            deferred_destroys: DeferredDestroyQueue::new(),
        }
    }

    /// 检查 `slot` 是否属于当前托管的外部 RGBA8 纹理。
    #[must_use]
    pub(crate) fn contains(&self, slot: u32) -> bool {
        self.managed.contains_key(&slot)
    }

    /// 查询指定外部槽位对应的托管纹理描述；若槽位未托管则返回 `None`。
    #[must_use]
    pub(crate) fn desc(&self, slot: u32) -> Option<ManagedExternalTextureDesc> {
        self.managed.get(&slot).map(|tex| tex.desc)
    }

    /// 查询指定托管外部纹理的图像视图。
    #[must_use]
    pub(crate) fn slot_view(&self, slot: u32) -> Option<vk::ImageView> {
        self.managed.get(&slot).map(|tex| tex.view)
    }

    /// 查询指定托管外部纹理的底层图像句柄与图像视图。
    #[must_use]
    pub(crate) fn slot_image_and_view(&self, slot: u32) -> Option<(vk::Image, vk::ImageView)> {
        self.managed.get(&slot).map(|tex| (tex.image, tex.view))
    }

    /// 当前处于延迟销毁队列中等待在飞帧退役的托管外部纹理数量。
    #[must_use]
    pub(crate) fn pending_destroys(&self) -> usize {
        self.deferred_destroys.len()
    }

    /// 当前活跃的托管外部纹理数量。
    #[must_use]
    pub(crate) fn active_count(&self) -> usize {
        self.managed.len()
    }

    /// 当前活跃及延迟销毁队列中所有托管外部纹理占用的显存总字节数。
    #[must_use]
    pub(crate) fn vram_bytes(&self) -> u64 {
        let active = self
            .managed
            .values()
            .fold(0u64, |acc, tex| acc.saturating_add(tex.allocation_bytes));
        let deferred = self
            .deferred_destroys
            .iter()
            .fold(0u64, |acc, tex| acc.saturating_add(tex.allocation_bytes));
        active.saturating_add(deferred)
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
        if let Err(error) = upload_rgba8_to_image(
            gpu,
            texture.image,
            desc.width,
            desc.height,
            vk::ImageLayout::UNDEFINED,
            rgba,
        ) {
            // SAFETY: 图像尚未绑定到任何描述符集，可立即销毁。
            unsafe { texture.destroy(gpu) };
            external_slots.release(slot);
            return Err(error);
        }
        let sampler = pipelines.sampler_for(desc.filter, desc.address_mode);
        if let Err(error) = pipelines.bind_external_texture(gpu, slot, texture.view, sampler) {
            // SAFETY: 描述符绑定失败，无帧引用该纹理，可立即销毁。
            unsafe { texture.destroy(gpu) };
            external_slots.release(slot);
            return Err(error);
        }
        self.managed.insert(slot, texture);
        Ok(slot)
    }

    /// 动态切换已托管外部 RGBA8 纹理槽的采样过滤与 UV 寻址模式（零像素重传）。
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
        let Some(texture) = self.managed.get_mut(&slot) else {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not a managed external texture"
            )));
        };
        let sampler = pipelines.sampler_for(filter, address_mode);
        pipelines.bind_external_texture(gpu, slot, texture.view, sampler)?;
        texture.desc.filter = filter;
        texture.desc.address_mode = address_mode;
        Ok(())
    }

    /// 对已托管外部 RGBA8 纹理槽执行同尺寸原地像素覆写。
    pub(crate) fn update_rgba8(&self, gpu: &Gpu, slot: u32, rgba: &[u8]) -> Result<(), GpuError> {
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
        upload_rgba8_to_image(
            gpu,
            texture.image,
            texture.desc.width,
            texture.desc.height,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            rgba,
        )
    }

    /// 立即解除托管外部纹理槽的描述符绑定并归还槽位，底层 Vulkan 对象推入延迟销毁队列。
    pub(crate) fn destroy_texture(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        frame_index: u64,
        frames_in_flight: u32,
        slot: u32,
    ) -> Result<(), GpuError> {
        if !ExternalTextureSlots::owns(slot) {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not an external texture slot"
            )));
        }
        let Some(texture) = self.managed.remove(&slot) else {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not a managed external texture"
            )));
        };
        if let Err(error) = pipelines.unbind_external_texture(gpu, slot) {
            self.managed.insert(slot, texture);
            return Err(error);
        }
        external_slots.release(slot);
        self.deferred_destroys
            .defer(frame_index, frames_in_flight, texture);
        Ok(())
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
        Ok(slot)
    }

    /// 回收已完成全部在飞帧引用的延迟销毁外部纹理。
    pub(crate) fn reclaim_deferred(&mut self, gpu: &Gpu, completed_generation: u64) {
        self.deferred_destroys
            .drain_ready_with(completed_generation, |texture| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用该纹理。
                unsafe { texture.destroy(gpu) };
            });
    }

    /// 销毁全部存活及延迟销毁队列中的托管外部纹理。
    ///
    /// # Safety
    /// 调用方须确保设备已空闲且引用这些视图的描述符集已销毁。
    pub(crate) unsafe fn destroy(&mut self, gpu: &Gpu) {
        for (_, texture) in self.managed.drain() {
            // SAFETY: 设备已空闲，可直接销毁托管外部纹理。
            unsafe { texture.destroy(gpu) };
        }
        self.deferred_destroys.drain_all_with(|texture| {
            // SAFETY: 设备已空闲，可立即排空全部延迟销毁对象。
            unsafe { texture.destroy(gpu) };
        });
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{ExternalTextureManager, ManagedExternalTextureDesc};
    use crate::device::GpuError;
    use crate::pipeline::EXTERNAL_TEXTURE_BASE;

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
}
