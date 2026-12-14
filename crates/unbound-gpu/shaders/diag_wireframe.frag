#version 460
#extension GL_GOOGLE_include_directive : require

// 诊断视图：Wireframe 片元线框着色器（基于 `v_local` + `fwidth`，零依赖 `fill_mode_non_solid`）。
//
// 复用 `uber.vert` 输出的局部坐标与尺寸，利用屏幕空间导数 `fwidth` 在图元四边绘制
// 1.25 物理像素抗锯齿线框，并对内部区域叠加轻微半透明着色以便辨识重叠关系。

layout(location = 0) noperspective in vec2 v_local;
layout(location = 2) flat in vec2 v_size;

layout(location = 0) out vec4 out_color;

void main() {
    vec2 size = max(v_size, vec2(1.0));
    vec2 dist_to_edge = min(v_local, size - v_local);
    vec2 fw = max(fwidth(v_local), vec2(1.0));
    vec2 norm_dist = dist_to_edge / fw;
    float edge_dist = min(norm_dist.x, norm_dist.y);

    // 1.25px 抗锯齿线框边线 + 微弱半透明青色填充（直通 RGB 与 SRC_ALPHA/ONE_MINUS_SRC_ALPHA 匹配）。
    float line = 1.0 - smoothstep(0.75, 1.5, edge_dist);
    vec3 wire_rgb = vec3(0.08, 0.92, 0.98);
    vec3 fill_rgb = vec3(0.05, 0.30, 0.40);
    vec3 rgb = mix(fill_rgb, wire_rgb, line);
    float alpha = mix(0.16, 0.95, line);
    out_color = vec4(rgb, alpha);
}
