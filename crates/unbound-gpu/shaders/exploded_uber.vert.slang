// ---------------------------------------------------------------------------
// 爆炸视图真 3D 透视 Uber 顶点着色器（Slang 迁移版）。
//
// 相对 2D `uber.vert.slang` 的核心改造：
//   1. 通过图形 Pass 空闲的 `pc.scratch_bda`（偏移 88）读取 `ExplodedViewParams`；
//   2. 直接在 2D UI 平面构造图元四角并乘 `view_proj` 投影至 `z = layer * z_spacing + z_epsilon`；
//   3. 移除 2D 屏幕 AABB 反算 `inv_m` 与整数物理像素网格对齐，消除 3D 旋转抖动；
//   4. 取消 `v_local`/`v_rel` 的 `noperspective`，启用硬件透视校正插值；
//   5. 轴对齐裁剪图元在 3D 投影前于 2D 平面做 AABB 夹紧，并对无阴影非字形图元施加微小外扩余量。
// ---------------------------------------------------------------------------

import common;

[[vk::binding(2, 0)]]
StructuredBuffer<uint> u_sorted;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

struct VertOut {
    float4 position : SV_Position;
    [[vk::location(0)]] float2 v_local : TEXCOORD0;
    [[vk::location(1)]] float2 v_rel : TEXCOORD1;
    [[vk::location(2)]] nointerpolation float2 v_size : TEXCOORD2;
    [[vk::location(3)]] nointerpolation float4 v_radii : TEXCOORD3;
    [[vk::location(4)]] nointerpolation float2 v_border_pad : TEXCOORD4;
    [[vk::location(5)]] nointerpolation uint4 v_tokens : TEXCOORD5;
    [[vk::location(6)]] nointerpolation float v_opacity : TEXCOORD6;
    [[vk::location(7)]] nointerpolation float v_shadow : TEXCOORD7;
    [[vk::location(8)]] nointerpolation uint2 v_misc : TEXCOORD8;
    [[vk::location(9)]] nointerpolation float2 v_chunk_base : TEXCOORD9;
};

VertOut make_degenerate(float2 chunk_base) {
    VertOut o;
    o.position = float4(0.0);
    o.v_local = float2(0.0);
    o.v_rel = float2(0.0);
    o.v_size = float2(0.0);
    o.v_radii = float4(0.0);
    o.v_border_pad = float2(0.0);
    o.v_tokens = uint4(0u);
    o.v_opacity = 0.0;
    o.v_shadow = 0.0;
    o.v_misc = uint2(0u);
    o.v_chunk_base = chunk_base;
    return o;
}

[shader("vertex")]
VertOut main(uint vertex_id : SV_VulkanVertexID, uint instance_id : SV_VulkanInstanceID) {
    ExplodedViewParams ep = load_exploded_params(pc.scratch_bda);

    uint prim_index = u_sorted[instance_id];
    Prim p = load_prim(pc.primitives_bda, prim_index);

    uint layer_entry = 0u;
    uint table_idx = ep.prim_base_index + prim_index;
    if (ep.layer_table_bda != 0ull && table_idx < ep.layer_table_len) {
        layer_entry = load_exploded_layer(ep.layer_table_bda, table_idx);
    }
    uint layer_idx = layer_entry & 0xFFFFu;

    float2 chunk_base = float2(p.chunk_id - pc.camera_chunk) * CHUNK_SIZE;

    Transform t = load_transform(pc.transforms_bda, p.transform_idx & TRANSFORM_INDEX_MASK);
    float2 trans = t.translation;

    bool hide_shadows = (ep.flags & EXPLODED_FLAG_HIDE_SHADOWS) != 0u;
    float shadow_blur = hide_shadows ? 0.0 : unpack_shadow(p.border_and_shadow);

    uint prim_type = p.type_flags & 0xFFu;
    bool is_glyph = prim_type == PRIM_GLYPH || prim_type == PRIM_GLYPH_COLOR;
    // 无阴影非字形图元施加微小外扩余量，使 3D 倾斜硬多边形边缘落在 SDF 零覆盖区外，获得平滑抗锯齿。
    float aa_pad = is_glyph ? 0.0 : 1.5;
    float pad = shadow_blur > 0.0 ? max(shadow_blur * 3.0, aa_pad) : aa_pad;

    float2 eff_origin = chunk_base + (apply_linear2x2(t.linear, p.local_pos) + trans);
    float2 eff_size = p.size;

    float2 lo = float2(-pad);
    float2 hi = eff_size + float2(pad);

    // 轴对齐图元在 3D 投影前做 2D 平面 AABB 夹紧（留 1.0 逻辑像素余量供片元解析 SDF 抗锯齿裁剪）。
    bool axis_aligned = abs(t.linear.y) < 1e-5 && abs(t.linear.z) < 1e-5
                      && t.linear.x > 1e-5 && t.linear.w > 1e-5;
    if (p.clip_idx != CLIP_NONE && axis_aligned) {
        ClipNode c = load_clip(pc.clips_bda, p.clip_idx);
        float2 clip_min_rel = chunk_base + c.aabb.xy;
        float2 clip_max_rel = chunk_base + c.aabb.zw;
        if (clip_min_rel.x >= clip_max_rel.x || clip_min_rel.y >= clip_max_rel.y) {
            return make_degenerate(chunk_base);
        }
        float2 scale_xy = float2(t.linear.x, t.linear.w);
        float2 quad_min_rel = eff_origin + scale_xy * lo;
        float2 quad_max_rel = eff_origin + scale_xy * hi;
        float2 clamped_min = max(quad_min_rel, clip_min_rel - float2(1.0));
        float2 clamped_max = min(quad_max_rel, clip_max_rel + float2(1.0));
        if (clamped_min.x >= clamped_max.x || clamped_min.y >= clamped_max.y) {
            return make_degenerate(chunk_base);
        }
        lo = (clamped_min - eff_origin) / scale_xy;
        hi = (clamped_max - eff_origin) / scale_xy;
    }

    float2 uv = float2(float(vertex_id & 1u), float((vertex_id >> 1u) & 1u));
    float2 local_corner = lerp(lo, hi, uv);
    float2 rel_corner = eff_origin + apply_linear2x2(t.linear, local_corner);

    uint z16 = p.z_opacity >> 16;
    float z_world = float(layer_idx) * ep.z_spacing + float(z16) * 1e-5;

    VertOut o;
    o.v_local = local_corner;
    o.v_rel = rel_corner;
    o.v_size = eff_size;
    o.v_radii = unpack_radii(p.radii_packed);
    // 3D 透视下跳过 2D 整数物理像素边框对齐，直接使用原始逻辑边框宽度。
    o.v_border_pad = float2(unpack_border(p.border_and_shadow), pad);
    o.v_tokens = uint4(p.fill, p.border_or_tex, p.type_flags, p.clip_idx);
    o.v_opacity = unpack_opacity(p.z_opacity);
    o.v_shadow = shadow_blur;
    o.v_misc = uint2(p.extra_payload_idx, z16);
    o.v_chunk_base = chunk_base;

    o.position = mul(ep.view_proj, float4(rel_corner, z_world, 1.0));
    return o;
}
