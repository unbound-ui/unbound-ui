//! 离屏 3D 视口自定义渲染 Pass 管理器。
//!
//! 负责多实例离屏 3D 视口附件（颜色、可选 4x MSAA 解析、深度）的分配、
//! MSAA 能力回退、按在飞帧代次对齐的挂起提升与延迟销毁、确定性升序 Pass 录制以及 RGBA8 回读。

use std::collections::HashMap;

use ash::vk;

use crate::custom_pass::{
    CustomViewportPass, RenderTargetMode, ViewportCamera3D, ViewportDepthMode,
    ViewportDeviceContext, ViewportFrameInfo, ViewportId, ViewportMsaa, ViewportPassContext,
    ViewportPrePassContext, ViewportReadback, ViewportRenderPassDesc, clamp_render_scale,
};
use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Gpu, GpuError, MemoryKind};
use crate::frame::image_barrier;
use crate::mesh_viewport::{MeshSubmesh, MeshVertex3D, MeshViewportParams, MeshViewportRenderer};
use crate::pipeline::{DEPTH_FORMAT, EXTERNAL_TEXTURE_SLOTS, ExternalTextureSlots, Pipelines};

/// 3D 视口离屏颜色附件格式（与托管外部纹理及 `uber.frag` 的 `srgb_to_linear` 路径保持一致）。
const VIEWPORT_COLOR_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// 按给定的颜色/深度帧缓冲采样能力掩码解析实际生效的 3D 视口 MSAA 级别（不支持 4x 时安全回退至 1x）。
#[must_use]
pub(crate) fn resolve_viewport_msaa_from_flags(
    color_counts: vk::SampleCountFlags,
    depth_counts: vk::SampleCountFlags,
    requested: ViewportMsaa,
) -> ViewportMsaa {
    match requested {
        ViewportMsaa::X1 => ViewportMsaa::X1,
        ViewportMsaa::X4 => {
            let supported = color_counts & depth_counts;
            if supported.contains(vk::SampleCountFlags::TYPE_4) {
                ViewportMsaa::X4
            } else {
                ViewportMsaa::X1
            }
        }
    }
}

/// 按物理设备帧缓冲采样能力解析实际生效的 3D 视口 MSAA 级别（不支持 4x 时安全回退至 1x）。
fn resolve_viewport_msaa(gpu: &Gpu, requested: ViewportMsaa) -> ViewportMsaa {
    let limits = gpu.properties.limits;
    resolve_viewport_msaa_from_flags(
        limits.framebuffer_color_sample_counts,
        limits.framebuffer_depth_sample_counts,
        requested,
    )
}

/// 创建单个 3D 视口离屏图像、设备本地显存与 2D 图像视图（中途失败自动回滚）。
///
/// # Safety
/// 调用方须确保 `gpu` 持有有效的 Vulkan 逻辑设备句柄。
#[allow(clippy::too_many_arguments)]
unsafe fn create_viewport_image(
    gpu: &Gpu,
    width: u32,
    height: u32,
    format: vk::Format,
    samples: vk::SampleCountFlags,
    usage: vk::ImageUsageFlags,
    is_depth: bool,
) -> Result<(vk::Image, vk::DeviceMemory, vk::ImageView, u64), GpuError> {
    let device = &gpu.device;
    // SAFETY: 顺序创建图像、显存与视图，任何步骤失败都会销毁已创建资源防止泄漏。
    unsafe {
        let image = device
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(format)
                    .extent(vk::Extent3D {
                        width: width.max(1),
                        height: height.max(1),
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(samples)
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
                    "no device-local memory for viewport attachment".into(),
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
        let aspect = if is_depth {
            vk::ImageAspectFlags::DEPTH
        } else {
            vk::ImageAspectFlags::COLOR
        };
        let view = match device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(aspect)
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
        Ok((image, memory, view, requirements.size))
    }
}

/// 单个离屏 3D 视口持有的颜色、可选 4x MSAA 与深度附件集合。
#[derive(Debug)]
struct ViewportAttachments {
    width: u32,
    height: u32,
    sample_count: ViewportMsaa,
    depth_mode: ViewportDepthMode,
    /// 1x 解析后颜色图像（供 UI Bindless 采样与 CPU 回读）。
    resolve_image: vk::Image,
    resolve_memory: vk::DeviceMemory,
    resolve_view: vk::ImageView,
    resolve_layout: vk::ImageLayout,
    /// 可选 4x MSAA 颜色附件（仅 `ViewportMsaa::X4` 时分配）。
    msaa_color: Option<(vk::Image, vk::DeviceMemory, vk::ImageView)>,
    /// 深度附件（采样数与 `sample_count` 一致）。
    depth_image: vk::Image,
    depth_memory: vk::DeviceMemory,
    depth_view: vk::ImageView,
    /// 解析颜色目标实际显存字节数。
    resolve_bytes: u64,
    /// 可选 4x MSAA 颜色附件实际显存字节数。
    msaa_bytes: u64,
    /// 深度附件实际显存字节数。
    depth_bytes: u64,
}

impl ViewportAttachments {
    #[inline]
    const fn allocation_bytes(&self) -> u64 {
        self.resolve_bytes
            .saturating_add(self.msaa_bytes)
            .saturating_add(self.depth_bytes)
    }
}

impl ViewportAttachments {
    /// 分配指定尺寸、采样数与深度模式的离屏 3D 视口附件集合。
    fn new(
        gpu: &Gpu,
        width: u32,
        height: u32,
        sample_count: ViewportMsaa,
        depth_mode: ViewportDepthMode,
    ) -> Result<Self, GpuError> {
        // SAFETY: 顺序创建各附件图像；任意步骤失败立即销毁已创建资源防止泄漏。
        unsafe {
            let (resolve_image, resolve_memory, resolve_view, resolve_bytes) =
                create_viewport_image(
                    gpu,
                    width,
                    height,
                    VIEWPORT_COLOR_FORMAT,
                    vk::SampleCountFlags::TYPE_1,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_SRC
                        | vk::ImageUsageFlags::TRANSFER_DST,
                    false,
                )?;

            let (msaa_color, msaa_bytes) = if sample_count == ViewportMsaa::X4 {
                match create_viewport_image(
                    gpu,
                    width,
                    height,
                    VIEWPORT_COLOR_FORMAT,
                    vk::SampleCountFlags::TYPE_4,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT,
                    false,
                ) {
                    Ok((img, mem, view, bytes)) => (Some((img, mem, view)), bytes),
                    Err(err) => {
                        gpu.device.destroy_image_view(resolve_view, None);
                        gpu.device.destroy_image(resolve_image, None);
                        gpu.device.free_memory(resolve_memory, None);
                        return Err(err);
                    }
                }
            } else {
                (None, 0)
            };

            let (depth_image, depth_memory, depth_view, depth_bytes) = match create_viewport_image(
                gpu,
                width,
                height,
                DEPTH_FORMAT,
                sample_count.vk_sample_count(),
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                true,
            ) {
                Ok(depth) => depth,
                Err(err) => {
                    if let Some((img, mem, view)) = msaa_color {
                        gpu.device.destroy_image_view(view, None);
                        gpu.device.destroy_image(img, None);
                        gpu.device.free_memory(mem, None);
                    }
                    gpu.device.destroy_image_view(resolve_view, None);
                    gpu.device.destroy_image(resolve_image, None);
                    gpu.device.free_memory(resolve_memory, None);
                    return Err(err);
                }
            };

            Ok(Self {
                width,
                height,
                sample_count,
                depth_mode,
                resolve_image,
                resolve_memory,
                resolve_view,
                resolve_layout: vk::ImageLayout::UNDEFINED,
                msaa_color,
                depth_image,
                depth_memory,
                depth_view,
                resolve_bytes,
                msaa_bytes,
                depth_bytes,
            })
        }
    }

    /// 销毁全部视口附件图像、视图与显存。
    ///
    /// # Safety
    /// 调用方须确保已无在飞命令缓冲区引用这些附件。
    unsafe fn destroy(self, gpu: &Gpu) {
        let device = &gpu.device;
        // SAFETY: 调用方保证已无在飞命令缓冲区引用这些视口附件。
        unsafe {
            if let Some((img, mem, view)) = self.msaa_color {
                device.destroy_image_view(view, None);
                device.destroy_image(img, None);
                device.free_memory(mem, None);
            }
            device.destroy_image_view(self.depth_view, None);
            device.destroy_image(self.depth_image, None);
            device.free_memory(self.depth_memory, None);
            device.destroy_image_view(self.resolve_view, None);
            device.destroy_image(self.resolve_image, None);
            device.free_memory(self.resolve_memory, None);
        }
    }
}

/// 离屏 3D 视口的渲染后端类型：自定义回调或内置持久化网格管线。
#[derive(Debug)]
enum ViewportPassKind {
    Custom(Box<dyn CustomViewportPass>),
    BuiltInMesh(MeshViewportParams),
}

/// 渲染器托管的单个离屏 3D 视口实例与自定义 Pass 状态。
#[derive(Debug)]
struct ManagedViewport3D {
    kind: ViewportPassKind,
    slot: u32,
    desc: ViewportRenderPassDesc,
    desired_extent: Option<(u32, u32)>,
    attachments: Option<ViewportAttachments>,
    /// 挂起等待前序在飞帧围栏退役后再切换 Bindless 绑定的新离屏附件。
    pending_attachments: Option<ViewportAttachments>,
    has_rendered: bool,
    detached: bool,
}

/// 离屏 3D 视口子管理器：收拢已注册 Pass 映射、内置网格渲染器、延迟销毁队列与调度统计。
#[derive(Debug, Default)]
pub(crate) struct Viewport3DManager {
    /// 已注册的自定义离屏 3D 视口渲染 Pass 映射表。
    passes: HashMap<ViewportId, ManagedViewport3D>,
    /// 视口重建或注销后等待在飞帧退役的旧附件延迟销毁队列。
    deferred_destroys: DeferredDestroyQueue<ViewportAttachments>,
    /// 惰性初始化的内置持久化 VBO/IBO 三维网格渲染器。
    mesh_renderer: Option<MeshViewportRenderer>,
    /// 最近一次已知已完成的 GPU 时间线代数（用于持久化 VBO/IBO 原地复用安全检查）。
    last_completed_generation: u64,
    /// 累计录制的自定义 3D 视口 Pass 调度次数（供测试与诊断读取后清零）。
    pass_dispatches: u32,
}

impl Viewport3DManager {
    /// 创建空的 3D 视口管理器。
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            passes: HashMap::new(),
            deferred_destroys: DeferredDestroyQueue::new(),
            mesh_renderer: None,
            last_completed_generation: 0,
            pass_dispatches: 0,
        }
    }

    fn ensure_mesh_renderer(
        &mut self,
        gpu: &Gpu,
        bindless_set_layout: vk::DescriptorSetLayout,
    ) -> Result<&mut MeshViewportRenderer, GpuError> {
        if self.mesh_renderer.is_none() {
            self.mesh_renderer = Some(MeshViewportRenderer::new(gpu, bindless_set_layout)?);
        }
        self.mesh_renderer
            .as_mut()
            .ok_or_else(|| GpuError::Allocation("mesh_renderer failed to initialize".into()))
    }

    /// 注册自定义离屏 3D 视口渲染 Pass 并返回其分配的 Bindless 槽位。
    pub(crate) fn register_pass(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        mut pass: Box<dyn CustomViewportPass>,
    ) -> Result<u32, GpuError> {
        let id = pass.viewport_id();
        let mut desc = pass.render_pass_desc();
        desc.viewport_id = id;
        desc.render_scale = clamp_render_scale(desc.render_scale);
        let dev = ViewportDeviceContext::new(gpu, pipelines.set_layout);

        if let Some(existing) = self.passes.get_mut(&id) {
            pass.on_attach(&dev)?;
            let was_detached = existing.detached;
            let old_kind = core::mem::replace(&mut existing.kind, ViewportPassKind::Custom(pass));
            if !was_detached
                && let ViewportPassKind::Custom(mut old_pass) = old_kind
            {
                gpu.wait_idle();
                old_pass.on_detach(&dev);
            }
            existing.detached = false;
            desc.bindless_slot = existing.slot;
            existing.desc = desc;
            return Ok(existing.slot);
        }

        let slot = external_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "all {EXTERNAL_TEXTURE_SLOTS} external bindless slots are in use"
            ))
        })?;
        if let Err(error) = pipelines.unbind_external_texture(gpu, slot) {
            external_slots.release(slot);
            return Err(error);
        }
        if let Err(error) = pass.on_attach(&dev) {
            external_slots.release(slot);
            return Err(error);
        }
        desc.bindless_slot = slot;
        self.passes.insert(
            id,
            ManagedViewport3D {
                kind: ViewportPassKind::Custom(pass),
                slot,
                desc,
                desired_extent: None,
                attachments: None,
                pending_attachments: None,
                has_rendered: false,
                detached: false,
            },
        );
        Ok(slot)
    }

    /// 注册内置持久化 VBO/IBO 三维网格视口并返回分配的 Bindless 槽位。
    pub(crate) fn register_mesh_viewport(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        id: ViewportId,
        mut desc: ViewportRenderPassDesc,
        params: MeshViewportParams,
    ) -> Result<u32, GpuError> {
        let _ = self.ensure_mesh_renderer(gpu, pipelines.set_layout)?;
        desc.viewport_id = id;
        desc.render_scale = clamp_render_scale(desc.render_scale);

        if let Some(existing) = self.passes.get_mut(&id) {
            let was_detached = existing.detached;
            let old_kind =
                core::mem::replace(&mut existing.kind, ViewportPassKind::BuiltInMesh(params));
            if !was_detached
                && let ViewportPassKind::Custom(mut old_pass) = old_kind
            {
                gpu.wait_idle();
                let dev = ViewportDeviceContext::new(gpu, pipelines.set_layout);
                old_pass.on_detach(&dev);
            }
            existing.detached = false;
            desc.bindless_slot = existing.slot;
            existing.desc = desc;
            return Ok(existing.slot);
        }

        let slot = external_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "all {EXTERNAL_TEXTURE_SLOTS} external bindless slots are in use"
            ))
        })?;
        if let Err(error) = pipelines.unbind_external_texture(gpu, slot) {
            external_slots.release(slot);
            return Err(error);
        }
        desc.bindless_slot = slot;
        self.passes.insert(
            id,
            ManagedViewport3D {
                kind: ViewportPassKind::BuiltInMesh(params),
                slot,
                desc,
                desired_extent: None,
                attachments: None,
                pending_attachments: None,
                has_rendered: false,
                detached: false,
            },
        );
        Ok(slot)
    }

    /// 上传或更新指定网格视口的持久化 VBO/IBO 数据及可选多材质子网格列表。
    #[expect(
        clippy::too_many_arguments,
        reason = "internal viewport manager mesh upload forwarding"
    )]
    pub(crate) fn upload_mesh(
        &mut self,
        gpu: &Gpu,
        bindless_set_layout: vk::DescriptorSetLayout,
        frame_index: u64,
        id: ViewportId,
        vertices: &[MeshVertex3D],
        indices: Option<&[u32]>,
        submeshes: &[MeshSubmesh],
    ) -> Result<(), GpuError> {
        if !self.passes.contains_key(&id) {
            return Err(GpuError::InvalidArgument(format!(
                "viewport pass {} is not registered",
                id.raw()
            )));
        }
        let completed = self.last_completed_generation;
        let renderer = self.ensure_mesh_renderer(gpu, bindless_set_layout)?;
        renderer.upload_mesh(
            gpu,
            frame_index,
            completed,
            id,
            vertices,
            indices,
            submeshes,
        )
    }

    /// 原地热更新指定网格视口当前帧槽位的顶点缓冲，不重建索引缓冲。
    #[expect(
        clippy::too_many_arguments,
        reason = "internal viewport manager animated vertex update forwarding"
    )]
    pub(crate) fn update_mesh_vertices(
        &mut self,
        gpu: &Gpu,
        bindless_set_layout: vk::DescriptorSetLayout,
        frame_index: u64,
        frame_slot: usize,
        id: ViewportId,
        vertices: &[MeshVertex3D],
        recompute_aabb: bool,
    ) -> Result<(), GpuError> {
        if !self.passes.contains_key(&id) {
            return Err(GpuError::InvalidArgument(format!(
                "viewport pass {} is not registered",
                id.raw()
            )));
        }
        let renderer = self.ensure_mesh_renderer(gpu, bindless_set_layout)?;
        renderer.update_vertices(gpu, frame_index, frame_slot, id, vertices, recompute_aabb)
    }

    /// 更新指定视口的 3D 轨道相机参数。
    pub(crate) fn update_mesh_camera(
        &mut self,
        id: ViewportId,
        camera: ViewportCamera3D,
    ) -> Result<(), GpuError> {
        let Some(entry) = self.passes.get_mut(&id) else {
            return Err(GpuError::InvalidArgument(format!(
                "viewport pass {} is not registered",
                id.raw()
            )));
        };
        entry.desc.camera = camera;
        Ok(())
    }

    /// 更新指定内置网格视口的着色与辅助线参数。
    pub(crate) fn update_mesh_params(
        &mut self,
        id: ViewportId,
        params: MeshViewportParams,
    ) -> Result<(), GpuError> {
        let Some(entry) = self.passes.get_mut(&id) else {
            return Err(GpuError::InvalidArgument(format!(
                "viewport pass {} is not registered",
                id.raw()
            )));
        };
        entry.kind = ViewportPassKind::BuiltInMesh(params);
        Ok(())
    }

    /// 清空指定视口的持久化网格缓冲。
    pub(crate) fn clear_mesh(
        &mut self,
        gpu: &Gpu,
        frame_index: u64,
        id: ViewportId,
    ) -> Result<(), GpuError> {
        if !self.passes.contains_key(&id) {
            return Err(GpuError::InvalidArgument(format!(
                "viewport pass {} is not registered",
                id.raw()
            )));
        }
        if let Some(renderer) = self.mesh_renderer.as_mut() {
            renderer.remove_slot(gpu, frame_index, id);
        }
        Ok(())
    }

    /// 返回内置网格渲染器占用的持久 VBO/IBO 显存总字节数。
    #[must_use]
    pub(crate) fn mesh_vram_bytes(&self) -> u64 {
        self.mesh_renderer.as_ref().map_or(0, |r| r.vram_bytes())
    }

    /// 注销指定 3D 视口 Pass：解绑并归还 Bindless 槽位，旧离屏附件推入延迟销毁队列。
    pub(crate) fn unregister_pass(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        frame_index: u64,
        id: ViewportId,
    ) -> Result<(), GpuError> {
        let Some(entry) = self.passes.remove(&id) else {
            return Err(GpuError::InvalidArgument(format!(
                "viewport pass {} is not registered",
                id.raw()
            )));
        };
        if let Err(error) = pipelines.unbind_external_texture(gpu, entry.slot) {
            self.passes.insert(id, entry);
            return Err(error);
        }
        external_slots.release(entry.slot);
        if !entry.detached
            && let ViewportPassKind::Custom(mut pass) = entry.kind
        {
            gpu.wait_idle();
            let dev = ViewportDeviceContext::new(gpu, pipelines.set_layout);
            pass.on_detach(&dev);
        }
        if let Some(pending) = entry.pending_attachments {
            // SAFETY: 挂起附件尚未绑定到描述符集，无在飞帧引用，可直接销毁。
            unsafe { pending.destroy(gpu) };
        }
        if let Some(attachments) = entry.attachments {
            self.deferred_destroys
                .defer(frame_index, gpu.frames_in_flight(), attachments);
        }
        if let Some(renderer) = self.mesh_renderer.as_mut() {
            renderer.remove_slot(gpu, frame_index, id);
        }
        Ok(())
    }

    /// 仅更新已注册 3D 视口的布局矩形、渲染缩放与物理尺寸，保留自定义 Pass 自身的渲染描述符配置。
    pub(crate) fn sync_layout(
        &mut self,
        gpu: &Gpu,
        id: ViewportId,
        bounds: unbound_math::Rect,
        render_scale: f32,
        physical_extent: Option<(u32, u32)>,
    ) -> Result<Option<u32>, GpuError> {
        let mut desc = {
            let Some(entry) = self.passes.get(&id) else {
                return Err(GpuError::InvalidArgument(format!(
                    "viewport pass {} is not registered",
                    id.raw()
                )));
            };
            match &entry.kind {
                ViewportPassKind::Custom(pass) => pass.render_pass_desc(),
                ViewportPassKind::BuiltInMesh(_) => entry.desc,
            }
        };
        desc.bounds = bounds;
        desc.render_scale = clamp_render_scale(render_scale);
        self.sync_target(gpu, id, desc, physical_extent)
    }

    /// 同步指定 3D 视口的渲染描述与目标物理尺寸，按需创建新附件并挂起等待安全绑定。
    pub(crate) fn sync_target(
        &mut self,
        gpu: &Gpu,
        id: ViewportId,
        mut desc: ViewportRenderPassDesc,
        physical_extent: Option<(u32, u32)>,
    ) -> Result<Option<u32>, GpuError> {
        let Some(entry) = self.passes.get_mut(&id) else {
            return Err(GpuError::InvalidArgument(format!(
                "viewport pass {} is not registered",
                id.raw()
            )));
        };
        desc.viewport_id = id;
        desc.bindless_slot = entry.slot;
        desc.render_scale = clamp_render_scale(desc.render_scale);
        entry.desc = desc;

        let sanitized_extent = physical_extent.filter(|&(w, h)| w > 0 && h > 0);
        entry.desired_extent = sanitized_extent;
        let Some((w, h)) = sanitized_extent else {
            return Ok(None);
        };

        let effective_msaa = resolve_viewport_msaa(gpu, desc.sample_count);
        let target_att = entry
            .pending_attachments
            .as_ref()
            .or(entry.attachments.as_ref());
        let needs_recreate = match target_att {
            Some(att) => {
                att.width != w
                    || att.height != h
                    || att.sample_count != effective_msaa
                    || att.depth_mode != desc.depth_mode
            }
            None => true,
        };
        if needs_recreate {
            let new_attachments =
                ViewportAttachments::new(gpu, w, h, effective_msaa, desc.depth_mode)?;
            if let Some(superseded) = entry.pending_attachments.replace(new_attachments) {
                // SAFETY: 被覆盖的挂起附件从未绑定到描述符集，无在飞帧引用，可直接销毁。
                unsafe { superseded.destroy(gpu) };
            }
        }
        Ok(Some(entry.slot))
    }

    /// 查询指定 3D 视口可供 UI 采样的 Bindless 槽位（仅在完成首帧渲染且附件就绪后返回 `Some`）。
    #[must_use]
    pub(crate) fn bindless_slot(&self, id: ViewportId) -> Option<u32> {
        self.passes.get(&id).and_then(|entry| {
            if entry.has_rendered && entry.attachments.is_some() {
                Some(entry.slot)
            } else {
                None
            }
        })
    }

    /// 取出并清零累计录制的自定义 3D 视口 Pass 调度次数。
    #[must_use]
    pub(crate) fn take_pass_dispatches(&mut self) -> u32 {
        core::mem::take(&mut self.pass_dispatches)
    }

    /// 返回当前全部已注册 3D 视口标识（按 [`ViewportId`] 升序排列）。
    #[must_use]
    pub(crate) fn viewport_ids(&self) -> Vec<ViewportId> {
        let mut ids: Vec<ViewportId> = self.passes.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// 当前处于延迟销毁队列中等待在飞帧退役的 3D 视口附件数量。
    /// 根据外部 Bindless 槽位查找对应 3D 视口的解析颜色图像视图句柄。
    #[must_use]
    pub(crate) fn slot_view(&self, slot: u32) -> Option<vk::ImageView> {
        self.passes
            .values()
            .find(|entry| entry.slot == slot)
            .and_then(|entry| entry.attachments.as_ref().map(|att| att.resolve_view))
    }

    pub(crate) fn pending_destroys(&self) -> usize {
        self.deferred_destroys.len()
    }

    /// 枚举当前所有已注册 3D 视口只读显存元信息与延迟销毁字节数。
    #[must_use]
    pub(crate) fn viewport_infos(&self) -> (Vec<Viewport3DInfo>, u64) {
        let mut infos: Vec<Viewport3DInfo> = self
            .passes
            .iter()
            .map(|(&id, entry)| {
                let (width, height, resolve_bytes, msaa_bytes, depth_bytes) =
                    entry.attachments.as_ref().map_or((0, 0, 0, 0, 0), |att| {
                        (
                            att.width,
                            att.height,
                            att.resolve_bytes,
                            att.msaa_bytes,
                            att.depth_bytes,
                        )
                    });
                let pending_bytes = entry
                    .pending_attachments
                    .as_ref()
                    .map_or(0, ViewportAttachments::allocation_bytes);
                let custom_vram_bytes = match &entry.kind {
                    ViewportPassKind::Custom(pass) => pass.vram_bytes(),
                    ViewportPassKind::BuiltInMesh(_) => 0,
                };
                let total_bytes = resolve_bytes
                    .saturating_add(msaa_bytes)
                    .saturating_add(depth_bytes)
                    .saturating_add(pending_bytes)
                    .saturating_add(custom_vram_bytes);
                Viewport3DInfo {
                    id,
                    bindless_slot: entry.slot,
                    debug_label: match &entry.kind {
                        ViewportPassKind::Custom(pass) => pass.debug_label().map(str::to_owned),
                        ViewportPassKind::BuiltInMesh(_) => Some("BuiltInMesh".to_string()),
                    },
                    width,
                    height,
                    sample_count: entry.desc.sample_count,
                    depth_mode: entry.desc.depth_mode,
                    resolve_bytes,
                    msaa_bytes,
                    depth_bytes,
                    custom_vram_bytes,
                    total_bytes,
                }
            })
            .collect();
        infos.sort_unstable_by_key(|info| info.id);
        let deferred = self
            .deferred_destroys
            .iter()
            .fold(0u64, |acc, att| acc.saturating_add(att.allocation_bytes()));
        (infos, deferred)
    }

    /// 当前活跃、挂起与延迟销毁队列中所有 3D 视口附件占用的显存总字节数。
    #[must_use]
    pub(crate) fn vram_bytes(&self) -> u64 {
        let active = self.passes.values().fold(0u64, |acc, entry| {
            let cur = entry
                .attachments
                .as_ref()
                .map_or(0, ViewportAttachments::allocation_bytes);
            let pending = entry
                .pending_attachments
                .as_ref()
                .map_or(0, ViewportAttachments::allocation_bytes);
            let custom = match &entry.kind {
                ViewportPassKind::Custom(pass) => pass.vram_bytes(),
                ViewportPassKind::BuiltInMesh(_) => 0,
            };
            acc.saturating_add(cur)
                .saturating_add(pending)
                .saturating_add(custom)
        });
        let deferred = self
            .deferred_destroys
            .iter()
            .fold(0u64, |acc, att| acc.saturating_add(att.allocation_bytes()));
        active
            .saturating_add(deferred)
            .saturating_add(self.mesh_vram_bytes())
    }

    /// 将指定 3D 视口的解析后离屏颜色图像回读为紧凑 RGBA8 像素数组。
    pub(crate) fn readback_rgba8(
        &self,
        gpu: &Gpu,
        id: ViewportId,
    ) -> Result<ViewportReadback, GpuError> {
        let (image, width, height) = {
            let Some(entry) = self.passes.get(&id) else {
                return Err(GpuError::InvalidArgument(format!(
                    "viewport pass {} is not registered",
                    id.raw()
                )));
            };
            let Some(att) = entry.attachments.as_ref() else {
                return Err(GpuError::InvalidArgument(format!(
                    "viewport pass {} has no allocated attachments",
                    id.raw()
                )));
            };
            if !entry.has_rendered
                || att.resolve_layout != vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
            {
                return Err(GpuError::InvalidArgument(format!(
                    "viewport pass {} has not rendered yet",
                    id.raw()
                )));
            }
            (att.resolve_image, att.width, att.height)
        };

        let stride = width.checked_mul(4).ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "viewport readback stride overflow for width {width}"
            ))
        })?;
        let byte_len = u64::from(stride)
            .checked_mul(u64::from(height))
            .ok_or_else(|| {
                GpuError::InvalidArgument(format!(
                    "viewport readback byte size overflow for {width}x{height}"
                ))
            })?;

        gpu.wait_idle();
        let staging = gpu.create_buffer(
            byte_len,
            vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::HostVisible,
            "viewport-readback-staging",
        )?;

        let device = &gpu.device;
        // SAFETY: 设备已空闲且临时宿主可见缓冲区由本次回读独占，拷贝完成后立即读取并销毁。
        let copy_result: Result<ViewportReadback, GpuError> = (|| unsafe {
            let cmd = gpu.begin_single_time()?;
            let to_src = [image_barrier(
                image,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_READ,
                false,
            )];
            device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_src),
            );
            device.cmd_copy_image_to_buffer(
                *cmd,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                staging.raw,
                &[vk::BufferImageCopy::default()
                    .buffer_offset(0)
                    .buffer_row_length(width)
                    .buffer_image_height(height)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })],
            );
            let to_shader_read = [image_barrier(
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_READ,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            )];
            device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_shader_read),
            );
            gpu.end_single_time(cmd)?;

            let len_usize = usize::try_from(byte_len).map_err(|_| {
                GpuError::InvalidArgument(format!(
                    "viewport readback size {byte_len} overflows usize"
                ))
            })?;
            let mut rgba8 = vec![0u8; len_usize];
            let Some(src_ptr) = staging.host_ptr(0) else {
                return Err(GpuError::Allocation(
                    "viewport readback staging buffer is not mapped".into(),
                ));
            };
            core::ptr::copy_nonoverlapping(src_ptr, rgba8.as_mut_ptr(), len_usize);
            Ok(ViewportReadback {
                width,
                height,
                stride,
                rgba8,
            })
        })();

        // SAFETY: 单次传输命令缓冲区已同步执行完毕，可安全释放临时暂存缓冲区。
        unsafe { gpu.destroy_buffer(&staging) };
        copy_result
    }

    /// 回收已完成全部在飞帧引用的延迟销毁 3D 视口附件。
    pub(crate) fn reclaim_deferred(&mut self, gpu: &Gpu, completed_generation: u64) {
        self.last_completed_generation = self.last_completed_generation.max(completed_generation);
        self.deferred_destroys
            .drain_ready_with(completed_generation, |attachments| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用这些视口附件。
                unsafe { attachments.destroy(gpu) };
            });
        if let Some(renderer) = self.mesh_renderer.as_mut() {
            renderer.reclaim_deferred(gpu, completed_generation);
        }
    }

    /// 在前序帧围栏退役后，将挂起的新离屏视口附件提升为活跃附件并安全绑定至 Bindless 槽位。
    pub(crate) fn promote_pending_attachments(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        frame_index: u64,
    ) -> Result<(), GpuError> {
        if self.passes.is_empty() {
            return Ok(());
        }
        let mut ids: Vec<ViewportId> = self.passes.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let Some(entry) = self.passes.get_mut(&id) else {
                continue;
            };
            let Some(new_attachments) = entry.pending_attachments.take() else {
                continue;
            };
            if let Err(error) = pipelines.bind_external_texture(
                gpu,
                entry.slot,
                new_attachments.resolve_view,
                pipelines.sampler,
            ) {
                entry.pending_attachments = Some(new_attachments);
                return Err(error);
            }
            if let Some(old_attachments) = entry.attachments.replace(new_attachments) {
                self.deferred_destroys
                    .defer(frame_index, gpu.frames_in_flight(), old_attachments);
            }
        }
        Ok(())
    }

    /// 按 [`ViewportId`] 确定性升序录制全部活跃的离屏 3D 视口自定义 Pass。
    #[expect(
        clippy::too_many_arguments,
        reason = "internal viewport manager pass recording forwarding"
    )]
    pub(crate) fn record_passes(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_index: u64,
        frame_slot: usize,
        bindless_set: vk::DescriptorSet,
        bindless_set_layout: vk::DescriptorSetLayout,
    ) {
        if self.passes.is_empty() {
            return;
        }
        let mut ids: Vec<ViewportId> = self.passes.keys().copied().collect();
        ids.sort_unstable();

        let device = &gpu.device;
        let frame = ViewportFrameInfo {
            frame_index,
            frame_slot,
            completed_generation: self.last_completed_generation,
            bindless_set,
        };

        for id in ids {
            let Some(entry) = self.passes.get_mut(&id) else {
                continue;
            };
            if entry.desired_extent.is_none() {
                continue;
            }
            let Some(att) = entry.attachments.as_mut() else {
                continue;
            };

            // 阶段 1：在宿主开启主离屏 Dynamic Rendering Pass 之前执行前置多 Pass / Compute 钩子。
            if let ViewportPassKind::Custom(pass) = &mut entry.kind {
                let pre_ctx = ViewportPrePassContext {
                    device,
                    cmd,
                    extent: (att.width, att.height),
                    color_format: VIEWPORT_COLOR_FORMAT,
                    depth_format: DEPTH_FORMAT,
                    sample_count: att.sample_count,
                    desc: &entry.desc,
                    frame,
                    resolve_image: att.resolve_image,
                    resolve_view: att.resolve_view,
                    depth_image: att.depth_image,
                    depth_view: att.depth_view,
                    khr_dynamic_rendering: &gpu.khr_dynamic_rendering,
                    khr_synchronization2: &gpu.khr_synchronization2,
                    bindless_set_layout,
                };
                pass.pre_render(&pre_ctx);
            }

            let (resolve_src_stage, resolve_src_access) =
                if att.resolve_layout == vk::ImageLayout::UNDEFINED {
                    (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
                } else {
                    (
                        vk::PipelineStageFlags2::FRAGMENT_SHADER,
                        vk::AccessFlags2::SHADER_SAMPLED_READ,
                    )
                };

            let mut pre_barriers = Vec::with_capacity(3);
            pre_barriers.push(image_barrier(
                att.resolve_image,
                att.resolve_layout,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                resolve_src_stage,
                resolve_src_access,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                false,
            ));
            if let Some((msaa_img, _, _)) = att.msaa_color {
                pre_barriers.push(image_barrier(
                    msaa_img,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::NONE,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    false,
                ));
            }
            pre_barriers.push(image_barrier(
                att.depth_image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                vk::AccessFlags2::NONE,
                vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                    | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
                true,
            ));

            let is_external_graph = matches!(&entry.kind, ViewportPassKind::Custom(_))
                && entry.desc.target_mode == RenderTargetMode::ExternalGraph;

            // SAFETY: 命令缓冲区由当前帧独占，先将宿主离屏附件转换至目标渲染布局。
            unsafe {
                device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&pre_barriers),
                );
            }

            if is_external_graph {
                if let ViewportPassKind::Custom(pass) = &mut entry.kind {
                    let (msaa_color_image, msaa_color_view) =
                        att.msaa_color.map_or((None, None), |(img, _, view)| {
                            (Some(img), Some(view))
                        });
                    let ctx = ViewportPassContext {
                        device,
                        cmd,
                        extent: (att.width, att.height),
                        color_format: VIEWPORT_COLOR_FORMAT,
                        depth_format: DEPTH_FORMAT,
                        sample_count: att.sample_count,
                        desc: &entry.desc,
                        frame,
                        resolve_image: att.resolve_image,
                        resolve_view: att.resolve_view,
                        msaa_color_image,
                        msaa_color_view,
                        depth_image: att.depth_image,
                        depth_view: att.depth_view,
                        khr_dynamic_rendering: &gpu.khr_dynamic_rendering,
                        khr_synchronization2: &gpu.khr_synchronization2,
                        bindless_set_layout,
                    };
                    pass.record_pass(&ctx);
                }

                let post_barriers = [image_barrier(
                    att.resolve_image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
                        | vk::PipelineStageFlags2::COMPUTE_SHADER
                        | vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
                        | vk::AccessFlags2::SHADER_WRITE
                        | vk::AccessFlags2::TRANSFER_WRITE,
                    vk::PipelineStageFlags2::FRAGMENT_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                    false,
                )];
                // SAFETY: 外部渲染图完成后，由宿主统一将解析图像转入片元着色器只读采样布局。
                unsafe {
                    device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
                    );
                }
            } else {
                let clear_color = vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: entry.desc.clear_color,
                    },
                };
                let color_attachment = if let Some((_, _, msaa_view)) = att.msaa_color {
                    vk::RenderingAttachmentInfo::default()
                        .image_view(msaa_view)
                        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .resolve_mode(vk::ResolveModeFlags::AVERAGE)
                        .resolve_image_view(att.resolve_view)
                        .resolve_image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::CLEAR)
                        .store_op(vk::AttachmentStoreOp::DONT_CARE)
                        .clear_value(clear_color)
                } else {
                    vk::RenderingAttachmentInfo::default()
                        .image_view(att.resolve_view)
                        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::CLEAR)
                        .store_op(vk::AttachmentStoreOp::STORE)
                        .clear_value(clear_color)
                };
                let color_attachments = [color_attachment];

                let clear_depth = vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: att.depth_mode.clear_depth(),
                        stencil: 0,
                    },
                };
                let depth_attachment = vk::RenderingAttachmentInfo::default()
                    .image_view(att.depth_view)
                    .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::DONT_CARE)
                    .clear_value(clear_depth);

                let render_area = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: att.width,
                        height: att.height,
                    },
                };
                let rendering_info = vk::RenderingInfo::default()
                    .render_area(render_area)
                    .layer_count(1)
                    .color_attachments(&color_attachments)
                    .depth_attachment(&depth_attachment);

                let viewport = vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: att.width as f32,
                    height: att.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                };

                // SAFETY: 命令缓冲区由当前帧独占，附件均处于有效生命周期且已完成布局转换。
                unsafe {
                    device.cmd_begin_rendering(cmd, &rendering_info);
                    device.cmd_set_viewport(cmd, 0, &[viewport]);
                    device.cmd_set_scissor(cmd, 0, &[render_area]);
                }

                match &mut entry.kind {
                    ViewportPassKind::Custom(pass) => {
                        let (msaa_color_image, msaa_color_view) =
                            att.msaa_color.map_or((None, None), |(img, _, view)| {
                                (Some(img), Some(view))
                            });
                        let ctx = ViewportPassContext {
                            device,
                            cmd,
                            extent: (att.width, att.height),
                            color_format: VIEWPORT_COLOR_FORMAT,
                            depth_format: DEPTH_FORMAT,
                            sample_count: att.sample_count,
                            desc: &entry.desc,
                            frame,
                            resolve_image: att.resolve_image,
                            resolve_view: att.resolve_view,
                            msaa_color_image,
                            msaa_color_view,
                            depth_image: att.depth_image,
                            depth_view: att.depth_view,
                            khr_dynamic_rendering: &gpu.khr_dynamic_rendering,
                            khr_synchronization2: &gpu.khr_synchronization2,
                            bindless_set_layout,
                        };
                        pass.record_pass(&ctx);
                    }
                    ViewportPassKind::BuiltInMesh(params) => {
                        if let Some(mesh_renderer) = self.mesh_renderer.as_mut() {
                            let _ = mesh_renderer.record_viewport(
                                gpu,
                                cmd,
                                frame_index,
                                frame_slot,
                                bindless_set,
                                id,
                                (att.width, att.height),
                                att.sample_count,
                                att.depth_mode,
                                &entry.desc,
                                params,
                            );
                        }
                    }
                }

                let post_barriers = [image_barrier(
                    att.resolve_image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::FRAGMENT_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                    false,
                )];
                // SAFETY: 结束本次动态渲染 Pass 并将解析后颜色图像转为片元着色器只读采样布局。
                unsafe {
                    device.cmd_end_rendering(cmd);
                    device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
                    );
                }
            }

            att.resolve_layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            entry.has_rendered = true;
            self.pass_dispatches = self.pass_dispatches.saturating_add(1);
        }
    }

    /// 在管线与设备销毁前，按 [`ViewportId`] 升序确定性触发全部自定义 Pass 的 `on_detach`（幂等）。
    pub(crate) fn detach_all(&mut self, gpu: &Gpu, bindless_set_layout: vk::DescriptorSetLayout) {
        if self.passes.is_empty() {
            return;
        }
        let mut ids: Vec<ViewportId> = self.passes.keys().copied().collect();
        ids.sort_unstable();
        let dev = ViewportDeviceContext::new(gpu, bindless_set_layout);
        for id in ids {
            let Some(entry) = self.passes.get_mut(&id) else {
                continue;
            };
            if entry.detached {
                continue;
            }
            if let ViewportPassKind::Custom(pass) = &mut entry.kind {
                pass.on_detach(&dev);
            }
            entry.detached = true;
        }
    }

    /// 销毁全部存活、挂起及延迟销毁队列中的 3D 视口附件。
    ///
    /// # Safety
    /// 调用方须确保设备已空闲且管线描述符集已销毁。
    pub(crate) unsafe fn destroy(
        &mut self,
        gpu: &Gpu,
        bindless_set_layout: vk::DescriptorSetLayout,
    ) {
        self.detach_all(gpu, bindless_set_layout);
        for (_, entry) in self.passes.drain() {
            if let Some(pending) = entry.pending_attachments {
                // SAFETY: 设备已空闲且管线已销毁，可直接销毁挂起的 3D 视口附件。
                unsafe { pending.destroy(gpu) };
            }
            if let Some(attachments) = entry.attachments {
                // SAFETY: 设备已空闲且管线已销毁，可直接销毁存活的 3D 视口附件。
                unsafe { attachments.destroy(gpu) };
            }
        }
        self.deferred_destroys.drain_all_with(|attachments| {
            // SAFETY: 设备已空闲且管线已销毁，可立即排空全部延迟销毁的 3D 视口附件。
            unsafe { attachments.destroy(gpu) };
        });
        if let Some(mut mesh_renderer) = self.mesh_renderer.take() {
            // SAFETY: 设备已空闲且无在飞命令缓冲区引用内置网格渲染器资源。
            unsafe { mesh_renderer.destroy(gpu) };
        }
    }
}

/// 单个 3D 视口的只读显存元信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Viewport3DInfo {
    pub id: ViewportId,
    pub bindless_slot: u32,
    pub debug_label: Option<String>,
    pub width: u32,
    pub height: u32,
    pub sample_count: ViewportMsaa,
    pub depth_mode: ViewportDepthMode,
    pub resolve_bytes: u64,
    pub msaa_bytes: u64,
    pub depth_bytes: u64,
    pub custom_vram_bytes: u64,
    pub total_bytes: u64,
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{Viewport3DManager, resolve_viewport_msaa_from_flags};
    use crate::custom_pass::{ViewportId, ViewportMsaa};

    #[test]
    fn resolve_viewport_msaa_from_flags_handles_x1_x4_and_fallback() {
        let both_4x = vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_4;
        let only_1x = vk::SampleCountFlags::TYPE_1;

        assert_eq!(
            resolve_viewport_msaa_from_flags(both_4x, both_4x, ViewportMsaa::X1),
            ViewportMsaa::X1
        );
        assert_eq!(
            resolve_viewport_msaa_from_flags(only_1x, only_1x, ViewportMsaa::X1),
            ViewportMsaa::X1
        );
        assert_eq!(
            resolve_viewport_msaa_from_flags(both_4x, both_4x, ViewportMsaa::X4),
            ViewportMsaa::X4
        );
        assert_eq!(
            resolve_viewport_msaa_from_flags(both_4x, only_1x, ViewportMsaa::X4),
            ViewportMsaa::X1
        );
        assert_eq!(
            resolve_viewport_msaa_from_flags(only_1x, both_4x, ViewportMsaa::X4),
            ViewportMsaa::X1
        );
        assert_eq!(
            resolve_viewport_msaa_from_flags(only_1x, only_1x, ViewportMsaa::X4),
            ViewportMsaa::X1
        );
    }

    #[test]
    fn viewport_3d_manager_starts_empty() {
        let mut manager = Viewport3DManager::new();
        assert!(manager.viewport_ids().is_empty());
        assert_eq!(manager.pending_destroys(), 0);
        assert_eq!(manager.take_pass_dispatches(), 0);
        assert_eq!(manager.bindless_slot(ViewportId::new(1)), None);

        let default_manager = Viewport3DManager::default();
        assert!(default_manager.viewport_ids().is_empty());
        assert_eq!(default_manager.pending_destroys(), 0);
    }
}
