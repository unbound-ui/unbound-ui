use ash::vk;
use bytemuck::{Pod, Zeroable};
use std::collections::BTreeSet;

use crate::backdrop_blur::BackdropRequest;
use crate::data::{
    BlendMode, CLIP_NONE, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
    pack_rgba8,
};

pub const EXPLODED_FLAG_HIDE_SHADOWS: u32 = 1 << 0;

pub const EXPLODED_FLAG_BACK_FACE_VIEW: u32 = 1 << 1;

pub const EXPLODED_NODE_FLAG_HIDDEN: u32 = 1 << 0;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuExplodedViewParams {
    pub view_proj: [[f32; 4]; 4],
    pub cam_pos: [f32; 3],
    pub z_spacing: f32,
    pub dist_quant_scale: f32,
    pub flags: u32,
    pub visible_layer_min: u32,
    pub visible_layer_max: u32,
    pub layer_table_bda: u64,
    pub layer_table_len: u32,
    pub prim_base_index: u32,
    pub reserved: [u32; 4],
}

const _: () = assert!(core::mem::size_of::<GpuExplodedViewParams>() == 128);

impl GpuExplodedViewParams {
    pub const STRIDE: usize = core::mem::size_of::<Self>();
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedStageStyle {
    pub fill_rgba: [u8; 4],
    pub grid_rgba: [u8; 4],
    pub grid_spacing: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExplodedWireframeConfig {
    pub enabled: bool,
    pub regular_rgba: [u8; 4],
    pub zband_boundary_rgba: [u8; 4],
    pub stroke_width: f32,
    pub zband_boundary_layers: Vec<u16>,
}

impl Default for ExplodedWireframeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            regular_rgba: [0, 0, 0, 0],
            zband_boundary_rgba: [0, 0, 0, 0],
            stroke_width: 1.0,
            zband_boundary_layers: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExplodedViewConfig {
    pub view_proj: [[f32; 4]; 4],
    pub cam_pos: [f32; 3],
    pub z_spacing: f32,
    pub dist_quant_scale: f32,
    pub flags: u32,
    pub visible_layer_min: u32,
    pub visible_layer_max: u32,
    pub exploded_3d_count: Option<u32>,
    pub host_content_vp: Option<[f32; 4]>,
    pub layer_table: Vec<u32>,
    pub backdrop_layers: Vec<u16>,
    pub freeze_custom_viewports: bool,
    pub stage_style: Option<ExplodedStageStyle>,
    pub wireframe: Option<ExplodedWireframeConfig>,
}

impl Default for ExplodedViewConfig {
    fn default() -> Self {
        Self {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            cam_pos: [0.0, 0.0, 1000.0],
            z_spacing: 24.0,
            dist_quant_scale: 0.0,
            flags: 0,
            visible_layer_min: 0,
            visible_layer_max: u32::MAX,
            exploded_3d_count: None,
            host_content_vp: None,
            layer_table: Vec::new(),
            backdrop_layers: Vec::new(),
            freeze_custom_viewports: false,
            stage_style: None,
            wireframe: None,
        }
    }
}

#[inline]
#[must_use]
pub const fn pack_exploded_layer_entry(layer: u16, node_flags: u16) -> u32 {
    (layer as u32) | ((node_flags as u32) << 16)
}

#[must_use]
pub fn build_fallback_layer_table(primitives: &[GpuPrimitiveInstance]) -> Vec<u32> {
    if primitives.is_empty() {
        return Vec::new();
    }
    let mut unique_z: Vec<u16> = primitives
        .iter()
        .map(|p| (p.z_and_opacity >> 16) as u16)
        .collect();
    unique_z.sort_unstable();
    unique_z.dedup();

    primitives
        .iter()
        .map(|p| {
            let z16 = (p.z_and_opacity >> 16) as u16;
            let rank = unique_z
                .binary_search(&z16)
                .unwrap_or(0)
                .min(u16::MAX as usize) as u16;
            pack_exploded_layer_entry(rank, 0)
        })
        .collect()
}

pub(crate) fn resolve_layer_table_into(
    primitives: &[GpuPrimitiveInstance],
    explicit: &[u32],
    out: &mut Vec<u32>,
) {
    out.clear();
    if primitives.is_empty() {
        return;
    }
    if explicit.is_empty() {
        let mut unique_z: Vec<u16> = primitives
            .iter()
            .map(|p| (p.z_and_opacity >> 16) as u16)
            .collect();
        unique_z.sort_unstable();
        unique_z.dedup();
        out.reserve(primitives.len());
        for p in primitives {
            let z16 = (p.z_and_opacity >> 16) as u16;
            let rank = unique_z
                .binary_search(&z16)
                .unwrap_or(0)
                .min(u16::MAX as usize) as u16;
            out.push(pack_exploded_layer_entry(rank, 0));
        }
    } else {
        out.reserve(primitives.len());
        let copy_len = explicit.len().min(primitives.len());
        out.extend_from_slice(&explicit[..copy_len]);
        if copy_len < primitives.len() {
            let last = explicit.last().copied().unwrap_or(0);
            out.resize(primitives.len(), last);
        }
    }
}

#[must_use]
pub fn compute_auto_dist_quant_scale(cam_pos_z: f32, max_layer: u16, z_spacing: f32) -> f32 {
    let z_max = f32::from(max_layer) * z_spacing.max(0.0);
    let max_dz = cam_pos_z.abs().max((cam_pos_z - z_max).abs()).max(z_max) + 64.0;
    (65_000.0 / max_dz.max(1.0)).clamp(1e-3, 1024.0)
}

pub fn compute_host_scissor(
    host_content_vp: Option<[f32; 4]>,
    dpi_scale: f32,
    target_extent: (u32, u32),
) -> vk::Rect2D {
    let (target_w, target_h) = target_extent;
    let Some([x, y, w, h]) = host_content_vp else {
        return vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: target_w,
                height: target_h,
            },
        };
    };
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let max_w = target_w as f32;
    let max_h = target_h as f32;
    let x0 = (x * scale).floor().clamp(0.0, max_w) as i32;
    let y0 = (y * scale).floor().clamp(0.0, max_h) as i32;
    let x1 = ((x + w.max(0.0)) * scale).ceil().clamp(0.0, max_w) as i32;
    let y1 = ((y + h.max(0.0)) * scale).ceil().clamp(0.0, max_h) as i32;
    vk::Rect2D {
        offset: vk::Offset2D { x: x0, y: y0 },
        extent: vk::Extent2D {
            width: (x1 - x0).max(0) as u32,
            height: (y1 - y0).max(0) as u32,
        },
    }
}

#[must_use]
pub fn degrade_backdrop_to_proxy(req: &BackdropRequest, dpi_scale: f32) -> GpuPrimitiveInstance {
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let inv_scale = 1.0 / scale;
    let logical_pos = [req.rect[0] * inv_scale, req.rect[1] * inv_scale];
    let logical_size = [
        (req.rect[2] * inv_scale).max(0.0),
        (req.rect[3] * inv_scale).max(0.0),
    ];
    let logical_radii = [
        (req.corner_radii[0] * inv_scale).max(0.0),
        (req.corner_radii[1] * inv_scale).max(0.0),
        (req.corner_radii[2] * inv_scale).max(0.0),
        (req.corner_radii[3] * inv_scale).max(0.0),
    ];

    let tint_op = if req.tint_color[3].is_finite() {
        req.tint_color[3].clamp(0.0, 1.0)
    } else {
        0.0
    };
    let lum_op = if req.luminosity_opacity.is_finite() {
        req.luminosity_opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fade = if req.fade_opacity.is_finite() {
        req.fade_opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let tint_luma = 0.299 * req.tint_color[0].clamp(0.0, 1.0)
        + 0.587 * req.tint_color[1].clamp(0.0, 1.0)
        + 0.114 * req.tint_color[2].clamp(0.0, 1.0);
    let min_translucent_alpha = if tint_luma > 0.5 { 0.44 } else { 0.32 };
    let eff_alpha = (tint_op + lum_op * 0.25).clamp(min_translucent_alpha, 0.84) * fade;

    let to_u8 = |v: f32| -> u8 {
        if v.is_finite() {
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    };
    let packed_fill = pack_rgba8([
        to_u8(req.tint_color[0]),
        to_u8(req.tint_color[1]),
        to_u8(req.tint_color[2]),
        255,
    ]);
    let flags = PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits();
    let corner_n = if req.corner_n.is_finite() && req.corner_n > 0.0 {
        req.corner_n
    } else {
        unbound_math::corner::CORNER_N_ROUND
    };

    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: logical_pos,
        size: logical_size,
        corner_radii: unbound_math::f16::pack_radii(logical_radii),
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: packed_fill,
        border_token_or_tex: 0,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            flags,
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(req.split_z, eff_alpha),
        extra_payload_idx: 0,
    }
    .with_corner_n(corner_n)
}

#[must_use]
pub fn resolve_backdrop_layer(
    req: &BackdropRequest,
    explicit_layer: Option<u16>,
    host_primitives: &[GpuPrimitiveInstance],
    host_layers: &[u32],
) -> u16 {
    if let Some(layer) = explicit_layer {
        return layer;
    }
    let mut best_layer = 0u16;
    let mut matched_any = false;
    for (prim, &entry) in host_primitives.iter().zip(host_layers.iter()) {
        let z16 = (prim.z_and_opacity >> 16) as u16;
        let layer = (entry & 0xFFFF) as u16;
        if z16 <= req.split_z && (!matched_any || layer >= best_layer) {
            best_layer = layer;
            matched_any = true;
        }
    }
    best_layer
}

#[must_use]
pub fn build_stage_primitives(
    style: &ExplodedStageStyle,
    host_content_vp: Option<[f32; 4]>,
    viewport_phys: (f32, f32),
    dpi_scale: f32,
    payload_base: u32,
) -> (Vec<GpuPrimitiveInstance>, Vec<GpuPayload>) {
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let [x, y, w, h] =
        host_content_vp.unwrap_or([0.0, 0.0, viewport_phys.0 / scale, viewport_phys.1 / scale]);
    let mut prims = Vec::with_capacity(2);
    let mut payloads = Vec::with_capacity(1);

    if style.fill_rgba[3] > 0 {
        let packed_fill = pack_rgba8(style.fill_rgba);
        let flags = PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits();
        prims.push(GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w.max(0.0), h.max(0.0)],
            corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: packed_fill,
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                flags,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(0, 1.0),
            extra_payload_idx: 0,
        });
    }

    if style.grid_rgba[3] > 0 {
        let spacing = if style.grid_spacing.is_finite() && style.grid_spacing >= 4.0 {
            style.grid_spacing
        } else {
            24.0
        };
        let packed_grid = pack_rgba8(style.grid_rgba);
        payloads.push(GpuPayload {
            p0: [0.0, 0.0],
            p1: [spacing, 0.0],
            p2: [2.0, 0.0],
            line_width: 0.0,
            extra: packed_grid,
            flags: 0,
            _reserved: [1, 0, 0],
        });
        let flags = PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits();
        prims.push(GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w.max(0.0), h.max(0.0)],
            corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: 0,
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::ProceduralGrid,
                BlendMode::Normal,
                flags,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
            extra_payload_idx: payload_base,
        });
    }

    (prims, payloads)
}

#[must_use]
pub fn build_layer_wireframes(
    wireframe: &ExplodedWireframeConfig,
    host_layers: &[u32],
    visible_min: u32,
    visible_max: u32,
    host_content_vp: Option<[f32; 4]>,
    viewport_phys: (f32, f32),
    dpi_scale: f32,
) -> (Vec<GpuPrimitiveInstance>, Vec<u32>) {
    if !wireframe.enabled {
        return (Vec::new(), Vec::new());
    }
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let [x, y, w, h] =
        host_content_vp.unwrap_or([0.0, 0.0, viewport_phys.0 / scale, viewport_phys.1 / scale]);
    if w <= 0.0 || h <= 0.0 {
        return (Vec::new(), Vec::new());
    }

    let mut active_layers = BTreeSet::new();
    for &entry in host_layers {
        let layer = entry & 0xFFFF;
        let node_flags = (entry >> 16) & 0xFFFF;
        if (node_flags & EXPLODED_NODE_FLAG_HIDDEN) == 0
            && layer >= visible_min
            && layer <= visible_max
        {
            active_layers.insert(layer as u16);
        }
    }

    let stroke_w = if wireframe.stroke_width.is_finite() && wireframe.stroke_width > 0.0 {
        wireframe.stroke_width
    } else {
        1.0
    };
    let border_bits = unbound_math::f16::f32_to_f16(stroke_w);
    let flags = PrimFlags::with_sub(SubElement::Border, PrimFlags::DIRECT_RGBA_BORDER).bits();

    let mut prims = Vec::with_capacity(active_layers.len());
    let mut layers = Vec::with_capacity(active_layers.len());
    for layer in active_layers {
        let is_zband = wireframe.zband_boundary_layers.contains(&layer);
        let rgba = if is_zband {
            wireframe.zband_boundary_rgba
        } else {
            wireframe.regular_rgba
        };
        if rgba[3] == 0 {
            continue;
        }
        let packed_border = pack_rgba8(rgba);
        prims.push(GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w, h],
            corner_radii: unbound_math::f16::pack_radii([0.0; 4]),
            border_width: border_bits,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: 0,
            border_token_or_tex: packed_border,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Stroke,
                BlendMode::Normal,
                flags,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(u16::MAX, 1.0),
            extra_payload_idx: 0,
        });
        layers.push(pack_exploded_layer_entry(layer, 0));
    }

    (prims, layers)
}

#[inline]
fn vec3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn vec3_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn vec3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn vec3_normalize(v: [f32; 3]) -> [f32; 3] {
    let len = vec3_dot(v, v).sqrt();
    if len <= 1e-8 {
        [0.0, 0.0, -1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

#[must_use]
pub fn exploded_orbit_eye(
    target: [f32; 3],
    yaw_rad: f32,
    pitch_rad: f32,
    distance: f32,
) -> [f32; 3] {
    let cp = pitch_rad.cos();
    let sp = pitch_rad.sin();
    let sy = yaw_rad.sin();
    let cy = yaw_rad.cos();
    [
        target[0] + distance * sy * cp,
        target[1] - distance * sp,
        target[2] + distance * cy * cp,
    ]
}

#[must_use]
pub fn exploded_perspective_view_proj(
    eye: [f32; 3],
    target: [f32; 3],
    fov_y_rad: f32,
    aspect: f32,
    near: f32,
    far: f32,
) -> [[f32; 4]; 4] {
    let f = vec3_normalize(vec3_sub(target, eye));
    let world_up = [0.0, -1.0, 0.0];
    let r = vec3_normalize(vec3_cross(world_up, f));
    let d = vec3_cross(r, f);

    let focal_y = 1.0 / (fov_y_rad * 0.5).tan().max(1e-5);
    let focal_x = focal_y / aspect.max(1e-5);
    let span = (far - near).max(1e-4);
    let z_a = -near / span;
    let z_b = (far * near) / span;

    let tx = -vec3_dot(r, eye);
    let ty = -vec3_dot(d, eye);
    let tz = -vec3_dot(f, eye);

    [
        [focal_x * r[0], focal_y * d[0], z_a * f[0], f[0]],
        [focal_x * r[1], focal_y * d[1], z_a * f[1], f[1]],
        [focal_x * r[2], focal_y * d[2], z_a * f[2], f[2]],
        [focal_x * tx, focal_y * ty, z_a * tz + z_b, tz],
    ]
}

#[must_use]
pub fn exploded_ortho_view_proj(
    eye: [f32; 3],
    target: [f32; 3],
    half_height: f32,
    aspect: f32,
    near: f32,
    far: f32,
) -> [[f32; 4]; 4] {
    let f = vec3_normalize(vec3_sub(target, eye));
    let world_up = [0.0, -1.0, 0.0];
    let r = vec3_normalize(vec3_cross(world_up, f));
    let d = vec3_cross(r, f);

    let inv_hh = 1.0 / half_height.max(1e-4);
    let inv_hw = inv_hh / aspect.max(1e-5);
    let span = (far - near).max(1e-4);
    let z_scale = -1.0 / span;
    let z_bias = far / span;

    let tx = -vec3_dot(r, eye);
    let ty = -vec3_dot(d, eye);
    let tz = -vec3_dot(f, eye);

    [
        [inv_hw * r[0], inv_hh * d[0], z_scale * f[0], 0.0],
        [inv_hw * r[1], inv_hh * d[1], z_scale * f[1], 0.0],
        [inv_hw * r[2], inv_hh * d[2], z_scale * f[2], 0.0],
        [inv_hw * tx, inv_hh * ty, z_scale * tz + z_bias, 1.0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    fn mul_mat4_vec4(m: [[f32; 4]; 4], v: [f32; 4]) -> [f32; 4] {
        [
            m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2] + m[3][0] * v[3],
            m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2] + m[3][1] * v[3],
            m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2] + m[3][2] * v[3],
            m[0][3] * v[0] + m[1][3] * v[1] + m[2][3] * v[2] + m[3][3] * v[3],
        ]
    }

    #[test]
    fn exploded_params_std430_layout_matches_glsl() {
        assert_eq!(core::mem::size_of::<GpuExplodedViewParams>(), 128);
        assert_eq!(offset_of!(GpuExplodedViewParams, view_proj), 0);
        assert_eq!(offset_of!(GpuExplodedViewParams, cam_pos), 64);
        assert_eq!(offset_of!(GpuExplodedViewParams, z_spacing), 76);
        assert_eq!(offset_of!(GpuExplodedViewParams, dist_quant_scale), 80);
        assert_eq!(offset_of!(GpuExplodedViewParams, flags), 84);
        assert_eq!(offset_of!(GpuExplodedViewParams, visible_layer_min), 88);
        assert_eq!(offset_of!(GpuExplodedViewParams, visible_layer_max), 92);
        assert_eq!(offset_of!(GpuExplodedViewParams, layer_table_bda), 96);
        assert_eq!(offset_of!(GpuExplodedViewParams, layer_table_len), 104);
        assert_eq!(offset_of!(GpuExplodedViewParams, prim_base_index), 108);
        assert_eq!(offset_of!(GpuExplodedViewParams, reserved), 112);
    }

    #[test]
    fn fallback_layer_table_ranks_distinct_z16_densely() {
        let p0 = GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(500, 1.0),
            ..Default::default()
        };
        let p1 = GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
            ..Default::default()
        };
        let p2 = GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(500, 1.0),
            ..Default::default()
        };
        let p3 = GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(250, 1.0),
            ..Default::default()
        };

        let table = build_fallback_layer_table(&[p0, p1, p2, p3]);
        assert_eq!(table, vec![2, 0, 2, 1]);
    }

    #[test]
    fn host_scissor_outward_rounds_under_fractional_dpi() {
        let rect = compute_host_scissor(Some([10.2, 20.2, 100.2, 80.2]), 1.25, (300, 300));
        assert_eq!(rect.offset.x, 12);
        assert_eq!(rect.offset.y, 25);
        assert_eq!(rect.extent.width, 126);
        assert_eq!(rect.extent.height, 101);
    }

    #[test]
    fn perspective_and_ortho_preserve_reverse_z_convention() {
        let near = 10.0_f32;
        let far = 2000.0_f32;
        let eye = [0.0, 0.0, 500.0];
        let target = [0.0, 0.0, 0.0];

        let persp = exploded_perspective_view_proj(
            eye,
            target,
            35.0_f32.to_radians(),
            16.0 / 9.0,
            near,
            far,
        );
        let p_near = mul_mat4_vec4(persp, [0.0, 0.0, eye[2] - near, 1.0]);
        let p_far = mul_mat4_vec4(persp, [0.0, 0.0, eye[2] - far, 1.0]);
        assert!((p_near[2] / p_near[3] - 1.0).abs() < 1e-4);
        assert!((p_far[2] / p_far[3] - 0.0).abs() < 1e-4);

        let ortho = exploded_ortho_view_proj(eye, target, 200.0, 16.0 / 9.0, near, far);
        let o_near = mul_mat4_vec4(ortho, [0.0, 0.0, eye[2] - near, 1.0]);
        let o_far = mul_mat4_vec4(ortho, [0.0, 0.0, eye[2] - far, 1.0]);
        assert!((o_near[2] / o_near[3] - 1.0).abs() < 1e-4);
        assert!((o_far[2] / o_far[3] - 0.0).abs() < 1e-4);
    }
}
