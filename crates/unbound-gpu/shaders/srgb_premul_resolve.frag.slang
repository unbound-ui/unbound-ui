// 透明预乘合成窗口最终 sRGB-Premul / 比例线性等效字形 Resolve 片元着色器（ADR-0128，Slang 迁移版）。
//
// 场景离屏渲染在 `*_SRGB` 颜色附件上完成硬件线性预乘混合，并同步在 `R8_UNORM` 辅助附件
// 中累积抗锯齿字形权重 `w`；本着色器按语义分流：
// - `a <= 1e-6`：输出全零；
// - `a >= 0.999999`：严格恒等直通；
// - `w <= 1e-6`（纯 UI 半透明底板与圆角几何 AA）：严格沿用既有 sRGB-Premul 输出，零回归；
// - `w > 1e-6`（抗锯齿字形 / MSDF）：基于名义线性背板 `M_lin` 求解满足 DWM 合成协议的最小
//   有效线性等效预乘 `(rgb_lin_sw, a_lin)`，并按字形占比 `t = clamp(w / max(a, 1e-6), 0, 1)`
//   在 sRGB-Premul 与线性等效预乘间平滑混合，再经 `srgb_to_linear` 抵消 `*_SRGB` 硬件编码。

import common;

[[vk::binding(0, 0)]]
Sampler2D u_src;

[[vk::binding(2, 0)]]
Sampler2D u_glyph_w;

struct SrgbPremulResolvePush {
    // 当前主题名义线性背板参考色（来自 `Renderer::surface_color`）。
    float4 nominal_backdrop_linear;
};

[[vk::push_constant]]
ConstantBuffer<SrgbPremulResolvePush, Std430DataLayout> pc;

[shader("fragment")]
float4 main(
    float4 frag_coord : SV_Position,
    [[vk::location(0)]] float2 v_uv : TEXCOORD0
) : SV_Target0 {
    int2 coord = int2(frag_coord.xy);
    float4 src = u_src.Load(int3(coord, 0));
    float a = clamp(src.a, 0.0, 1.0);
    if (a <= 1e-6) {
        return float4(0.0);
    }
    // `a == 1.0` 像素严格恒等直通，避免任何不必要的 sRGB 往返误差。
    if (a >= 0.999999) {
        return float4(clamp(src.rgb, 0.0, 1.0), 1.0);
    }

    float3 straight_lin = clamp(src.rgb / a, 0.0, 1.0);
    float3 straight_srgb = linear_to_srgb(straight_lin);
    float3 premul_srgb = clamp(straight_srgb * a, 0.0, 1.0);

    float w = clamp(u_glyph_w.Load(int3(coord, 0)).r, 0.0, 1.0);
    if (w <= 1e-6) {
        return float4(srgb_to_linear(premul_srgb), a);
    }

    float t = clamp(w / max(a, 1e-6), 0.0, 1.0);
    float3 m_lin = clamp(pc.nominal_backdrop_linear.rgb, 0.0, 1.0);
    float3 m_srgb = linear_to_srgb(m_lin);
    float3 buf_rgb = clamp(src.rgb, float3(0.0), float3(a));
    float3 target_lin = clamp(buf_rgb + (1.0 - a) * m_lin, 0.0, 1.0);
    float3 target_srgb = linear_to_srgb(target_lin);

    // 求解满足 `rgb_lin_sw + (1 - a_lin) * m_srgb == target_srgb` 且 `0 <= rgb_lin_sw <= a_lin <= 1`
    // 的最小有效预乘 Alpha；对纯黑（`m_srgb[i] <= 1e-5`）与纯白（`m_srgb[i] >= 1 - 1e-5`）高对比度
    // 极值跳过对应除零分支，严格杜绝 NaN/Inf 或超界预乘输出。
    float a_lin = 0.0;
    for (int i = 0; i < 3; ++i) {
        if (m_srgb[i] > 1e-5) {
            a_lin = max(a_lin, 1.0 - target_srgb[i] / m_srgb[i]);
        }
        if (m_srgb[i] < 1.0 - 1e-5) {
            a_lin = max(a_lin, (target_srgb[i] - m_srgb[i]) / (1.0 - m_srgb[i]));
        }
    }
    a_lin = clamp(a_lin, 0.0, 1.0);
    float3 rgb_lin_sw = clamp(target_srgb - (1.0 - a_lin) * m_srgb, float3(0.0), float3(a_lin));

    float a_out = clamp(lerp(a, a_lin, t), 0.0, 1.0);
    float3 rgb_sw = clamp(lerp(premul_srgb, rgb_lin_sw, t), float3(0.0), float3(a_out));
    return float4(srgb_to_linear(rgb_sw), a_out);
}
