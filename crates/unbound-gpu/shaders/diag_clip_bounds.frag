#version 460
#extension GL_GOOGLE_include_directive : require

#include "common.glsl"

// 诊断视图：ClipBounds 裁剪边界叠加着色器（经 `pc.clips_bda` 读取活跃裁剪节点）。
//
// 复用 `uber.vert` 传入的 `v_tokens.w`（即 `clip_idx`）与 `v_chunk_base`：
// - 无裁剪图元以低饱和度灰蓝示意；
// - 绑定裁剪节点的图元读取 `pc.clips_bda`，经 `rel_to_screen` 将 `v_chunk_base + clip.aabb`
//   变换至物理屏幕像素坐标后，在裁剪 AABB 边界 2px 内绘制高对比洋红边框，
//   并在被裁剪区外绘制琥珀红告警底色。

layout(location = 0) noperspective in vec2 v_local;
layout(location = 2) flat in vec2 v_size;
layout(location = 5) flat in uvec4 v_tokens;
layout(location = 9) flat in vec2 v_chunk_base;

layout(location = 0) out vec4 out_color;

void main() {
    uint clip_idx = v_tokens.w;
    if (clip_idx == CLIP_NONE || pc.clips_bda == 0ul) {
        out_color = vec4(0.10, 0.14, 0.20, 0.20);
        return;
    }

    ClipBuf clips = ClipBuf(pc.clips_bda);
    ClipNode clip = clips.c[clip_idx];
    float scale = pc.camera_zoom * pc.dpi_scale;
    vec2 half_vp = pc.viewport_size * 0.5;
    vec2 screen_pos = gl_FragCoord.xy;
    vec2 clip_a = rel_to_screen(v_chunk_base + clip.aabb.xy, scale, half_vp);
    vec2 clip_b = rel_to_screen(v_chunk_base + clip.aabb.zw, scale, half_vp);
    vec2 cmin = min(clip_a, clip_b);
    vec2 cmax = max(clip_a, clip_b);

    // 计算当前像素到裁剪 AABB 边界的有符号距离（内部为正，外部为负）。
    vec2 d_min = screen_pos - cmin;
    vec2 d_max = cmax - screen_pos;
    float signed_dist = min(min(d_min.x, d_min.y), min(d_max.x, d_max.y));

    if (abs(signed_dist) <= 2.0) {
        // 裁剪边界高亮洋红实线。
        out_color = vec4(0.98, 0.12, 0.72, 0.96);
    } else if (signed_dist < 0.0) {
        // 被裁剪区域（外部）以琥珀红提示。
        out_color = vec4(0.75, 0.12, 0.12, 0.45);
    } else {
        // 裁剪有效区内以柔和紫红半透明覆盖。
        out_color = vec4(0.55, 0.14, 0.58, 0.30);
    }
}
