//! Built-in persistent VBO/IBO 3D mesh viewport rendering pipeline.
//!
//! Built on Vulkan 1.3 Dynamic Rendering (1x/4x MSAA and Standard/Reverse-Z `D32_SFLOAT`),
//! managing per-[`ViewportId`] persistent vertex and index buffers with capacity reuse and
//! in-flight-safe deferred destruction. Supports lightweight GGX direct lighting + hemisphere
//! ambient, faceted shading, normal visualization, wireframe with configurable opacity,
//! point clouds, single-slot Bindless `Albedo` / `MatCap` surface textures, fullscreen
//! vertical gradient backgrounds, adaptive 10x ground grids (`YUp` / `ZUp`), and AABB bounds.

use std::collections::HashMap;
use std::io::Cursor;

use ash::vk;
use bytemuck::{Pod, Zeroable};

use crate::custom_pass::{
    ViewportDepthMode, ViewportId, ViewportMsaa, ViewportRenderPassDesc, ViewportUpAxis,
};
use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::pipeline::{DEPTH_FORMAT, MAX_RGBA_BINDLESS_SLOTS};

/// Offscreen 3D viewport color attachment format (matches `viewport_3d.rs`).
const VIEWPORT_COLOR_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// Maximum per-frame dynamic UBO draw slots (supports dozens of viewports per frame).
const UBO_SLOTS_PER_FRAME: usize = 512;

/// Embedded vertex shader SPIR-V bytecode.
const MESH_VIEWPORT_VERT_SPV: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/spv/mesh_viewport.vert.spv"));

/// Embedded fragment shader SPIR-V bytecode.
const MESH_VIEWPORT_FRAG_SPV: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/spv/mesh_viewport.frag.spv"));

/// 返回网格视口内嵌的顶点与片元 SPIR-V 字节流，供编译期管线缓存指纹聚合使用。
#[must_use]
pub(crate) const fn mesh_viewport_spirv_blobs() -> [&'static [u8]; 2] {
    [MESH_VIEWPORT_VERT_SPV, MESH_VIEWPORT_FRAG_SPV]
}

/// Standard 3D mesh vertex format (48 bytes tightly packed).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct MeshVertex3D {
    /// World or model space position `[x, y, z]`.
    pub position: [f32; 3],
    /// Surface normal `[nx, ny, nz]`.
    pub normal: [f32; 3],
    /// Linear RGBA vertex color `[r, g, b, a]`.
    pub color: [f32; 4],
    /// Texture coordinates `[u, v]`.
    pub uv: [f32; 2],
}

impl MeshVertex3D {
    /// Constructs a vertex with opaque white color and zero UVs.
    #[must_use]
    pub const fn new(position: [f32; 3], normal: [f32; 3]) -> Self {
        Self {
            position,
            normal,
            color: [1.0, 1.0, 1.0, 1.0],
            uv: [0.0, 0.0],
        }
    }

    /// Sets the vertex RGBA color.
    #[must_use]
    pub const fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = color;
        self
    }

    /// Sets the vertex texture coordinates.
    #[must_use]
    pub const fn with_uv(mut self, uv: [f32; 2]) -> Self {
        self.uv = uv;
        self
    }
}

/// Shading and primitive topology mode for a 3D mesh viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MeshShadingMode {
    /// Solid GGX direct lighting with hemisphere ambient.
    #[default]
    SolidLit,
    /// Flat faceted shading using screen-space derivative face normals.
    Faceted,
    /// World-space normal visualization (`N * 0.5 + 0.5`).
    Normals,
    /// Pure wireframe rendering (`LINE_LIST` edge index pipeline).
    Wireframe,
    /// Solid GGX lighting with wireframe overlay.
    SolidWithWireframe,
    /// Vertex point cloud rendering (`POINT_LIST`).
    PointCloud,
}

/// Single-slot external texture binding for lightweight mesh surface shading.
///
/// Reuses `unbound-gpu`'s Bindless RGBA external texture slots without introducing
/// a multi-texture PBR material pipeline (per ADR-0088).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MeshSurfaceTextureSlot {
    /// No external texture bound; uses vertex color multiplied by `base_color`.
    #[default]
    None,
    /// Samples the Bindless RGBA slot at vertex `uv` as surface albedo.
    Albedo(u32),
    /// Samples the Bindless RGBA slot as a view-space normal MatCap sphere map.
    MatCap(u32),
}

/// 子网格片元透明裁剪与混合模式（默认 `Opaque`）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum MeshAlphaMode {
    /// 完全不透明：写入深度并关闭颜色混合。
    #[default]
    Opaque,
    /// Alpha 裁剪：当片元 `alpha < cutoff` 时丢弃，写入深度并关闭颜色混合。
    Mask {
        /// 裁剪阈值，通常位于 `[0.0, 1.0]`。
        cutoff: f32,
    },
    /// 半透明混合：关闭深度写入、启用标准源 Alpha 混合，并排在不透明/裁剪子网格之后绘制。
    Blend,
}

/// 网格多材质子切片描述符（对应单次 `cmd_draw_indexed` 调用）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshSubmesh {
    /// 起始索引偏移（`first_index`）。
    pub index_offset: u32,
    /// 本子网格绘制的索引数量（`index_count`）。
    pub index_count: u32,
    /// 表面基础色乘子（线性 RGBA）。
    pub base_color: [f32; 4],
    /// GGX 粗糙度（`[0.04, 1.0]`）。
    pub roughness: f32,
    /// GGX 金属度（`[0.0, 1.0]`）。
    pub metallic: f32,
    /// 单槽 Bindless 表面纹理（`None` / `Albedo(slot)` / `MatCap(slot)`）。
    pub surface_texture: MeshSurfaceTextureSlot,
    /// Alpha 裁剪或混合模式（默认 `Opaque`）。
    pub alpha_mode: MeshAlphaMode,
    /// 是否双面渲染（`false` 时启用背面剔除）。
    pub double_sided: bool,
}

impl Default for MeshSubmesh {
    fn default() -> Self {
        Self {
            index_offset: 0,
            index_count: 0,
            base_color: [1.0, 1.0, 1.0, 1.0],
            roughness: 0.45,
            metallic: 0.0,
            surface_texture: MeshSurfaceTextureSlot::None,
            alpha_mode: MeshAlphaMode::Opaque,
            double_sided: true,
        }
    }
}

impl MeshSubmesh {
    /// 创建指定索引区间且使用默认材质参数的子网格描述符。
    #[must_use]
    pub const fn new(index_offset: u32, index_count: u32) -> Self {
        Self {
            index_offset,
            index_count,
            base_color: [1.0, 1.0, 1.0, 1.0],
            roughness: 0.45,
            metallic: 0.0,
            surface_texture: MeshSurfaceTextureSlot::None,
            alpha_mode: MeshAlphaMode::Opaque,
            double_sided: true,
        }
    }

    /// 设置基础色乘子（线性 RGBA）。
    #[must_use]
    pub const fn with_base_color(mut self, base_color: [f32; 4]) -> Self {
        self.base_color = base_color;
        self
    }

    /// 设置 GGX 粗糙度。
    #[must_use]
    pub const fn with_roughness(mut self, roughness: f32) -> Self {
        self.roughness = roughness;
        self
    }

    /// 设置 GGX 金属度。
    #[must_use]
    pub const fn with_metallic(mut self, metallic: f32) -> Self {
        self.metallic = metallic;
        self
    }

    /// 设置单槽 Bindless 表面纹理。
    #[must_use]
    pub const fn with_surface_texture(mut self, surface_texture: MeshSurfaceTextureSlot) -> Self {
        self.surface_texture = surface_texture;
        self
    }

    /// 设置 Alpha 裁剪或混合模式。
    #[must_use]
    pub const fn with_alpha_mode(mut self, alpha_mode: MeshAlphaMode) -> Self {
        self.alpha_mode = alpha_mode;
        self
    }

    /// 设置是否双面渲染（`false` 为背面剔除）。
    #[must_use]
    pub const fn with_double_sided(mut self, double_sided: bool) -> Self {
        self.double_sided = double_sided;
        self
    }
}

/// Rendering parameters for a single 3D mesh viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshViewportParams {
    /// Mesh shading mode.
    pub shading_mode: MeshShadingMode,
    /// Whether to draw the adaptive 10x ground reference grid.
    pub show_grid: bool,
    /// Whether to draw the mesh AABB wireframe box.
    pub show_aabb: bool,
    /// Base multiplier color (RGBA) for solid / point cloud surfaces.
    pub base_color: [f32; 4],
    /// Wireframe color (RGBA).
    pub wireframe_color: [f32; 4],
    /// AABB wireframe color (RGBA).
    pub aabb_color: [f32; 4],
    /// Half-extent of the ground reference grid in world units.
    pub grid_extent: f32,
    /// GGX surface roughness in `[0.04, 1.0]`.
    pub roughness: f32,
    /// GGX surface metallic factor in `[0.0, 1.0]`.
    pub metallic: f32,
    /// World-space direction toward the key light.
    pub key_light_dir: [f32; 3],
    /// Key light intensity multiplier (`>= 0.0`).
    pub key_light_intensity: f32,
    /// Key light RGB color.
    pub key_light_color: [f32; 3],
    /// Optional top RGBA color for a vertical gradient viewport background.
    pub background_top: Option<[f32; 4]>,
    /// Optional bottom RGBA color for a vertical gradient viewport background.
    pub background_bottom: Option<[f32; 4]>,
    /// Opacity multiplier in `[0.0, 1.0]` applied to wireframe edges.
    pub wireframe_opacity: f32,
    /// Whether to highlight the horizontal principal axes on the ground grid.
    pub grid_highlight_axes: bool,
    /// World up-axis convention (`YUp` or `ZUp`) for ground grid and hemisphere ambient.
    pub up_axis: ViewportUpAxis,
    /// Optional single-slot Bindless RGBA texture (`None`, `Albedo(slot)`, or `MatCap(slot)`).
    pub surface_texture: MeshSurfaceTextureSlot,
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
            roughness: 0.45,
            metallic: 0.0,
            key_light_dir: [0.55, 0.78, 0.55],
            key_light_intensity: 1.0,
            key_light_color: [1.0, 0.99, 0.97],
            background_top: None,
            background_bottom: None,
            wireframe_opacity: 0.85,
            grid_highlight_axes: true,
            up_axis: ViewportUpAxis::YUp,
            surface_texture: MeshSurfaceTextureSlot::None,
        }
    }
}

impl MeshViewportParams {
    /// Sets the mesh shading mode.
    #[must_use]
    pub const fn with_shading_mode(mut self, mode: MeshShadingMode) -> Self {
        self.shading_mode = mode;
        self
    }

    /// Enables or disables the ground reference grid.
    #[must_use]
    pub const fn with_grid(mut self, show_grid: bool) -> Self {
        self.show_grid = show_grid;
        self
    }

    /// Enables or disables the AABB wireframe box.
    #[must_use]
    pub const fn with_aabb(mut self, show_aabb: bool) -> Self {
        self.show_aabb = show_aabb;
        self
    }

    /// Sets the wireframe RGBA color.
    #[must_use]
    pub const fn with_wireframe_color(mut self, color: [f32; 4]) -> Self {
        self.wireframe_color = color;
        self
    }

    /// Sets the GGX roughness factor.
    #[must_use]
    pub const fn with_roughness(mut self, roughness: f32) -> Self {
        self.roughness = roughness;
        self
    }

    /// Sets the GGX metallic factor.
    #[must_use]
    pub const fn with_metallic(mut self, metallic: f32) -> Self {
        self.metallic = metallic;
        self
    }

    /// Configures key light direction, intensity, and RGB color.
    #[must_use]
    pub const fn with_key_light(mut self, dir: [f32; 3], intensity: f32, color: [f32; 3]) -> Self {
        self.key_light_dir = dir;
        self.key_light_intensity = intensity;
        self.key_light_color = color;
        self
    }

    /// Configures a vertical gradient background from `top` to `bottom`.
    #[must_use]
    pub const fn with_background_gradient(mut self, top: [f32; 4], bottom: [f32; 4]) -> Self {
        self.background_top = Some(top);
        self.background_bottom = Some(bottom);
        self
    }

    /// Sets the wireframe opacity multiplier in `[0.0, 1.0]`.
    #[must_use]
    pub const fn with_wireframe_opacity(mut self, opacity: f32) -> Self {
        self.wireframe_opacity = opacity;
        self
    }

    /// Enables or disables principal axis highlighting on the ground grid.
    #[must_use]
    pub const fn with_grid_highlight_axes(mut self, highlight: bool) -> Self {
        self.grid_highlight_axes = highlight;
        self
    }

    /// Sets the world up-axis convention (`YUp` or `ZUp`).
    #[must_use]
    pub const fn with_up_axis(mut self, up_axis: ViewportUpAxis) -> Self {
        self.up_axis = up_axis;
        self
    }

    /// Sets the single-slot Bindless surface texture mode (`None`, `Albedo`, or `MatCap`).
    #[must_use]
    pub const fn with_surface_texture(mut self, surface_texture: MeshSurfaceTextureSlot) -> Self {
        self.surface_texture = surface_texture;
        self
    }
}

/// 288-byte `std140` Uniform Buffer block matching `mesh_viewport.{vert,frag}`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct MeshViewportUniform {
    view_proj: [[f32; 4]; 4],
    view_matrix: [[f32; 4]; 4],
    color: [f32; 4],
    aabb_min_mode: [f32; 4],
    aabb_max_param: [f32; 4],
    eye_pos_dist: [f32; 4],
    light_dir_intensity: [f32; 4],
    light_color_rough: [f32; 4],
    material_params: [f32; 4],
    flags: [u32; 4],
    bg_top: [f32; 4],
    bg_bottom: [f32; 4],
}

impl MeshViewportUniform {
    #[expect(
        clippy::too_many_arguments,
        reason = "constructs std140 uniform block from viewport state"
    )]
    fn from_state(
        view_proj: [[f32; 4]; 4],
        view_matrix: [[f32; 4]; 4],
        color: [f32; 4],
        aabb_min: [f32; 3],
        aabb_max: [f32; 3],
        mode: f32,
        param: f32,
        eye: [f32; 3],
        camera_distance: f32,
        params: &MeshViewportParams,
        alpha_cutoff: f32,
    ) -> Self {
        let roughness = if params.roughness.is_finite() {
            params.roughness.clamp(0.04, 1.0)
        } else {
            0.45
        };
        let metallic = if params.metallic.is_finite() {
            params.metallic.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let light_intensity = if params.key_light_intensity.is_finite() {
            params.key_light_intensity.max(0.0)
        } else {
            1.0
        };
        let wire_opacity = if params.wireframe_opacity.is_finite() {
            params.wireframe_opacity.clamp(0.0, 1.0)
        } else {
            0.85
        };
        let safe_dist = if camera_distance.is_finite() && camera_distance > 1e-4 {
            camera_distance
        } else {
            1.0
        };

        let (tex_mode, tex_slot) = match params.surface_texture {
            MeshSurfaceTextureSlot::None => (0u32, 0u32),
            MeshSurfaceTextureSlot::Albedo(slot) if slot < MAX_RGBA_BINDLESS_SLOTS => (1u32, slot),
            MeshSurfaceTextureSlot::MatCap(slot) if slot < MAX_RGBA_BINDLESS_SLOTS => (2u32, slot),
            MeshSurfaceTextureSlot::Albedo(_) | MeshSurfaceTextureSlot::MatCap(_) => (0u32, 0u32),
        };
        let up_axis_flag = match params.up_axis {
            ViewportUpAxis::YUp => 0u32,
            ViewportUpAxis::ZUp => 1u32,
        };
        let highlight_axes_flag = u32::from(params.grid_highlight_axes);

        Self {
            view_proj,
            view_matrix,
            color,
            aabb_min_mode: [aabb_min[0], aabb_min[1], aabb_min[2], mode],
            aabb_max_param: [aabb_max[0], aabb_max[1], aabb_max[2], param],
            eye_pos_dist: [eye[0], eye[1], eye[2], safe_dist],
            light_dir_intensity: [
                params.key_light_dir[0],
                params.key_light_dir[1],
                params.key_light_dir[2],
                light_intensity,
            ],
            light_color_rough: [
                params.key_light_color[0],
                params.key_light_color[1],
                params.key_light_color[2],
                roughness,
            ],
            material_params: [
                metallic,
                wire_opacity,
                if alpha_cutoff.is_finite() {
                    alpha_cutoff.clamp(0.0, 1.0)
                } else {
                    0.0
                },
                0.0,
            ],
            flags: [tex_mode, tex_slot, up_axis_flag, highlight_axes_flag],
            bg_top: params.background_top.unwrap_or([0.0; 4]),
            bg_bottom: params.background_bottom.unwrap_or([0.0; 4]),
        }
    }
}

#[inline]
const fn align_up(value: u64, align: u64) -> u64 {
    if align <= 1 {
        return value;
    }
    let rem = value % align;
    if rem == 0 {
        value
    } else {
        value + (align - rem)
    }
}

/// Pipeline cache key partitioned by MSAA sample count, depth convention, and topology kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MeshPipelineKey {
    samples: ViewportMsaa,
    depth_mode: ViewportDepthMode,
    kind: MeshPipelineKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum MeshPipelineKind {
    Background,
    Triangle,
    TriangleCullBack,
    TriangleAlphaBlend,
    TriangleAlphaBlendCullBack,
    Line,
    Point,
    Grid,
}

impl MeshPipelineKind {
    /// 根据子网格的透明模式与双面标记选择对应的三角形管线变体。
    const fn for_submesh(alpha_mode: MeshAlphaMode, double_sided: bool) -> Self {
        match (alpha_mode, double_sided) {
            (MeshAlphaMode::Blend, true) => Self::TriangleAlphaBlend,
            (MeshAlphaMode::Blend, false) => Self::TriangleAlphaBlendCullBack,
            (MeshAlphaMode::Opaque | MeshAlphaMode::Mask { .. }, true) => Self::Triangle,
            (MeshAlphaMode::Opaque | MeshAlphaMode::Mask { .. }, false) => Self::TriangleCullBack,
        }
    }
}

/// Persistent GPU VBO/IBO slot owned per [`ViewportId`].
#[derive(Debug, Default)]
struct MeshGpuSlot {
    /// 按在飞帧槽位惰性分配的顶点缓冲环（静态网格仅占 1 份 VBO）。
    vbo_ring: Vec<Option<Buffer>>,
    /// 每个环形槽位对应的 VBO 容量（字节）。
    vbo_capacities: Vec<u64>,
    /// 当前最新有效顶点数据所在的环形槽位索引。
    active_vbo_slot: usize,
    vertex_count: u32,
    ibo: Option<Buffer>,
    ibo_capacity_bytes: u64,
    index_count: u32,
    edge_ibo: Option<Buffer>,
    edge_ibo_capacity_bytes: u64,
    edge_index_count: u32,
    /// 可选多材质子网格列表（为空时回退单 draw 行为）。
    submeshes: Vec<MeshSubmesh>,
    aabb_min: [f32; 3],
    aabb_max: [f32; 3],
    last_rendered_frame: Option<u64>,
}

impl MeshGpuSlot {
    /// 返回当前最新有效顶点所在的持久化 VBO。
    fn active_vbo(&self) -> Option<&Buffer> {
        self.vbo_ring
            .get(self.active_vbo_slot)
            .and_then(|slot| slot.as_ref())
            .or_else(|| self.vbo_ring.first().and_then(|slot| slot.as_ref()))
    }

    fn allocation_bytes(&self) -> u64 {
        let vbo_bytes =
            self.vbo_ring
                .iter()
                .zip(self.vbo_capacities.iter())
                .fold(0u64, |acc, (buf, &cap)| {
                    if buf.is_some() {
                        acc.saturating_add(cap)
                    } else {
                        acc
                    }
                });
        vbo_bytes
            .saturating_add(self.ibo.as_ref().map_or(0, |_| self.ibo_capacity_bytes))
            .saturating_add(
                self.edge_ibo
                    .as_ref()
                    .map_or(0, |_| self.edge_ibo_capacity_bytes),
            )
    }
}

/// Computes the axis-aligned bounding box of `vertices` (falls back to zero box if empty).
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

/// Builds `LINE_LIST` wireframe edge indices from triangle indices or sequential vertices.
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

/// Upload context bundling timeline generation and deferred buffer destruction queue.
struct BufferUploadContext<'a> {
    gpu: &'a Gpu,
    last_rendered_frame: Option<u64>,
    frame_index: u64,
    completed_generation: u64,
    deferred: &'a mut DeferredDestroyQueue<Buffer>,
}

/// Uploads bytes into a persistent buffer, reusing capacity in place when no in-flight frame references it.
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
                // SAFETY: `buf` has sufficient capacity and no in-flight GPU frame reads it.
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
        // SAFETY: newly allocated buffer is not host-mapped; destroy immediately to avoid leaking.
        unsafe { ctx.gpu.destroy_buffer(&new_buf) };
        return Err(GpuError::Allocation(format!(
            "{label}: host-visible buffer is not mapped"
        )));
    };
    // SAFETY: `alloc_bytes >= bytes.len()` and `new_buf` is not yet exposed to any command buffer.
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

/// Built-in 3D mesh viewport renderer owning dynamic UBO rings, Vulkan pipelines, and persistent VBO/IBO slots.
pub(crate) struct MeshViewportRenderer {
    ubo_set_layout: vk::DescriptorSetLayout,
    ubo_pool: vk::DescriptorPool,
    ubo_buffers: Vec<Buffer>,
    ubo_sets: Vec<vk::DescriptorSet>,
    ubo_stride: u64,
    last_ubo_frame_index: Option<u64>,
    ubo_cursor: usize,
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
            .field("ubo_buffers", &self.ubo_buffers.len())
            .field("ubo_stride", &self.ubo_stride)
            .field("deferred_buffers", &self.deferred_buffers.len())
            .finish_non_exhaustive()
    }
}

impl MeshViewportRenderer {
    /// Initializes descriptor layouts, per-frame dynamic UBO rings, shader modules, and dummy VBO.
    pub(crate) fn new(
        gpu: &Gpu,
        bindless_set_layout: vk::DescriptorSetLayout,
    ) -> Result<Self, GpuError> {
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

        let frames = (gpu.frames_in_flight() as usize).max(1);
        let min_align = gpu
            .properties
            .limits
            .min_uniform_buffer_offset_alignment
            .max(1);
        let ubo_size = core::mem::size_of::<MeshViewportUniform>() as u64;
        let ubo_stride = align_up(ubo_size, min_align);
        let ubo_ring_bytes = ubo_stride.saturating_mul(UBO_SLOTS_PER_FRAME as u64);

        // SAFETY: SPIR-V modules are validated above; all error paths explicitly destroy created handles.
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

            let ubo_bindings = [vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)];
            let ubo_set_layout = match device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&ubo_bindings),
                None,
            ) {
                Ok(layout) => layout,
                Err(err) => {
                    device.destroy_shader_module(frag_module, None);
                    device.destroy_shader_module(vert_module, None);
                    return Err(GpuError::from(err));
                }
            };

            let set_layouts = [ubo_set_layout, bindless_set_layout];
            let pipeline_layout = match device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts),
                None,
            ) {
                Ok(layout) => layout,
                Err(err) => {
                    device.destroy_descriptor_set_layout(ubo_set_layout, None);
                    device.destroy_shader_module(frag_module, None);
                    device.destroy_shader_module(vert_module, None);
                    return Err(GpuError::from(err));
                }
            };

            let pool_sizes = [vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
                .descriptor_count(frames as u32)];
            let ubo_pool = match device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(frames as u32)
                    .pool_sizes(&pool_sizes),
                None,
            ) {
                Ok(pool) => pool,
                Err(err) => {
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_set_layout(ubo_set_layout, None);
                    device.destroy_shader_module(frag_module, None);
                    device.destroy_shader_module(vert_module, None);
                    return Err(GpuError::from(err));
                }
            };

            let alloc_layouts = vec![ubo_set_layout; frames];
            let ubo_sets = match device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(ubo_pool)
                    .set_layouts(&alloc_layouts),
            ) {
                Ok(sets) => sets,
                Err(err) => {
                    device.destroy_descriptor_pool(ubo_pool, None);
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_set_layout(ubo_set_layout, None);
                    device.destroy_shader_module(frag_module, None);
                    device.destroy_shader_module(vert_module, None);
                    return Err(GpuError::from(err));
                }
            };

            let mut ubo_buffers = Vec::with_capacity(frames);
            for &ubo_set in ubo_sets.iter().take(frames) {
                let buf = match gpu.create_buffer(
                    ubo_ring_bytes,
                    vk::BufferUsageFlags::UNIFORM_BUFFER,
                    MemoryKind::HostVisible,
                    "mesh-viewport-ubo-ring",
                ) {
                    Ok(b) => b,
                    Err(err) => {
                        for b in &ubo_buffers {
                            gpu.destroy_buffer(b);
                        }
                        device.destroy_descriptor_pool(ubo_pool, None);
                        device.destroy_pipeline_layout(pipeline_layout, None);
                        device.destroy_descriptor_set_layout(ubo_set_layout, None);
                        device.destroy_shader_module(frag_module, None);
                        device.destroy_shader_module(vert_module, None);
                        return Err(err);
                    }
                };
                if let Some(ptr) = buf.host_ptr(0) {
                    core::ptr::write_bytes(ptr, 0, ubo_ring_bytes as usize);
                }
                let buf_info = [vk::DescriptorBufferInfo::default()
                    .buffer(buf.raw)
                    .offset(0)
                    .range(ubo_size)];
                let write = [vk::WriteDescriptorSet::default()
                    .dst_set(ubo_set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
                    .buffer_info(&buf_info)];
                device.update_descriptor_sets(&write, &[]);
                ubo_buffers.push(buf);
            }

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
                    for b in &ubo_buffers {
                        gpu.destroy_buffer(b);
                    }
                    device.destroy_descriptor_pool(ubo_pool, None);
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_set_layout(ubo_set_layout, None);
                    device.destroy_shader_module(frag_module, None);
                    device.destroy_shader_module(vert_module, None);
                    return Err(err);
                }
            };

            Ok(Self {
                ubo_set_layout,
                ubo_pool,
                ubo_buffers,
                ubo_sets,
                ubo_stride,
                last_ubo_frame_index: None,
                ubo_cursor: 0,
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

    /// Writes a uniform block into the active frame's dynamic UBO ring and returns `(set, dynamic_offset)`.
    fn write_ubo(
        &mut self,
        frame_index: u64,
        frame_slot: usize,
        uniform: &MeshViewportUniform,
    ) -> Result<(vk::DescriptorSet, u32), GpuError> {
        if self.last_ubo_frame_index != Some(frame_index) {
            self.last_ubo_frame_index = Some(frame_index);
            self.ubo_cursor = 0;
        }
        if self.ubo_cursor >= UBO_SLOTS_PER_FRAME {
            return Err(GpuError::Allocation(format!(
                "mesh viewport UBO ring exhausted ({UBO_SLOTS_PER_FRAME} draws in frame {frame_index})"
            )));
        }
        let ring_idx = frame_slot % self.ubo_buffers.len().max(1);
        let byte_offset = (self.ubo_cursor as u64).saturating_mul(self.ubo_stride);
        let buf = &self.ubo_buffers[ring_idx];
        let Some(ptr) = buf.host_ptr(byte_offset) else {
            return Err(GpuError::Allocation(
                "mesh-viewport-ubo-ring is not host mapped".into(),
            ));
        };
        let bytes = bytemuck::bytes_of(uniform);
        // SAFETY: `byte_offset + bytes.len() <= ubo_ring_bytes` and `ring_idx` belongs exclusively to the current frame slot.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        }
        self.ubo_cursor += 1;
        let dyn_offset = u32::try_from(byte_offset).map_err(|_| {
            GpuError::Allocation("mesh viewport UBO dynamic offset overflowed u32".into())
        })?;
        Ok((self.ubo_sets[ring_idx], dyn_offset))
    }

    /// Retrieves or lazily creates a Dynamic Rendering graphics pipeline for the given key.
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
            MeshPipelineKind::Background
            | MeshPipelineKind::Triangle
            | MeshPipelineKind::TriangleCullBack
            | MeshPipelineKind::TriangleAlphaBlend
            | MeshPipelineKind::TriangleAlphaBlendCullBack
            | MeshPipelineKind::Grid => vk::PrimitiveTopology::TRIANGLE_LIST,
            MeshPipelineKind::Line => vk::PrimitiveTopology::LINE_LIST,
            MeshPipelineKind::Point => vk::PrimitiveTopology::POINT_LIST,
        };
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology);

        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);

        let cull_mode = match key.kind {
            MeshPipelineKind::TriangleCullBack | MeshPipelineKind::TriangleAlphaBlendCullBack => {
                vk::CullModeFlags::BACK
            }
            _ => vk::CullModeFlags::NONE,
        };
        let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(cull_mode)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);

        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(key.samples.vk_sample_count());

        let depth_compare = match key.depth_mode {
            ViewportDepthMode::Standard => vk::CompareOp::LESS_OR_EQUAL,
            ViewportDepthMode::ReverseZ => vk::CompareOp::GREATER_OR_EQUAL,
        };
        let depth_test = !matches!(key.kind, MeshPipelineKind::Background);
        let depth_write = !matches!(
            key.kind,
            MeshPipelineKind::Background
                | MeshPipelineKind::Grid
                | MeshPipelineKind::TriangleAlphaBlend
                | MeshPipelineKind::TriangleAlphaBlendCullBack
        );
        let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(depth_test)
            .depth_write_enable(depth_write)
            .depth_compare_op(depth_compare);

        let blend_enable = matches!(
            key.kind,
            MeshPipelineKind::Line
                | MeshPipelineKind::Grid
                | MeshPipelineKind::TriangleAlphaBlend
                | MeshPipelineKind::TriangleAlphaBlendCullBack
        );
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

        // SAFETY: shader modules, pipeline layout, and Dynamic Rendering formats are valid.
        let pipelines = unsafe {
            gpu.device
                .create_graphics_pipelines(gpu.pipeline_cache(), &[create_info], None)
                .map_err(|(_, err)| GpuError::from(err))?
        };
        let pipeline = pipelines[0];
        self.pipelines.insert(key, pipeline);
        Ok(pipeline)
    }

    /// Uploads or updates persistent VBO/IBO data and optional submeshes for a viewport.
    #[expect(
        clippy::too_many_arguments,
        reason = "internal persistent mesh upload entry point with submesh slice"
    )]
    pub(crate) fn upload_mesh(
        &mut self,
        gpu: &Gpu,
        frame_index: u64,
        completed_generation: u64,
        id: ViewportId,
        vertices: &[MeshVertex3D],
        indices: Option<&[u32]>,
        submeshes: &[MeshSubmesh],
    ) -> Result<(), GpuError> {
        let slot = self.slots.entry(id).or_default();
        let (aabb_min, aabb_max) = compute_mesh_aabb(vertices);
        slot.aabb_min = aabb_min;
        slot.aabb_max = aabb_max;

        // 静态全量上传仅保留槽位 0 的 VBO，多余的动画环形槽位推入延迟销毁队列。
        if slot.vbo_ring.len() > 1 {
            for extra_vbo in slot.vbo_ring.drain(1..).flatten() {
                self.deferred_buffers
                    .defer(frame_index, gpu.frames_in_flight(), extra_vbo);
            }
            slot.vbo_capacities.truncate(1);
        }
        if slot.vbo_ring.is_empty() {
            slot.vbo_ring.push(None);
            slot.vbo_capacities.push(0);
        }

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
            &mut slot.vbo_ring[0],
            &mut slot.vbo_capacities[0],
            vk::BufferUsageFlags::VERTEX_BUFFER,
            "mesh-viewport-vbo",
            vertex_bytes,
        )?;
        slot.active_vbo_slot = 0;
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

        slot.submeshes.clear();
        slot.submeshes.extend_from_slice(submeshes);

        Ok(())
    }

    /// 动画顶点零分配热更新：原地 `memcpy` 到 `vbo_ring[frame_slot]`，不重建 `ibo` 与 `edge_ibo`。
    pub(crate) fn update_vertices(
        &mut self,
        gpu: &Gpu,
        frame_index: u64,
        frame_slot: usize,
        id: ViewportId,
        vertices: &[MeshVertex3D],
        recompute_aabb: bool,
    ) -> Result<(), GpuError> {
        let Some(slot) = self.slots.get_mut(&id) else {
            return Err(GpuError::InvalidArgument(format!(
                "mesh viewport slot {} has no uploaded mesh",
                id.raw()
            )));
        };

        let ring_len = (gpu.frames_in_flight() as usize).max(1);
        let target_slot = frame_slot % ring_len;
        if slot.vbo_ring.len() < ring_len {
            slot.vbo_ring.resize_with(ring_len, || None);
            slot.vbo_capacities.resize(ring_len, 0);
        }

        if vertices.is_empty() {
            slot.vertex_count = 0;
            if recompute_aabb {
                slot.aabb_min = [0.0; 3];
                slot.aabb_max = [0.0; 3];
            }
            return Ok(());
        }

        let vertex_bytes: &[u8] = bytemuck::cast_slice(vertices);
        let required = vertex_bytes.len() as u64;

        let reused_in_place = if slot.vbo_capacities[target_slot] >= required {
            if let Some(buf) = slot.vbo_ring[target_slot].as_ref() {
                if let Some(ptr) = buf.host_ptr(0) {
                    // SAFETY: 调用方已等待 `frame_slot` 前序帧围栏退役，且缓冲区容量不小于 `vertex_bytes.len()`。
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            vertex_bytes.as_ptr(),
                            ptr,
                            vertex_bytes.len(),
                        );
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        if !reused_in_place {
            let alloc_bytes = required
                .max(slot.vbo_capacities[target_slot])
                .next_power_of_two()
                .max(256);
            let new_buf = gpu.create_buffer(
                alloc_bytes,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryKind::HostVisible,
                "mesh-viewport-vbo-ring",
            )?;
            let Some(ptr) = new_buf.host_ptr(0) else {
                // SAFETY: 新分配缓冲区未映射，立即销毁避免泄漏。
                unsafe { gpu.destroy_buffer(&new_buf) };
                return Err(GpuError::Allocation(
                    "mesh-viewport-vbo-ring: host-visible buffer is not mapped".into(),
                ));
            };
            // SAFETY: `alloc_bytes >= vertex_bytes.len()` 且新缓冲区尚未暴露给任何命令缓冲区。
            unsafe {
                core::ptr::copy_nonoverlapping(vertex_bytes.as_ptr(), ptr, vertex_bytes.len());
            }
            if let Some(old_buf) = slot.vbo_ring[target_slot].replace(new_buf) {
                self.deferred_buffers
                    .defer(frame_index, gpu.frames_in_flight(), old_buf);
            }
            slot.vbo_capacities[target_slot] = alloc_bytes;
        }

        slot.active_vbo_slot = target_slot;
        slot.vertex_count = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
        if recompute_aabb {
            let (aabb_min, aabb_max) = compute_mesh_aabb(vertices);
            slot.aabb_min = aabb_min;
            slot.aabb_max = aabb_max;
        }

        Ok(())
    }

    /// Removes a viewport's mesh slot and defers destruction of its underlying buffers.
    pub(crate) fn remove_slot(&mut self, gpu: &Gpu, frame_index: u64, id: ViewportId) {
        if let Some(slot) = self.slots.remove(&id) {
            for vbo in slot.vbo_ring.into_iter().flatten() {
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

    /// Reclaims deferred buffers whose in-flight frames have completed on the GPU.
    pub(crate) fn reclaim_deferred(&mut self, gpu: &Gpu, completed_generation: u64) {
        self.deferred_buffers
            .drain_ready_with(completed_generation, |buf| {
                // SAFETY: corresponding in-flight frame fence has retired.
                unsafe { gpu.destroy_buffer(&buf) };
            });
    }

    /// Returns total VRAM bytes occupied by all persistent mesh VBO/IBO slots.
    #[must_use]
    pub(crate) fn vram_bytes(&self) -> u64 {
        self.slots
            .values()
            .fold(0u64, |acc, s| acc.saturating_add(s.allocation_bytes()))
    }

    /// Records all draw calls for a single 3D mesh viewport inside an active Dynamic Rendering pass.
    #[expect(
        clippy::too_many_arguments,
        reason = "internal render pass recording entry point"
    )]
    pub(crate) fn record_viewport(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_index: u64,
        frame_slot: usize,
        bindless_set: vk::DescriptorSet,
        id: ViewportId,
        extent: (u32, u32),
        samples: ViewportMsaa,
        depth_mode: ViewportDepthMode,
        desc: &ViewportRenderPassDesc,
        params: &MeshViewportParams,
    ) -> Result<(), GpuError> {
        let aspect = (extent.0 as f32) / (extent.1.max(1) as f32);
        let view_matrix = desc.camera.view_matrix();
        let view_proj = desc.camera.view_projection_matrix(aspect, depth_mode);
        let eye = desc.camera.eye_position();
        let camera_distance = desc.camera.distance;

        let slot_snapshot = self.slots.get(&id).map(|s| {
            (
                s.active_vbo().map(|b| b.raw),
                s.vertex_count,
                s.ibo.as_ref().map(|b| b.raw),
                s.index_count,
                s.edge_ibo.as_ref().map(|b| b.raw),
                s.edge_index_count,
                s.aabb_min,
                s.aabb_max,
                s.submeshes.clone(),
            )
        });

        let device = &gpu.device;

        // 0. Draw fullscreen vertical gradient background when both top and bottom colors are set.
        if params.background_top.is_some() && params.background_bottom.is_some() {
            let bg_pipe = self.get_or_create_pipeline(
                gpu,
                MeshPipelineKey {
                    samples,
                    depth_mode,
                    kind: MeshPipelineKind::Background,
                },
            )?;
            let uniform = MeshViewportUniform::from_state(
                view_proj,
                view_matrix,
                [1.0; 4],
                [0.0; 3],
                [0.0; 3],
                7.0,
                0.0,
                eye,
                camera_distance,
                params,
                0.0,
            );
            let (ubo_set, dyn_offset) = self.write_ubo(frame_index, frame_slot, &uniform)?;
            // SAFETY: command buffer is inside a Dynamic Rendering pass; dummy_vbo has >= 3 vertices.
            unsafe {
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, bg_pipe);
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.pipeline_layout,
                    0,
                    &[ubo_set, bindless_set],
                    &[dyn_offset],
                );
                device.cmd_bind_vertex_buffers(cmd, 0, &[self.dummy_vbo.raw], &[0]);
                device.cmd_draw(cmd, 3, 1, 0, 0);
            }
        }

        // 1. Draw primary mesh (solid/faceted/normals/wireframe/point cloud) and optional AABB.
        if let Some((
            Some(vbo_raw),
            vertex_count,
            ibo_raw,
            index_count,
            edge_ibo_raw,
            edge_index_count,
            aabb_min,
            aabb_max,
            submeshes,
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
                    let mode_id = match params.shading_mode {
                        MeshShadingMode::Faceted => 1.0_f32,
                        MeshShadingMode::Normals => 2.0_f32,
                        _ => 0.0_f32,
                    };
                    if submeshes.is_empty() {
                        let tri_pipe = self.get_or_create_pipeline(
                            gpu,
                            MeshPipelineKey {
                                samples,
                                depth_mode,
                                kind: MeshPipelineKind::Triangle,
                            },
                        )?;
                        let uniform = MeshViewportUniform::from_state(
                            view_proj,
                            view_matrix,
                            params.base_color,
                            aabb_min,
                            aabb_max,
                            mode_id,
                            0.0,
                            eye,
                            camera_distance,
                            params,
                            0.0,
                        );
                        let (ubo_set, dyn_offset) =
                            self.write_ubo(frame_index, frame_slot, &uniform)?;
                        // SAFETY: command buffer is inside Dynamic Rendering; VBO/IBO and descriptors are valid.
                        unsafe {
                            device.cmd_bind_pipeline(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                tri_pipe,
                            );
                            device.cmd_bind_descriptor_sets(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.pipeline_layout,
                                0,
                                &[ubo_set, bindless_set],
                                &[dyn_offset],
                            );
                            device.cmd_bind_vertex_buffers(cmd, 0, &[vbo_raw], &[0]);
                            if let Some(ibo) = ibo_raw.filter(|_| index_count > 0) {
                                device.cmd_bind_index_buffer(cmd, ibo, 0, vk::IndexType::UINT32);
                                device.cmd_draw_indexed(cmd, index_count, 1, 0, 0, 0);
                            } else {
                                device.cmd_draw(cmd, vertex_count, 1, 0, 0);
                            }
                        }
                    } else {
                        // 多材质子网格两阶段排序：先绘制 Opaque 与 Mask，最后绘制 Blend。
                        for draw_blend in [false, true] {
                            for sub in &submeshes {
                                if matches!(sub.alpha_mode, MeshAlphaMode::Blend) != draw_blend {
                                    continue;
                                }
                                if sub.index_count == 0 {
                                    continue;
                                }
                                let kind =
                                    MeshPipelineKind::for_submesh(sub.alpha_mode, sub.double_sided);
                                let tri_pipe = self.get_or_create_pipeline(
                                    gpu,
                                    MeshPipelineKey {
                                        samples,
                                        depth_mode,
                                        kind,
                                    },
                                )?;
                                let mut sub_params = *params;
                                sub_params.base_color = sub.base_color;
                                sub_params.roughness = sub.roughness;
                                sub_params.metallic = sub.metallic;
                                sub_params.surface_texture = sub.surface_texture;
                                let alpha_cutoff = match sub.alpha_mode {
                                    MeshAlphaMode::Mask { cutoff } => cutoff,
                                    MeshAlphaMode::Opaque | MeshAlphaMode::Blend => 0.0,
                                };
                                let uniform = MeshViewportUniform::from_state(
                                    view_proj,
                                    view_matrix,
                                    sub.base_color,
                                    aabb_min,
                                    aabb_max,
                                    mode_id,
                                    0.0,
                                    eye,
                                    camera_distance,
                                    &sub_params,
                                    alpha_cutoff,
                                );
                                let (ubo_set, dyn_offset) =
                                    self.write_ubo(frame_index, frame_slot, &uniform)?;
                                // SAFETY: command buffer is inside Dynamic Rendering; VBO/IBO, submesh bounds, and descriptors are valid.
                                unsafe {
                                    device.cmd_bind_pipeline(
                                        cmd,
                                        vk::PipelineBindPoint::GRAPHICS,
                                        tri_pipe,
                                    );
                                    device.cmd_bind_descriptor_sets(
                                        cmd,
                                        vk::PipelineBindPoint::GRAPHICS,
                                        self.pipeline_layout,
                                        0,
                                        &[ubo_set, bindless_set],
                                        &[dyn_offset],
                                    );
                                    device.cmd_bind_vertex_buffers(cmd, 0, &[vbo_raw], &[0]);
                                    if let Some(ibo) = ibo_raw.filter(|_| index_count > 0) {
                                        if sub.index_offset.saturating_add(sub.index_count)
                                            <= index_count
                                        {
                                            device.cmd_bind_index_buffer(
                                                cmd,
                                                ibo,
                                                0,
                                                vk::IndexType::UINT32,
                                            );
                                            device.cmd_draw_indexed(
                                                cmd,
                                                sub.index_count,
                                                1,
                                                sub.index_offset,
                                                0,
                                                0,
                                            );
                                        }
                                    } else if sub.index_offset.saturating_add(sub.index_count)
                                        <= vertex_count
                                    {
                                        device.cmd_draw(
                                            cmd,
                                            sub.index_count,
                                            1,
                                            sub.index_offset,
                                            0,
                                        );
                                    }
                                }
                            }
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
                        let uniform = MeshViewportUniform::from_state(
                            view_proj,
                            view_matrix,
                            params.wireframe_color,
                            aabb_min,
                            aabb_max,
                            3.0,
                            0.0,
                            eye,
                            camera_distance,
                            params,
                            0.0,
                        );
                        let (ubo_set, dyn_offset) =
                            self.write_ubo(frame_index, frame_slot, &uniform)?;
                        // SAFETY: command buffer is inside Dynamic Rendering; edge IBO and line pipeline are valid.
                        unsafe {
                            device.cmd_bind_pipeline(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                line_pipe,
                            );
                            device.cmd_bind_descriptor_sets(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                self.pipeline_layout,
                                0,
                                &[ubo_set, bindless_set],
                                &[dyn_offset],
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
                    let uniform = MeshViewportUniform::from_state(
                        view_proj,
                        view_matrix,
                        params.base_color,
                        aabb_min,
                        aabb_max,
                        4.0,
                        1.0,
                        eye,
                        camera_distance,
                        params,
                        0.0,
                    );
                    let (ubo_set, dyn_offset) =
                        self.write_ubo(frame_index, frame_slot, &uniform)?;
                    // SAFETY: command buffer is inside Dynamic Rendering; point pipeline and VBO are valid.
                    unsafe {
                        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, point_pipe);
                        device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.pipeline_layout,
                            0,
                            &[ubo_set, bindless_set],
                            &[dyn_offset],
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
                    let uniform = MeshViewportUniform::from_state(
                        view_proj,
                        view_matrix,
                        params.aabb_color,
                        aabb_min,
                        aabb_max,
                        6.0,
                        0.0,
                        eye,
                        camera_distance,
                        params,
                        0.0,
                    );
                    let (ubo_set, dyn_offset) =
                        self.write_ubo(frame_index, frame_slot, &uniform)?;
                    // SAFETY: `dummy_vbo` has 24 zeroed vertices for procedural AABB wireframe drawing.
                    unsafe {
                        device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, line_pipe);
                        device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.pipeline_layout,
                            0,
                            &[ubo_set, bindless_set],
                            &[dyn_offset],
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

        // 2. Draw adaptive 10x ground reference grid with alpha blending and depth test.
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
            let uniform = MeshViewportUniform::from_state(
                view_proj,
                view_matrix,
                [1.0; 4],
                [0.0; 3],
                [0.0; 3],
                5.0,
                extent_val,
                eye,
                camera_distance,
                params,
                0.0,
            );
            let (ubo_set, dyn_offset) = self.write_ubo(frame_index, frame_slot, &uniform)?;
            // SAFETY: `dummy_vbo` has >= 6 vertices for procedural ground quad drawing.
            unsafe {
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, grid_pipe);
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.pipeline_layout,
                    0,
                    &[ubo_set, bindless_set],
                    &[dyn_offset],
                );
                device.cmd_bind_vertex_buffers(cmd, 0, &[self.dummy_vbo.raw], &[0]);
                device.cmd_draw(cmd, 6, 1, 0, 0);
            }
        }

        Ok(())
    }

    /// Destroys all slot buffers, deferred queues, UBO rings, pipelines, layouts, and shader modules.
    ///
    /// # Safety
    /// Caller must ensure the device is idle and no in-flight command buffers reference these resources.
    pub(crate) unsafe fn destroy(&mut self, gpu: &Gpu) {
        let device = &gpu.device;
        for (_, slot) in self.slots.drain() {
            for vbo in slot.vbo_ring.into_iter().flatten() {
                // SAFETY: device is idle.
                unsafe { gpu.destroy_buffer(&vbo) };
            }
            if let Some(ibo) = slot.ibo {
                // SAFETY: device is idle.
                unsafe { gpu.destroy_buffer(&ibo) };
            }
            if let Some(edge_ibo) = slot.edge_ibo {
                // SAFETY: device is idle.
                unsafe { gpu.destroy_buffer(&edge_ibo) };
            }
        }
        self.deferred_buffers.drain_all_with(|buf| {
            // SAFETY: device is idle.
            unsafe { gpu.destroy_buffer(&buf) };
        });
        for buf in self.ubo_buffers.drain(..) {
            // SAFETY: device is idle.
            unsafe { gpu.destroy_buffer(&buf) };
        }
        self.ubo_sets.clear();
        // SAFETY: device is idle; destroy dummy VBO, pipelines, descriptor pool, layouts, and shader modules.
        unsafe {
            gpu.destroy_buffer(&self.dummy_vbo);
            for (_, pipe) in self.pipelines.drain() {
                device.destroy_pipeline(pipe, None);
            }
            device.destroy_descriptor_pool(self.ubo_pool, None);
            device.destroy_pipeline_layout(self.pipeline_layout, None);
            device.destroy_descriptor_set_layout(self.ubo_set_layout, None);
            device.destroy_shader_module(self.frag_module, None);
            device.destroy_shader_module(self.vert_module, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_vertex_and_uniform_layouts_match_std140_contract() {
        assert_eq!(core::mem::size_of::<MeshVertex3D>(), 48);
        assert_eq!(core::mem::size_of::<MeshViewportUniform>(), 288);
        assert_eq!(core::mem::size_of::<MeshViewportUniform>() % 16, 0);
        assert_eq!(align_up(288, 256), 512);
        assert_eq!(align_up(288, 64), 320);
        assert_eq!(align_up(288, 16), 288);
    }

    #[test]
    fn mesh_viewport_params_defaults_and_builders_preserve_values() {
        let p = MeshViewportParams::default();
        assert_eq!(p.shading_mode, MeshShadingMode::SolidLit);
        assert!((p.roughness - 0.45).abs() < 1e-6);
        assert!(p.metallic.abs() < 1e-6);
        assert!((p.key_light_intensity - 1.0).abs() < 1e-6);
        assert!(p.background_top.is_none());
        assert!(p.background_bottom.is_none());
        assert!((p.wireframe_opacity - 0.85).abs() < 1e-6);
        assert!(p.grid_highlight_axes);
        assert_eq!(p.up_axis, ViewportUpAxis::YUp);
        assert_eq!(p.surface_texture, MeshSurfaceTextureSlot::None);

        let built = p
            .with_roughness(0.2)
            .with_metallic(0.85)
            .with_key_light([0.0, 1.0, 0.0], 1.5, [0.9, 0.95, 1.0])
            .with_background_gradient([0.1, 0.2, 0.3, 1.0], [0.02, 0.03, 0.04, 1.0])
            .with_wireframe_opacity(0.4)
            .with_grid_highlight_axes(false)
            .with_up_axis(ViewportUpAxis::ZUp)
            .with_surface_texture(MeshSurfaceTextureSlot::MatCap(52));

        assert!((built.roughness - 0.2).abs() < 1e-6);
        assert!((built.metallic - 0.85).abs() < 1e-6);
        assert_eq!(built.key_light_dir, [0.0, 1.0, 0.0]);
        assert!((built.key_light_intensity - 1.5).abs() < 1e-6);
        assert_eq!(built.key_light_color, [0.9, 0.95, 1.0]);
        assert_eq!(built.background_top, Some([0.1, 0.2, 0.3, 1.0]));
        assert_eq!(built.background_bottom, Some([0.02, 0.03, 0.04, 1.0]));
        assert!((built.wireframe_opacity - 0.4).abs() < 1e-6);
        assert!(!built.grid_highlight_axes);
        assert_eq!(built.up_axis, ViewportUpAxis::ZUp);
        assert_eq!(built.surface_texture, MeshSurfaceTextureSlot::MatCap(52));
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

    #[test]
    fn mesh_submesh_alpha_mode_and_pipeline_selection_preserve_defaults() {
        assert_eq!(MeshAlphaMode::default(), MeshAlphaMode::Opaque);
        let default_sub = MeshSubmesh::default();
        assert_eq!(default_sub.index_offset, 0);
        assert_eq!(default_sub.index_count, 0);
        assert_eq!(default_sub.base_color, [1.0, 1.0, 1.0, 1.0]);
        assert!((default_sub.roughness - 0.45).abs() < 1e-6);
        assert!(default_sub.metallic.abs() < 1e-6);
        assert_eq!(default_sub.surface_texture, MeshSurfaceTextureSlot::None);
        assert_eq!(default_sub.alpha_mode, MeshAlphaMode::Opaque);
        assert!(default_sub.double_sided);

        let masked = MeshSubmesh::new(12, 36)
            .with_base_color([0.8, 0.4, 0.2, 1.0])
            .with_roughness(0.25)
            .with_metallic(0.75)
            .with_surface_texture(MeshSurfaceTextureSlot::Albedo(50))
            .with_alpha_mode(MeshAlphaMode::Mask { cutoff: 0.42 })
            .with_double_sided(false);
        assert_eq!(masked.index_offset, 12);
        assert_eq!(masked.index_count, 36);
        assert_eq!(masked.surface_texture, MeshSurfaceTextureSlot::Albedo(50));
        assert_eq!(masked.alpha_mode, MeshAlphaMode::Mask { cutoff: 0.42 });
        assert!(!masked.double_sided);

        assert_eq!(
            MeshPipelineKind::for_submesh(MeshAlphaMode::Opaque, true),
            MeshPipelineKind::Triangle
        );
        assert_eq!(
            MeshPipelineKind::for_submesh(MeshAlphaMode::Opaque, false),
            MeshPipelineKind::TriangleCullBack
        );
        assert_eq!(
            MeshPipelineKind::for_submesh(MeshAlphaMode::Mask { cutoff: 0.5 }, false),
            MeshPipelineKind::TriangleCullBack
        );
        assert_eq!(
            MeshPipelineKind::for_submesh(MeshAlphaMode::Blend, true),
            MeshPipelineKind::TriangleAlphaBlend
        );
        assert_eq!(
            MeshPipelineKind::for_submesh(MeshAlphaMode::Blend, false),
            MeshPipelineKind::TriangleAlphaBlendCullBack
        );

        let params = MeshViewportParams::default();
        let ubo_mask = MeshViewportUniform::from_state(
            [[0.0; 4]; 4],
            [[0.0; 4]; 4],
            [1.0; 4],
            [0.0; 3],
            [0.0; 3],
            0.0,
            0.0,
            [0.0, 0.0, 2.0],
            2.0,
            &params,
            0.55,
        );
        assert!((ubo_mask.material_params[2] - 0.55).abs() < 1e-6);

        let ubo_nan = MeshViewportUniform::from_state(
            [[0.0; 4]; 4],
            [[0.0; 4]; 4],
            [1.0; 4],
            [0.0; 3],
            [0.0; 3],
            0.0,
            0.0,
            [0.0, 0.0, 2.0],
            2.0,
            &params,
            f32::NAN,
        );
        assert!(ubo_nan.material_params[2].abs() < 1e-6);
    }
}
