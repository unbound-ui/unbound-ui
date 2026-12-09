//! 内置持久化 VBO/IBO 三维网格渲染管线。
//!
//! 基于 Vulkan 1.3 Dynamic Rendering（支持 1x/4x MSAA 与 Standard/Reverse-Z `D32_SFLOAT`），
//! 按 [`ViewportId`] 托管持久化顶点与索引缓冲（支持容量复用、按需更新与在飞帧安全延迟销毁），
//! 并支持实体三点布光、刻面着色、法线可视化、线框、实体+线框叠加、点云、
//! 解析抗锯齿 3D 地面参考网格及 AABB 包围盒线框绘制。

use std::collections::HashMap;
use std::io::Cursor;

use ash::vk;
use bytemuck::{Pod, Zeroable};

use crate::custom_pass::{ViewportDepthMode, ViewportId, ViewportMsaa, ViewportRenderPassDesc};
use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::pipeline::DEPTH_FORMAT;

/// 3D 视口离屏颜色附件格式（与 `viewport_3d.rs` 保持一致）。
const VIEWPORT_COLOR_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// 嵌入式顶点着色器 SPIR-V 字节流。
const MESH_VIEWPORT_VERT_SPV: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/spv/mesh_viewport.vert.spv"));

/// 嵌入式片元着色器 SPIR-V 字节流。
const MESH_VIEWPORT_FRAG_SPV: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/spv/mesh_viewport.frag.spv"));

/// 通用 3D 网格顶点格式（48 字节紧凑排列）。
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct MeshVertex3D {
    /// 世界/模型空间位置 `[x, y, z]`。
    pub position: [f32; 3],
    /// 顶点法线 `[nx, ny, nz]`。
    pub normal: [f32; 3],
    /// 线性 RGBA 顶点颜色 `[r, g, b, a]`。
    pub color: [f32; 4],
    /// 纹理坐标 `[u, v]`。
    pub uv: [f32; 2],
}

impl MeshVertex3D {
    /// 构造标准顶点（默认白色不透明与零 UV）。
    #[must_use]
    pub const fn new(position: [f32; 3], normal: [f32; 3]) -> Self {
        Self {
            position,
            normal,
            color: [1.0, 1.0, 1.0, 1.0],
            uv: [0.0, 0.0],
        }
    }

    /// 构造带颜色的顶点。
    #[must_use]
    pub const fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = color;
        self
    }

    /// 构造带 UV 的顶点。
    #[must_use]
    pub const fn with_uv(mut self, uv: [f32; 2]) -> Self {
        self.uv = uv;
        self
    }
}

/// 3D 网格视口着色与图元渲染模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MeshShadingMode {
    /// 实体三点布光（主光 + 补光 + 轮廓光 + 半球环境光）。
    #[default]
    SolidLit,
    /// 刻面平直着色（片元屏幕导数重建三角面法线）。
    Faceted,
    /// 世界空间法线可视化（`N * 0.5 + 0.5`）。
    Normals,
    /// 纯线框渲染（`LINE_LIST` 边索引管线）。
    Wireframe,
    /// 实体三点布光 + 线框叠加。
    SolidWithWireframe,
    /// 顶点点云渲染（`POINT_LIST`）。
    PointCloud,
}

/// 单个 3D 网格视口的渲染参数配置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshViewportParams {
    /// 网格着色模式。
    pub shading_mode: MeshShadingMode,
    /// 是否绘制解析抗锯齿 3D 地面参考网格。
    pub show_grid: bool,
    /// 是否绘制网格 AABB 包围盒线框。
    pub show_aabb: bool,
    /// 实体/点云基础倍乘颜色（RGBA）。
    pub base_color: [f32; 4],
    /// 线框颜色（RGBA）。
    pub wireframe_color: [f32; 4],
    /// AABB 包围盒线框颜色（RGBA）。
    pub aabb_color: [f32; 4],
    /// 地面参考网格半边长（世界单位）。
    pub grid_extent: f32,
}

impl Default for MeshViewportParams {
    fn default() -> Self {
        Self {
            shading_mode: MeshShadingMode::SolidLit,
            show_grid: true,
            show_aabb: false,
            base_color: [1.0, 1.0, 1.0, 1.0],
            wireframe_color: [0.10, 0.85, 0.95, 1.0],
            aabb_color: [1.0, 0.72, 0.18, 1.0],
            grid_extent: 20.0,
        }
    }
}

impl MeshViewportParams {
    /// 设置着色模式。
    #[must_use]
    pub const fn with_shading_mode(mut self, mode: MeshShadingMode) -> Self {
        self.shading_mode = mode;
        self
    }

    /// 设置是否显示地面参考网格。
    #[must_use]
    pub const fn with_grid(mut self, show_grid: bool) -> Self {
        self.show_grid = show_grid;
        self
    }

    /// 设置是否显示 AABB 包围盒线框。
    #[must_use]
    pub const fn with_aabb(mut self, show_aabb: bool) -> Self {
        self.show_aabb = show_aabb;
        self
    }

    /// 设置线框颜色。
    #[must_use]
    pub const fn with_wireframe_color(mut self, color: [f32; 4]) -> Self {
        self.wireframe_color = color;
        self
    }
}

/// 128 字节 Push Constant 布局，与 `mesh_viewport.{vert,frag}` 严格对齐。
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct MeshPushConstants {
    view_proj: [[f32; 4]; 4],
    color: [f32; 4],
    aabb_min_mode: [f32; 4],
    aabb_max_param: [f32; 4],
    eye_pos: [f32; 4],
}

/// 管线变体键：按实际采样数、深度约定与拓扑类别惰性缓存。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MeshPipelineKey {
    samples: ViewportMsaa,
    depth_mode: ViewportDepthMode,
    kind: MeshPipelineKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum MeshPipelineKind {
    Triangle,
    Line,
    Point,
    Grid,
}

/// 单个 [`ViewportId`] 持有的持久化 GPU VBO/IBO 槽位。
#[derive(Debug)]
struct MeshGpuSlot {
    vbo: Option<Buffer>,
    vbo_capacity_bytes: u64,
    vertex_count: u32,
    ibo: Option<Buffer>,
    ibo_capacity_bytes: u64,
    index_count: u32,
    edge_ibo: Option<Buffer>,
    edge_ibo_capacity_bytes: u64,
    edge_index_count: u32,
    aabb_min: [f32; 3],
    aabb_max: [f32; 3],
    last_rendered_frame: Option<u64>,
}

impl Default for MeshGpuSlot {
    fn default() -> Self {
        Self {
            vbo: None,
            vbo_capacity_bytes: 0,
            vertex_count: 0,
            ibo: None,
            ibo_capacity_bytes: 0,
            index_count: 0,
            edge_ibo: None,
            edge_ibo_capacity_bytes: 0,
            edge_index_count: 0,
            aabb_min: [0.0; 3],
            aabb_max: [0.0; 3],
            last_rendered_frame: None,
        }
    }
}

impl MeshGpuSlot {
    fn allocation_bytes(&self) -> u64 {
        self.vbo
            .as_ref()
            .map_or(0, |_| self.vbo_capacity_bytes)
            .saturating_add(self.ibo.as_ref().map_or(0, |_| self.ibo_capacity_bytes))
            .saturating_add(
                self.edge_ibo
                    .as_ref()
                    .map_or(0, |_| self.edge_ibo_capacity_bytes),
            )
    }
}

/// 计算顶点数组的轴对齐包围盒（空数组或全非有限值回退为原点零盒）。
#[must_use]
pub fn compute_mesh_aabb(vertices: &[MeshVertex3D]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut any_valid = false;
    for v in vertices {
        if v.position.iter().all(|c| c.is_finite()) {
            any_valid = true;
            for i in 0..3 {
                min[i] = min[i].min(v.position[i]);
                max[i] = max[i].max(v.position[i]);
            }
        }
    }
    if any_valid {
        (min, max)
    } else {
        ([0.0; 3], [0.0; 3])
    }
}

/// 从三角面索引（或隐式顺序顶点）生成 `LINE_LIST` 边线索引数组。
#[must_use]
pub fn build_wireframe_edge_indices(vertex_count: usize, indices: Option<&[u32]>) -> Vec<u32> {
    match indices {
        Some(idx) => {
            let tri_count = idx.len() / 3;
            let mut edges = Vec::with_capacity(tri_count * 6);
            for tri in idx.chunks_exact(3) {
                edges.extend_from_slice(&[tri[0], tri[1], tri[1], tri[2], tri[2], tri[0]]);
            }
            edges
        }
        None => {
            let tri_count = vertex_count / 3;
            let mut edges = Vec::with_capacity(tri_count * 6);
            for t in 0..tri_count {
                let base = (t * 3) as u32;
                edges.extend_from_slice(&[base, base + 1, base + 1, base + 2, base + 2, base]);
            }
            edges
        }
    }
}

/// 持久化缓冲区上传上下文（收敛帧代数与延迟销毁队列，避免过多函数参数）。
struct BufferUploadContext<'a> {
    gpu: &'a Gpu,
    last_rendered_frame: Option<u64>,
    frame_index: u64,
    completed_generation: u64,
    deferred: &'a mut DeferredDestroyQueue<Buffer>,
}

/// 将任意字节切片上传至持久化缓冲区：当现有容量充足且无在飞帧引用时原地复用，否则重分配并延迟销毁旧缓冲。
fn upload_or_reuse_buffer(
    ctx: &mut BufferUploadContext<'_>,
    slot_buf: &mut Option<Buffer>,
    slot_capacity: &mut u64,
    usage: vk::BufferUsageFlags,
    label: &str,
    bytes: &[u8],
) -> Result<(), GpuError> {
    if bytes.is_empty() {
        return Ok(());
    }
    let required = bytes.len() as u64;
    let in_flight_safe = ctx.last_rendered_frame.is_none_or(|f| {
        f.saturating_add(u64::from(ctx.gpu.frames_in_flight())) <= ctx.completed_generation
    });

    if in_flight_safe && *slot_capacity >= required {
        if let Some(buf) = slot_buf.as_ref() {
            if let Some(ptr) = buf.host_ptr(0) {
                // SAFETY: `buf` 具备足够容量且已通过上述代数检查确认无在飞帧读取。
                unsafe {
                    core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                }
                return Ok(());
            }
        }
    }

    let alloc_bytes = required.max(*slot_capacity).next_power_of_two().max(256);
    let new_buf = ctx
        .gpu
        .create_buffer(alloc_bytes, usage, MemoryKind::HostVisible, label)?;
    let Some(ptr) = new_buf.host_ptr(0) else {
        // SAFETY: 新建缓冲区未映射到主机地址空间，立即销毁以防泄漏。
        unsafe { ctx.gpu.destroy_buffer(&new_buf) };
        return Err(GpuError::Allocation(format!(
            "{label}: host-visible buffer is not mapped"
        )));
    };
    // SAFETY: `alloc_bytes >= bytes.len()`，新建缓冲区尚未暴露给任何命令缓冲区。
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    }

    if let Some(old_buf) = slot_buf.replace(new_buf) {
        ctx.deferred
            .defer(ctx.frame_index, ctx.gpu.frames_in_flight(), old_buf);
    }
    *slot_capacity = alloc_bytes;
    Ok(())
}

/// 内置 3D 网格视口渲染器：管理 Vulkan 管线缓存与按 `ViewportId` 隔离的持久化 VBO/IBO 槽位。
pub(crate) struct MeshViewportRenderer {
    pipeline_layout: vk::PipelineLayout,
    vert_module: vk::ShaderModule,
    frag_module: vk::ShaderModule,
    pipelines: HashMap<MeshPipelineKey, vk::Pipeline>,
    dummy_vbo: Buffer,
    slots: HashMap<ViewportId, MeshGpuSlot>,
    deferred_buffers: DeferredDestroyQueue<Buffer>,
}

impl core::fmt::Debug for MeshViewportRenderer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MeshViewportRenderer")
            .field("pipelines_cached", &self.pipelines.len())
            .field("slots", &self.slots.len())
            .field("deferred_buffers", &self.deferred_buffers.len())
            .finish_non_exhaustive()
    }
}

impl MeshViewportRenderer {
    /// 初始化管线布局、着色器模块与程序化绘制共用的占位顶点缓冲。
    pub(crate) fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let device = &gpu.device;
        let vert_words = {
            let mut cursor = Cursor::new(MESH_VIEWPORT_VERT_SPV);
            ash::util::read_spv(&mut cursor).map_err(|_| {
                GpuError::InvalidArgument("malformed mesh_viewport.vert SPIR-V".into())
            })?
        };
        let frag_words = {
            let mut cursor = Cursor::new(MESH_VIEWPORT_FRAG_SPV);
            ash::util::read_spv(&mut cursor).map_err(|_| {
                GpuError::InvalidArgument("malformed mesh_viewport.frag SPIR-V".into())
            })?
        };

        // SAFETY: 着色器字数组已通过 SPIR-V 解码验证，失败路径显式清理已创建句柄。
        unsafe {
            let vert_module = device
                .create_shader_module(
                    &vk::ShaderModuleCreateInfo::default().code(&vert_words),
                    None,
                )
                .map_err(GpuError::from)?;
            let frag_module = match device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(&frag_words),
                None,
            ) {
                Ok(m) => m,
                Err(err) => {
                    device.destroy_shader_module(vert_module, None);
                    return Err(GpuError::from(err));
                }
            };

            let push_ranges = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
                .offset(0)
                .size(core::mem::size_of::<MeshPushConstants>() as u32)];
            let pipeline_layout = match device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&push_ranges),
                None,
            ) {
                Ok(layout) => layout,
                Err(err) => {
                    device.destroy_shader_module(frag_module, None);
                    device.destroy_shader_module(vert_module, None);
                    return Err(GpuError::from(err));
                }
            };

            let dummy_bytes = (24 * core::mem::size_of::<MeshVertex3D>()) as u64;
            let dummy_vbo = match gpu.create_buffer(
                dummy_bytes,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryKind::HostVisible,
                "mesh-viewport-dummy-vbo",
            ) {
                Ok(buf) => {
                    if let Some(ptr) = buf.host_ptr(0) {
                        core::ptr::write_bytes(ptr, 0, dummy_bytes as usize);
                    }
                    buf
                }
                Err(err) => {
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_shader_module(frag_module, None);
                    device.destroy_shader_module(vert_module, None);
                    return Err(err);
                }
            };

            Ok(Self {
                pipeline_layout,
                vert_module,
                frag_module,
                pipelines: HashMap::new(),
                dummy_vbo,
                slots: HashMap::new(),
                deferred_buffers: DeferredDestroyQueue::new(),
            })
        }
    }

    /// 获取或惰性创建指定采样数、深度模式与拓扑类别的 Dynamic Rendering 图形管线。
    fn get_or_create_pipeline(
        &mut self,
        gpu: &Gpu,
        key: MeshPipelineKey,
    ) -> Result<vk::Pipeline, GpuError> {
        if let Some(&pipeline) = self.pipelines.get(&key) {
            return Ok(pipeline);
        }

        let entry_name = c"main";
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(self.vert_module)
                .name(entry_name),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(self.frag_module)
                .name(entry_name),
        ];

        let binding_descs = [vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(core::mem::size_of::<MeshVertex3D>() as u32)
            .input_rate(vk::VertexInputRate::VERTEX)];
        let attr_descs = [
            vk::VertexInputAttributeDescription::default()
                .location(0)
                .binding(0)
                .format(vk::Format::R32G32B32_SFLOAT)
                .offset(0),
            vk::VertexInputAttributeDescription::default()
                .location(1)
                .binding(0)
                .format(vk::Format::R32G32B32_SFLOAT)
                .offset(12),
            vk::VertexInputAttributeDescription::default()
                .location(2)
                .binding(0)
                .format(vk::Format::R32G32B32A32_SFLOAT)
                .offset(24),
            vk::VertexInputAttributeDescription::default()
                .location(3)
                .binding(0)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(40),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&binding_descs)
            .vertex_attribute_descriptions(&attr_descs);

        let topology = match key.kind {
            MeshPipelineKind::Triangle | MeshPipelineKind::Grid => {
                vk::PrimitiveTopology::TRIANGLE_LIST
            }
            MeshPipelineKind::Line => vk::PrimitiveTopology::LINE_LIST,
            MeshPipelineKind::Point => vk::PrimitiveTopology::POINT_LIST,
        };
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology);

        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);

        let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);

        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(key.samples.vk_sample_count());

        let depth_compare = match key.depth_mode {
            ViewportDepthMode::Standard => vk::CompareOp::LESS_OR_EQUAL,
            ViewportDepthMode::ReverseZ => vk::CompareOp::GREATER_OR_EQUAL,
        };
        let depth_write = !matches!(key.kind, MeshPipelineKind::Grid);
        let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(true)
            .depth_write_enable(depth_write)
            .depth_compare_op(depth_compare);

        let blend_enable = matches!(key.kind, MeshPipelineKind::Line | MeshPipelineKind::Grid);
        let color_blend_attachments = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(blend_enable)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let color_blend =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&color_blend_attachments);

        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic_state =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

        let color_formats = [VIEWPORT_COLOR_FORMAT];
        let mut rendering_info = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&color_formats)
            .depth_attachment_format(DEPTH_FORMAT);

        let create_info = vk::GraphicsPipelineCreateInfo::default()
            .push_next(&mut rendering_info)
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport_state)
            .rasterization_state(&rasterization)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth_stencil)
            .color_blend_state(&color_blend)
            .dynamic_state(&dynamic_state)
            .layout(self.pipeline_layout);

        // SAFETY: 所有着色器模块、管线布局与动态渲染附件格式均有效。
        let pipelines = unsafe {
            gpu.device
                .create_graphics_pipelines(vk::PipelineCache::null(), &[create_info], None)
                .map_err(|(_, err)| GpuError::from(err))?
        };
        let pipeline = pipelines[0];
        self.pipelines.insert(key, pipeline);
        Ok(pipeline)
    }

    /// 上传或更新指定视口的持久化 VBO/IBO 数据（支持容量复用与边线索引自动构建）。
    pub(crate) fn upload_mesh(
        &mut self,
        gpu: &Gpu,
        frame_index: u64,
        completed_generation: u64,
        id: ViewportId,
        vertices: &[MeshVertex3D],
        indices: Option<&[u32]>,
    ) -> Result<(), GpuError> {
        let slot = self.slots.entry(id).or_default();
        let (aabb_min, aabb_max) = compute_mesh_aabb(vertices);
        slot.aabb_min = aabb_min;
        slot.aabb_max = aabb_max;

        let mut upload_ctx = BufferUploadContext {
            gpu,
            last_rendered_frame: slot.last_rendered_frame,
            frame_index,
            completed_generation,
            deferred: &mut self.deferred_buffers,
        };

        let vertex_bytes: &[u8] = bytemuck::cast_slice(vertices);
        upload_or_reuse_buffer(
            &mut upload_ctx,
            &mut slot.vbo,
            &mut slot.vbo_capacity_bytes,
            vk::BufferUsageFlags::VERTEX_BUFFER,
            "mesh-viewport-vbo",
            vertex_bytes,
        )?;
        slot.vertex_count = u32::try_from(vertices.len()).unwrap_or(u32::MAX);

        if let Some(idx) = indices {
            let idx_bytes: &[u8] = bytemuck::cast_slice(idx);
            upload_or_reuse_buffer(
                &mut upload_ctx,
                &mut slot.ibo,
                &mut slot.ibo_capacity_bytes,
                vk::BufferUsageFlags::INDEX_BUFFER,
                "mesh-viewport-ibo",
                idx_bytes,
            )?;
            slot.index_count = u32::try_from(idx.len()).unwrap_or(u32::MAX);
        } else {
            slot.index_count = 0;
        }

        let edge_indices = build_wireframe_edge_indices(vertices.len(), indices);
        if edge_indices.is_empty() {
            slot.edge_index_count = 0;
        } else {
            let edge_bytes: &[u8] = bytemuck::cast_slice(&edge_indices);
            upload_or_reuse_buffer(
                &mut upload_ctx,
                &mut slot.edge_ibo,
                &mut slot.edge_ibo_capacity_bytes,
                vk::BufferUsageFlags::INDEX_BUFFER,
                "mesh-viewport-edge-ibo",
                edge_bytes,
            )?;
            slot.edge_index_count = u32::try_from(edge_indices.len()).unwrap_or(u32::MAX);
        }

        Ok(())
    }

    /// 清空指定视口的网格数据（将底层缓冲推入延迟销毁队列）。
    pub(crate) fn remove_slot(&mut self, gpu: &Gpu, frame_index: u64, id: ViewportId) {
        if let Some(slot) = self.slots.remove(&id) {
            if let Some(vbo) = slot.vbo {
                self.deferred_buffers
                    .defer(frame_index, gpu.frames_in_flight(), vbo);
            }
            if let Some(ibo) = slot.ibo {
                self.deferred_buffers
                    .defer(frame_index, gpu.frames_in_flight(), ibo);
            }
            if let Some(edge_ibo) = slot.edge_ibo {
                self.deferred_buffers
                    .defer(frame_index, gpu.frames_in_flight(), edge_ibo);
            }
        }
    }

    /// 回收已完成全部在飞帧引用的延迟销毁缓冲区。
    pub(crate) fn reclaim_deferred(&mut self, gpu: &Gpu, completed_generation: u64) {
        self.deferred_buffers
            .drain_ready_with(completed_generation, |buf| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用该缓冲区。
                unsafe { gpu.destroy_buffer(&buf) };
            });
    }

    /// 返回全部持久化网格槽位占用的显存字节数。
    #[must_use]
    pub(crate) fn vram_bytes(&self) -> u64 {
        self.slots
            .values()
            .fold(0u64, |acc, s| acc.saturating_add(s.allocation_bytes()))
    }

    /// 在已开启的离屏 Dynamic Rendering Pass 内录制单个 3D 网格视口的全部绘制命令。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_viewport(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_index: u64,
        id: ViewportId,
        extent: (u32, u32),
        samples: ViewportMsaa,
        depth_mode: ViewportDepthMode,
        desc: &ViewportRenderPassDesc,
        params: &MeshViewportParams,
    ) -> Result<(), GpuError> {
        let aspect = (extent.0 as f32) / (extent.1.max(1) as f32);
        let view_proj = desc.camera.view_projection_matrix(aspect, depth_mode);
        let eye = desc.camera.eye_position();
        let eye_pos = [eye[0], eye[1], eye[2], 0.0];

        let slot_snapshot = self.slots.get(&id).map(|s| {
            (
                s.vbo.as_ref().map(|b| b.raw),
                s.vertex_count,
                s.ibo.as_ref().map(|b| b.raw),
                s.index_count,
                s.edge_ibo.as_ref().map(|b| b.raw),
                s.edge_index_count,
                s.aabb_min,
                s.aabb_max,
            )
        });

        let device = &gpu.device;

        // 1. 绘制主网格（实体/刻面/法线/线框/点云）。
        if let Some((
            Some(vbo_raw),
            vertex_count,
            ibo_raw,
            index_count,
            edge_ibo_raw,
            edge_index_count,
            aabb_min,
            aabb_max,
        )) = slot_snapshot
        {
            if vertex_count > 0 {
                let draw_solid = matches!(
                    params.shading_mode,
                    MeshShadingMode::SolidLit
                        | MeshShadingMode::Faceted
                        | MeshShadingMode::Normals
                        | MeshShadingMode::SolidWithWireframe
                );
                let draw_wire = matches!(
                    params.shading_mode,
                    MeshShadingMode::Wireframe | MeshShadingMode::SolidWithWireframe
                ) || (params.shading_mode == MeshShadingMode::SolidLit
                    && desc.wireframe_overlay);

                if draw_solid {
                    let tri_pipe = self.get_or_create_pipeline(
                        gpu,
                        MeshPipelineKey {
                            samples,
                            depth_mode,
                            kind: MeshPipelineKind::Triangle,
                        },
                    )?;
                    let mode_id = match params.shading_mode {
                        MeshShadingMode::Faceted => 1.0_f32,
                        MeshShadingMode::Normals => 2.0_f32,
                        _ => 0.0_f32,
                    };
                    let pc = MeshPushConstants {
                        view_proj,
                        color: params.base_color,
                        aabb_min_mode: [aabb_min[0], aabb_min[1], aabb_min[2], mode_id],
                        aabb_max_param: [aabb_max[0], aabb_max[1], aabb_max[2], 0.0],
                        eye_pos,
                    };
                    // SAFETY: 命令缓冲区处于 Dynamic Rendering Pass 内，VBO/IBO 与管线均有效。
                    unsafe {
                        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, tri_pipe);
                        device.cmd_push_constants(
                            cmd,
                            self.pipeline_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&pc),
                        );
                        device.cmd_bind_vertex_buffers(cmd, 0, &[vbo_raw], &[0]);
                        if let Some(ibo) = ibo_raw.filter(|_| index_count > 0) {
                            device.cmd_bind_index_buffer(cmd, ibo, 0, vk::IndexType::UINT32);
                            device.cmd_draw_indexed(cmd, index_count, 1, 0, 0, 0);
                        } else {
                            device.cmd_draw(cmd, vertex_count, 1, 0, 0);
                        }
                    }
                }

                if draw_wire && edge_index_count > 0 {
                    if let Some(edge_ibo) = edge_ibo_raw {
                        let line_pipe = self.get_or_create_pipeline(
                            gpu,
                            MeshPipelineKey {
                                samples,
                                depth_mode,
                                kind: MeshPipelineKind::Line,
                            },
                        )?;
                        let pc = MeshPushConstants {
                            view_proj,
                            color: params.wireframe_color,
                            aabb_min_mode: [aabb_min[0], aabb_min[1], aabb_min[2], 3.0],
                            aabb_max_param: [aabb_max[0], aabb_max[1], aabb_max[2], 0.0],
                            eye_pos,
                        };
                        // SAFETY: 命令缓冲区处于 Dynamic Rendering Pass 内，边索引缓冲与线段管线有效。
                        unsafe {
                            device.cmd_bind_pipeline(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                line_pipe,
                            );
                            device.cmd_push_constants(
                                cmd,
                                self.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&pc),
                            );
                            device.cmd_bind_vertex_buffers(cmd, 0, &[vbo_raw], &[0]);
                            device.cmd_bind_index_buffer(cmd, edge_ibo, 0, vk::IndexType::UINT32);
                            device.cmd_draw_indexed(cmd, edge_index_count, 1, 0, 0, 0);
                        }
                    }
                }

                if params.shading_mode == MeshShadingMode::PointCloud {
                    let point_pipe = self.get_or_create_pipeline(
                        gpu,
                        MeshPipelineKey {
                            samples,
                            depth_mode,
                            kind: MeshPipelineKind::Point,
                        },
                    )?;
                    let pc = MeshPushConstants {
                        view_proj,
                        color: params.base_color,
                        aabb_min_mode: [aabb_min[0], aabb_min[1], aabb_min[2], 4.0],
                        aabb_max_param: [aabb_max[0], aabb_max[1], aabb_max[2], 1.0],
                        eye_pos,
                    };
                    // SAFETY: 命令缓冲区处于 Dynamic Rendering Pass 内，点云管线与 VBO 有效。
                    unsafe {
                        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, point_pipe);
                        device.cmd_push_constants(
                            cmd,
                            self.pipeline_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&pc),
                        );
                        device.cmd_bind_vertex_buffers(cmd, 0, &[vbo_raw], &[0]);
                        device.cmd_draw(cmd, vertex_count, 1, 0, 0);
                    }
                }

                if params.show_aabb {
                    let line_pipe = self.get_or_create_pipeline(
                        gpu,
                        MeshPipelineKey {
                            samples,
                            depth_mode,
                            kind: MeshPipelineKind::Line,
                        },
                    )?;
                    let pc = MeshPushConstants {
                        view_proj,
                        color: params.aabb_color,
                        aabb_min_mode: [aabb_min[0], aabb_min[1], aabb_min[2], 6.0],
                        aabb_max_param: [aabb_max[0], aabb_max[1], aabb_max[2], 0.0],
                        eye_pos,
                    };
                    // SAFETY: `dummy_vbo` 至少包含 24 个零化顶点，供程序化 AABB 线框绘制使用。
                    unsafe {
                        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, line_pipe);
                        device.cmd_push_constants(
                            cmd,
                            self.pipeline_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&pc),
                        );
                        device.cmd_bind_vertex_buffers(cmd, 0, &[self.dummy_vbo.raw], &[0]);
                        device.cmd_draw(cmd, 24, 1, 0, 0);
                    }
                }
            }

            if let Some(slot) = self.slots.get_mut(&id) {
                slot.last_rendered_frame = Some(frame_index);
            }
        }

        // 2. 绘制解析抗锯齿 3D 地面参考网格（在透明混合 Pass 阶段绘制以获得正确深度遮挡）。
        if params.show_grid || desc.show_grid {
            let grid_pipe = self.get_or_create_pipeline(
                gpu,
                MeshPipelineKey {
                    samples,
                    depth_mode,
                    kind: MeshPipelineKind::Grid,
                },
            )?;
            let extent_val = if params.grid_extent.is_finite() && params.grid_extent > 1.0 {
                params.grid_extent
            } else {
                20.0
            };
            let pc = MeshPushConstants {
                view_proj,
                color: [1.0; 4],
                aabb_min_mode: [0.0, 0.0, 0.0, 5.0],
                aabb_max_param: [0.0, 0.0, 0.0, extent_val],
                eye_pos,
            };
            // SAFETY: `dummy_vbo` 包含至少 6 个顶点，供程序化地面网格四边形绘制使用。
            unsafe {
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, grid_pipe);
                device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&pc),
                );
                device.cmd_bind_vertex_buffers(cmd, 0, &[self.dummy_vbo.raw], &[0]);
                device.cmd_draw(cmd, 6, 1, 0, 0);
            }
        }

        Ok(())
    }

    /// 销毁全部槽位缓冲、延迟销毁队列、缓存管线与着色器模块。
    ///
    /// # Safety
    /// 调用方须确保设备已空闲且无在飞命令缓冲区引用这些资源。
    pub(crate) unsafe fn destroy(&mut self, gpu: &Gpu) {
        let device = &gpu.device;
        for (_, slot) in self.slots.drain() {
            if let Some(vbo) = slot.vbo {
                // SAFETY: 设备已空闲。
                unsafe { gpu.destroy_buffer(&vbo) };
            }
            if let Some(ibo) = slot.ibo {
                // SAFETY: 设备已空闲。
                unsafe { gpu.destroy_buffer(&ibo) };
            }
            if let Some(edge_ibo) = slot.edge_ibo {
                // SAFETY: 设备已空闲。
                unsafe { gpu.destroy_buffer(&edge_ibo) };
            }
        }
        self.deferred_buffers.drain_all_with(|buf| {
            // SAFETY: 设备已空闲。
            unsafe { gpu.destroy_buffer(&buf) };
        });
        // SAFETY: 设备已空闲，销毁占位 VBO、管线、管线布局与着色器模块。
        unsafe {
            gpu.destroy_buffer(&self.dummy_vbo);
            for (_, pipe) in self.pipelines.drain() {
                device.destroy_pipeline(pipe, None);
            }
            device.destroy_pipeline_layout(self.pipeline_layout, None);
            device.destroy_shader_module(self.frag_module, None);
            device.destroy_shader_module(self.vert_module, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_vertex_layout_is_48_bytes() {
        assert_eq!(core::mem::size_of::<MeshVertex3D>(), 48);
        assert_eq!(core::mem::size_of::<MeshPushConstants>(), 128);
    }

    #[test]
    fn compute_mesh_aabb_and_wireframe_edges_handle_triangles_and_empty() {
        assert_eq!(compute_mesh_aabb(&[]), ([0.0; 3], [0.0; 3]));

        let verts = [
            MeshVertex3D::new([-1.0, 0.0, 2.0], [0.0, 1.0, 0.0]),
            MeshVertex3D::new([3.0, -2.0, 0.0], [0.0, 1.0, 0.0]),
            MeshVertex3D::new([0.0, 4.0, -1.5], [0.0, 1.0, 0.0]),
        ];
        assert_eq!(
            compute_mesh_aabb(&verts),
            ([-1.0, -2.0, -1.5], [3.0, 4.0, 2.0])
        );

        let edges_indexed = build_wireframe_edge_indices(3, Some(&[0, 1, 2]));
        assert_eq!(edges_indexed, vec![0, 1, 1, 2, 2, 0]);

        let edges_unindexed = build_wireframe_edge_indices(3, None);
        assert_eq!(edges_unindexed, vec![0, 1, 1, 2, 2, 0]);
    }
}
