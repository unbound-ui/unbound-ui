// ---------------------------------------------------------------------------
// 爆炸视图 3D 视锥剔除、层范围过滤与 64 位距离+层内序排序键生成（Slang 迁移版）。
//
// 严格复用既有 128B PushConstants（通过 `scratch_bda4` 传入 `ExplodedViewParams` BDA），
// 构造完整 64 位排序键：
//   [63..48: dist_key 16 | 47..32: z16_eff 16 | 31..29: sub_eff 3 | 28..0: order_eff 29]
// 保证 360° 正反视角与层间穿行下所有半透明图元、阴影、字形与 1px AA 边缘均严格按
// Painter's Order 由远及近混合，且永不与 `SENTINEL (0xFFFFFFFFFFFFFFFF)` 冲突。
// ---------------------------------------------------------------------------

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    uint i = tid.x;
    if (i >= pc.prim_count) {
        return;
    }

    ExplodedViewParams ep = load_exploded_params(pc.scratch_bda4);

    // 读取独立紧凑层级侧表（低 16 位为 layer_index，高 16 位为 node_flags）。
    uint layer_entry = 0u;
    uint table_idx = ep.prim_base_index + i;
    if (ep.layer_table_bda != 0ull && table_idx < ep.layer_table_len) {
        layer_entry = load_exploded_layer(ep.layer_table_bda, table_idx);
    }
    uint layer_idx = layer_entry & 0xFFFFu;
    uint node_flags = (layer_entry >> 16) & 0xFFFFu;

    // 层范围过滤与单图元隐藏标记剔除。
    if (layer_idx < ep.visible_layer_min
        || layer_idx > ep.visible_layer_max
        || (node_flags & EXPLODED_NODE_FLAG_HIDDEN) != 0u) {
        return;
    }

    Prim p = load_prim(pc.primitives_bda, i);

    bool hide_shadows = (ep.flags & EXPLODED_FLAG_HIDE_SHADOWS) != 0u;
    float shadow = hide_shadows ? 0.0 : unpack_shadow(p.border_and_shadow);
    float aa_pad = 2.0;
    float pad = shadow > 0.0 ? max(shadow * 3.0, aa_pad) : aa_pad;

    Transform t = load_transform(pc.transforms_bda, p.transform_idx & TRANSFORM_INDEX_MASK);
    float2 trans = t.translation;

    float2 chunk_base = float2(p.chunk_id - pc.camera_chunk) * CHUNK_SIZE;
    float2 lo = float2(-pad);
    float2 hi = p.size + float2(pad);
    float2 eff_origin = chunk_base + (apply_linear2x2(t.linear, p.local_pos) + trans);
    float2 c0 = eff_origin + apply_linear2x2(t.linear, float2(lo.x, lo.y));
    float2 c1 = eff_origin + apply_linear2x2(t.linear, float2(hi.x, lo.y));
    float2 c2 = eff_origin + apply_linear2x2(t.linear, float2(lo.x, hi.y));
    float2 c3 = eff_origin + apply_linear2x2(t.linear, float2(hi.x, hi.y));

    // 2D 平面裁剪盒快速剔除（chunk 局部空间）。
    if (p.clip_idx != CLIP_NONE) {
        ClipNode c = load_clip(pc.clips_bda, p.clip_idx);
        float2 aabb_lo = min(min(c0, c1), min(c2, c3)) - chunk_base;
        float2 aabb_hi = max(max(c0, c1), max(c2, c3)) - chunk_base;
        if (aabb_lo.x >= c.aabb.z || aabb_hi.x <= c.aabb.x ||
            aabb_lo.y >= c.aabb.w || aabb_hi.y <= c.aabb.y) {
            return;
        }
    }

    uint z16 = p.z_opacity >> 16;
    float z_world = float(layer_idx) * ep.z_spacing + float(z16) * 1e-5;

    // 齐次裁剪空间 6 平面视锥相交测试（兼容 Reverse-Z 与任意 w 符号，避免近平面翻转误剔）。
    float4 h0 = mul(ep.view_proj, float4(c0, z_world, 1.0));
    float4 h1 = mul(ep.view_proj, float4(c1, z_world, 1.0));
    float4 h2 = mul(ep.view_proj, float4(c2, z_world, 1.0));
    float4 h3 = mul(ep.view_proj, float4(c3, z_world, 1.0));

    bool out_left   = (h0.x + h0.w < 0.0) && (h1.x + h1.w < 0.0) && (h2.x + h2.w < 0.0) && (h3.x + h3.w < 0.0);
    bool out_right  = (h0.w - h0.x < 0.0) && (h1.w - h1.x < 0.0) && (h2.w - h2.x < 0.0) && (h3.w - h3.x < 0.0);
    bool out_top    = (h0.y + h0.w < 0.0) && (h1.y + h1.w < 0.0) && (h2.y + h2.w < 0.0) && (h3.y + h3.w < 0.0);
    bool out_bottom = (h0.w - h0.y < 0.0) && (h1.w - h1.y < 0.0) && (h2.w - h2.y < 0.0) && (h3.w - h3.y < 0.0);
    bool out_far    = (h0.z < 0.0) && (h1.z < 0.0) && (h2.z < 0.0) && (h3.z < 0.0);
    bool out_near   = (h0.w - h0.z < 0.0) && (h1.w - h1.z < 0.0) && (h2.w - h2.z < 0.0) && (h3.w - h3.z < 0.0);
    if (out_left || out_right || out_top || out_bottom || out_far || out_near) {
        return;
    }

    // 完整 64 位排序键：[63..48: dist_key 16 | 47..32: z16_eff 16 | 31..29: sub_eff 3 | 28..0: order_eff 29]。
    // 限制 dist_key <= 0xFFFE，保证永不与哨兵 0xFFFFFFFFFFFFFFFF 冲突。
    float dz = abs(z_world - ep.cam_pos.z);
    uint dist_q = min(uint(dz * ep.dist_quant_scale + 0.5), 0xFFFEu);
    uint dist_key = 0xFFFEu - dist_q;

    bool back_view = ((ep.flags & EXPLODED_FLAG_BACK_FACE_VIEW) != 0u) || (ep.cam_pos.z < z_world);
    uint sub = (p.type_flags >> 16) & 0x7u;
    uint order = min(i, 0x1FFFFFFFu);

    uint z16_eff = back_view ? (0xFFFFu - z16) : z16;
    uint sub_eff = back_view ? (7u - sub) : sub;
    uint order_eff = back_view ? (0x1FFFFFFFu - order) : order;

    uint64_t key = (uint64_t(dist_key) << 48)
        | (uint64_t(z16_eff) << 32)
        | (uint64_t(sub_eff) << 29)
        | uint64_t(order_eff);

    U32DevicePtr cursor = U32DevicePtr(pc.scratch_bda2);
    uint slot = 0u;
    InterlockedAdd(cursor[0], 1u, slot);

    U64DevicePtr(pc.scratch_bda)[slot] = key;
    U32DevicePtr(pc.scratch_bda3)[slot] = i;
}
