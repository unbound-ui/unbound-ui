// ---------------------------------------------------------------------------
// 阶段 2 — GPU 视口剔除与排序键生成（Slang 迁移版）。
//
// CPU 已通过松散四叉树剔除整块 chunk；本 Pass 执行逐图元精细测试：
//   * 相机相对 AABB 与视口相交测试，
//   * 裁剪矩形剔除，
//   * 小于 0.5px² 的亚像素剔除，
//   * 生成 64 位深度排序键（带宿主 Pass 传入的 layer/barrier/variant 前缀）。
//
// 输出为紧凑的 (key, index) 列表及 BDA 物理指针目标原子写游标。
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

    Prim p = load_prim(pc.primitives_bda, i);

    uint z16 = p.z_opacity >> 16;
    // 可选 Z 区间过滤：用于毛玻璃 Backdrop Pass 之前/之后分别绘制底层 UI 与浮层 Overlay。
    // `pc.digit` 为包含下界（非零时剔除 `z16 < pc.digit`）；
    // `pc.aux` 为排除上界（非零时剔除 `z16 >= pc.aux`）。
    if ((pc.digit != 0u && z16 < pc.digit) || (pc.aux != 0u && z16 >= pc.aux)) {
        return;
    }

    float shadow = unpack_shadow(p.border_and_shadow);
    float pad = shadow > 0.0 ? shadow * 3.0 : 0.0;

    // 必须应用图元变换：顶点着色器会通过该变换放置四边形，若仅用
    // 未变换的位置进行剔除，会误删旋转曲线或被动画移入屏幕的可见图元。
    Transform t = load_transform(pc.transforms_bda, p.transform_idx & TRANSFORM_INDEX_MASK);
    float2 trans = t.translation;

    float2 chunk_base = float2(p.chunk_id - pc.camera_chunk) * CHUNK_SIZE - pc.camera_local;

    float2 lo = float2(-pad);
    float2 hi = p.size + float2(pad);
    // 在 chunk 局部空间应用仿射变换，再叠加 chunk_base 转入相机相对空间。
    float2 eff_origin = chunk_base + (apply_linear2x2(t.linear, p.local_pos) + trans);
    float2 c0 = eff_origin + apply_linear2x2(t.linear, float2(lo.x, lo.y));
    float2 c1 = eff_origin + apply_linear2x2(t.linear, float2(hi.x, lo.y));
    float2 c2 = eff_origin + apply_linear2x2(t.linear, float2(lo.x, hi.y));
    float2 c3 = eff_origin + apply_linear2x2(t.linear, float2(hi.x, hi.y));

    float scale = pc.camera_zoom * pc.dpi_scale;
    float2 half_vp = pc.viewport_size * 0.5;
    float2 s0 = rel_to_screen(c0, scale, half_vp);
    float2 s1 = rel_to_screen(c1, scale, half_vp);
    float2 s2 = rel_to_screen(c2, scale, half_vp);
    float2 s3 = rel_to_screen(c3, scale, half_vp);
    float2 s_lo = min(min(s0, s1), min(s2, s3));
    float2 s_hi = max(max(s0, s1), max(s2, s3));

    // 视口剔除（包含 1px 抗锯齿外扩边缘）。
    if (s_hi.x < -1.0 || s_lo.x > pc.viewport_size.x + 1.0 ||
        s_hi.y < -1.0 || s_lo.y > pc.viewport_size.y + 1.0) {
        return;
    }

    // 可选物理像素脏区剔除：`pc.scratch_bda5` 非零时按小端 4×u16 打包 `[x0, y0, x1, y1]`。
    // 预留 2px 保守余量覆盖顶点着色器像素网格对齐偏移与边界抗锯齿出血，精确裁剪由硬件 scissor 保证。
    if (pc.scratch_bda5 != 0ull) {
        float dmg_x0 = float(uint(pc.scratch_bda5 & 0xFFFFull));
        float dmg_y0 = float(uint((pc.scratch_bda5 >> 16) & 0xFFFFull));
        float dmg_x1 = float(uint((pc.scratch_bda5 >> 32) & 0xFFFFull));
        float dmg_y1 = float(uint((pc.scratch_bda5 >> 48) & 0xFFFFull));
        if (s_hi.x < dmg_x0 - 2.0 || s_lo.x > dmg_x1 + 2.0 ||
            s_hi.y < dmg_y0 - 2.0 || s_lo.y > dmg_y1 + 2.0) {
            return;
        }
    }

    // 亚像素图元消耗的开销远大于其视觉贡献，直接剔除。
    float2 extent = max(s_hi - s_lo, float2(0.0));
    if (extent.x * extent.y < 0.5) {
        return;
    }

    // 裁剪矩形剔除：完全位于裁剪区域外的图元不可见。
    if (p.clip_idx != CLIP_NONE) {
        ClipNode c = load_clip(pc.clips_bda, p.clip_idx);
        // `aabb` 为 chunk 局部坐标，因此在同一空间下比较。使用图元自身
        // 变换后的包围盒：旋转图元会超出顶点着色器原始框范围，仅测原始框会过早剔除。
        float2 aabb_lo = min(min(c0, c1), min(c2, c3)) - chunk_base;
        float2 aabb_hi = max(max(c0, c1), max(c2, c3)) - chunk_base;
        if (aabb_lo.x >= c.aabb.z || aabb_hi.x <= c.aabb.x ||
            aabb_lo.y >= c.aabb.w || aabb_hi.y <= c.aabb.y) {
            return;
        }
    }

    // 64 位排序键：[layer 8 | barrier 16 | variant 4 | z16 16 | sub 3 | order 17]。
    // `scratch_bda4` 携带本次调度的 layer/barrier/variant 前缀（高 28 位）；
    // 原始图元发射序号 `i` 编入低 17 位，消除同 `(z, SubElement)` 重叠图元因并发
    // `InterlockedAdd` 无序写入槽位导致的每帧随机互盖。
    uint sub = (p.type_flags >> 16) & 0x7u;
    uint order = min(i, 0x1FFFFu);
    uint64_t key = pc.scratch_bda4
        | (uint64_t(z16) << 20)
        | (uint64_t(sub) << 17)
        | uint64_t(order);

    U32DevicePtr cursor = U32DevicePtr(pc.scratch_bda2);
    uint slot = 0u;
    InterlockedAdd(cursor[0], 1u, slot);

    U64DevicePtr keys = U64DevicePtr(pc.scratch_bda);
    U32DevicePtr indices = U32DevicePtr(pc.scratch_bda3);
    keys[slot] = key;
    indices[slot] = i;
}
