// 诊断视图：ClipBounds 裁剪边界叠加着色器（经 `pc.clips_bda` 读取活跃裁剪节点，Slang 迁移版）。
//
// 复用 `uber.vert` 传入的 `v_tokens.w`（即 `clip_idx`）与 `v_chunk_base`：
// - 无裁剪图元以低饱和度灰蓝示意；
// - 绑定裁剪节点的图元读取 `pc.clips_bda`，经 `rel_to_screen` 将 `v_chunk_base + clip.aabb`
//   变换至物理屏幕像素坐标后，在裁剪 AABB 边界 2px 内绘制高对比洋红边框，
//   并在被裁剪区外绘制琥珀红告警底色。

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

[shader("fragment")]
float4 main(
    float4 frag_coord : SV_Position,
    [[vk::location(0)]] noperspective float2 v_local : TEXCOORD0,
    [[vk::location(2)]] nointerpolation float2 v_size : TEXCOORD2,
    [[vk::location(5)]] nointerpolation uint4 v_tokens : TEXCOORD5,
    [[vk::location(9)]] nointerpolation float2 v_chunk_base : TEXCOORD9
) : SV_Target0 {
    uint clip_idx = v_tokens.w;
    if (clip_idx == CLIP_NONE || pc.clips_bda == 0ull) {
        return float4(0.10, 0.14, 0.20, 0.20);
    }

    ClipNode clip = load_clip(pc.clips_bda, clip_idx);
    float scale = pc.camera_zoom * pc.dpi_scale;
    float2 half_vp = pc.viewport_size * 0.5;
    float2 screen_pos = frag_coord.xy;
    float2 clip_a = rel_to_screen(v_chunk_base + clip.aabb.xy, scale, half_vp);
    float2 clip_b = rel_to_screen(v_chunk_base + clip.aabb.zw, scale, half_vp);
    float2 cmin = min(clip_a, clip_b);
    float2 cmax = max(clip_a, clip_b);

    // 计算当前像素到裁剪 AABB 边界的有符号距离（内部为正，外部为负）。
    float2 d_min = screen_pos - cmin;
    float2 d_max = cmax - screen_pos;
    float signed_dist = min(min(d_min.x, d_min.y), min(d_max.x, d_max.y));

    if (abs(signed_dist) <= 2.0) {
        // 裁剪边界高亮洋红实线。
        return float4(0.98, 0.12, 0.72, 0.96);
    } else if (signed_dist < 0.0) {
        // 被裁剪区域（外部）以琥珀红提示。
        return float4(0.75, 0.12, 0.12, 0.45);
    } else {
        // 裁剪有效区内以柔和紫红半透明覆盖。
        return float4(0.55, 0.14, 0.58, 0.30);
    }
}
