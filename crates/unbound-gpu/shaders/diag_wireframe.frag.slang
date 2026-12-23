// 诊断视图：Wireframe 片元线框着色器（基于 `v_local` + `fwidth`，零依赖 `fill_mode_non_solid`，Slang 迁移版）。
//
// 复用 `uber.vert` 输出的局部坐标与尺寸，利用屏幕空间导数 `fwidth` 在图元四边绘制
// 1.25 物理像素抗锯齿线框，并对内部区域叠加轻微半透明着色以便辨识重叠关系。

import common;

[shader("fragment")]
float4 main(
    [[vk::location(0)]] noperspective float2 v_local : TEXCOORD0,
    [[vk::location(2)]] nointerpolation float2 v_size : TEXCOORD2
) : SV_Target0 {
    float2 size = max(v_size, float2(1.0));
    float2 dist_to_edge = min(v_local, size - v_local);
    float2 fw = max(fwidth(v_local), float2(1.0));
    float2 norm_dist = dist_to_edge / fw;
    float edge_dist = min(norm_dist.x, norm_dist.y);

    // 1.25px 抗锯齿线框边线 + 微弱半透明青色填充（直通 RGB 与 SRC_ALPHA/ONE_MINUS_SRC_ALPHA 匹配）。
    float line = 1.0 - smoothstep(0.75, 1.5, edge_dist);
    float3 wire_rgb = float3(0.08, 0.92, 0.98);
    float3 fill_rgb = float3(0.05, 0.30, 0.40);
    float3 rgb = lerp(fill_rgb, wire_rgb, line);
    float alpha = lerp(0.16, 0.95, line);
    return float4(rgb, alpha);
}
