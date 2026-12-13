#version 460
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_shader_explicit_arithmetic_types_int64 : require
#extension GL_EXT_nonuniform_qualifier : require

// ---------------------------------------------------------------------------
// 爆炸视图真 3D 透视 Uber 顶点着色器。
//
// 相对 2D `uber.vert` 的核心改造：
//   1. 通过图形 Pass 空闲的 `pc.scratch_bda`（偏移 88）读取 `ExplodedViewParamsBuf`；
//   2. 直接在 2D UI 平面构造图元四角并乘 `view_proj` 投影至 `z = layer * z_spacing + z_epsilon`；
//   3. 移除 2D 屏幕 AABB 反算 `inv_m` 与整数物理像素网格对齐，消除 3D 旋转抖动；
//   4. 取消 `v_local`/`v_rel` 的 `noperspective`，启用硬件透视校正插值；
//   5. 轴对齐裁剪图元在 3D 投影前于 2D 平面做 AABB 夹紧，并对无阴影非字形图元施加微小外扩余量。
// ---------------------------------------------------------------------------

#include "common.glsl"

layout(set = 0, binding = 2, std430) readonly buffer SortedIndices {
    uint indices[];
} u_sorted;

layout(location = 0) out vec2 v_local;
layout(location = 1) out vec2 v_rel;
layout(location = 2) flat out vec2 v_size;
layout(location = 3) flat out vec4 v_radii;
layout(location = 4) flat out vec2 v_border_pad;
layout(location = 5) flat out uvec4 v_tokens;
layout(location = 6) flat out float v_opacity;
layout(location = 7) flat out float v_shadow;
layout(location = 8) flat out uvec2 v_misc;
layout(location = 9) flat out vec2 v_chunk_base;

void emit_degenerate(vec2 chunk_base) {
    gl_Position = vec4(0.0);
    v_local = vec2(0.0);
    v_rel = vec2(0.0);
    v_size = vec2(0.0);
    v_radii = vec4(0.0);
    v_border_pad = vec2(0.0);
    v_tokens = uvec4(0u);
    v_opacity = 0.0;
    v_shadow = 0.0;
    v_misc = uvec2(0u);
    v_chunk_base = chunk_base;
}

void main() {
    PrimBuf prims = PrimBuf(pc.primitives_bda);
    TransformBuf transforms = TransformBuf(pc.transforms_bda);
    ClipBuf clips = ClipBuf(pc.clips_bda);
    ExplodedViewParams ep = ExplodedViewParamsBuf(pc.scratch_bda).params;

    uint prim_index = u_sorted.indices[gl_InstanceIndex];
    Prim p = prims.p[prim_index];

    uint layer_entry = 0u;
    uint table_idx = ep.prim_base_index + prim_index;
    if (ep.layer_table_bda != 0ul && table_idx < ep.layer_table_len) {
        layer_entry = ExplodedLayerBuf(ep.layer_table_bda).layers[table_idx];
    }
    uint layer_idx = layer_entry & 0xFFFFu;

    vec2 chunk_base = vec2(p.chunk_id - pc.camera_chunk) * CHUNK_SIZE - pc.camera_local;

    Transform t = transforms.t[p.transform_idx & TRANSFORM_INDEX_MASK];
    mat2 m = mat2(t.linear.x, t.linear.y, t.linear.z, t.linear.w);
    vec2 trans = t.translation;

    bool hide_shadows = (ep.flags & EXPLODED_FLAG_HIDE_SHADOWS) != 0u;
    float shadow_blur = hide_shadows ? 0.0 : unpack_shadow(p.border_and_shadow);

    uint prim_type = p.type_flags & 0xFFu;
    bool is_glyph = prim_type == PRIM_GLYPH || prim_type == PRIM_GLYPH_COLOR;
    // 无阴影非字形图元施加微小外扩余量，使 3D 倾斜硬多边形边缘落在 SDF 零覆盖区外，获得平滑抗锯齿。
    float aa_pad = is_glyph ? 0.0 : 1.5;
    float pad = shadow_blur > 0.0 ? max(shadow_blur * 3.0, aa_pad) : aa_pad;

    vec2 eff_origin = chunk_base + (m * p.local_pos + trans);
    vec2 eff_size = p.size;

    vec2 lo = vec2(-pad);
    vec2 hi = eff_size + vec2(pad);

    // 轴对齐图元在 3D 投影前做 2D 平面 AABB 夹紧（留 1.0 逻辑像素余量供片元解析 SDF 抗锯齿裁剪）。
    bool axis_aligned = abs(m[0][1]) < 1e-5 && abs(m[1][0]) < 1e-5
                      && m[0][0] > 1e-5 && m[1][1] > 1e-5;
    if (p.clip_idx != CLIP_NONE && axis_aligned) {
        ClipNode c = clips.c[p.clip_idx];
        vec2 clip_min_rel = chunk_base + c.aabb.xy;
        vec2 clip_max_rel = chunk_base + c.aabb.zw;
        if (clip_min_rel.x >= clip_max_rel.x || clip_min_rel.y >= clip_max_rel.y) {
            emit_degenerate(chunk_base);
            return;
        }
        vec2 scale_xy = vec2(m[0][0], m[1][1]);
        vec2 quad_min_rel = eff_origin + scale_xy * lo;
        vec2 quad_max_rel = eff_origin + scale_xy * hi;
        vec2 clamped_min = max(quad_min_rel, clip_min_rel - vec2(1.0));
        vec2 clamped_max = min(quad_max_rel, clip_max_rel + vec2(1.0));
        if (clamped_min.x >= clamped_max.x || clamped_min.y >= clamped_max.y) {
            emit_degenerate(chunk_base);
            return;
        }
        lo = (clamped_min - eff_origin) / scale_xy;
        hi = (clamped_max - eff_origin) / scale_xy;
    }

    vec2 uv = vec2(float(gl_VertexIndex & 1u), float((gl_VertexIndex >> 1u) & 1u));
    vec2 local_corner = mix(lo, hi, uv);
    vec2 rel_corner = eff_origin + m * local_corner;

    uint z16 = p.z_opacity >> 16;
    float z_world = float(layer_idx) * ep.z_spacing + float(z16) * 1e-5;

    v_local = local_corner;
    v_rel = rel_corner;
    v_size = eff_size;
    v_radii = unpack_radii(p.radii_packed);
    // 3D 透视下跳过 2D 整数物理像素边框对齐，直接使用原始逻辑边框宽度。
    v_border_pad = vec2(unpack_border(p.border_and_shadow), pad);
    v_tokens = uvec4(p.fill, p.border_or_tex, p.type_flags, p.clip_idx);
    v_opacity = unpack_opacity(p.z_opacity);
    v_shadow = shadow_blur;
    v_misc = uvec2(p.extra_payload_idx, z16);
    v_chunk_base = chunk_base;

    gl_Position = ep.view_proj * vec4(rel_corner, z_world, 1.0);
}
