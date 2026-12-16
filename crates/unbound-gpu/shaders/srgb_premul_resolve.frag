#version 460

// 透明预乘合成窗口最终 sRGB-Premul / 比例线性等效字形 Resolve 片元着色器（ADR-0128）。
//
// 场景离屏渲染在 `*_SRGB` 颜色附件上完成硬件线性预乘混合，并同步在 `R8_UNORM` 辅助附件
// 中累积抗锯齿字形权重 `w`；本着色器按语义分流：
// - `a <= 1e-6`：输出全零；
// - `a >= 0.999999`：严格恒等直通；
// - `w <= 1e-6`（纯 UI 半透明底板与圆角几何 AA）：严格沿用既有 sRGB-Premul 输出，零回归；
// - `w > 1e-6`（抗锯齿字形 / MSDF）：基于名义线性背板 `M_lin` 求解满足 DWM 合成协议的最小
//   有效线性等效预乘 `(rgb_lin_sw, a_lin)`，并按字形占比 `t = clamp(w / max(a, 1e-6), 0, 1)`
//   在 sRGB-Premul 与线性等效预乘间平滑混合，再经 `srgb_to_linear` 抵消 `*_SRGB` 硬件编码。

layout(set = 0, binding = 0) uniform sampler2D u_src;
layout(set = 0, binding = 2) uniform sampler2D u_glyph_w;

layout(push_constant) uniform SrgbPremulResolvePush {
    // 当前主题名义线性背板参考色（来自 `Renderer::surface_color`）。
    vec4 nominal_backdrop_linear;
} pc;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

vec3 linear_to_srgb(vec3 c) {
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, greaterThan(c, vec3(0.0031308)));
}

vec3 srgb_to_linear(vec3 c) {
    vec3 lo = c / 12.92;
    vec3 hi = pow((c + 0.055) / 1.055, vec3(2.4));
    return mix(lo, hi, greaterThan(c, vec3(0.04045)));
}

void main() {
    ivec2 coord = ivec2(gl_FragCoord.xy);
    vec4 src = texelFetch(u_src, coord, 0);
    float a = clamp(src.a, 0.0, 1.0);
    if (a <= 1e-6) {
        out_color = vec4(0.0);
        return;
    }
    // `a == 1.0` 像素严格恒等直通，避免任何不必要的 sRGB 往返误差。
    if (a >= 0.999999) {
        out_color = vec4(clamp(src.rgb, 0.0, 1.0), 1.0);
        return;
    }

    vec3 straight_lin = clamp(src.rgb / a, 0.0, 1.0);
    vec3 straight_srgb = linear_to_srgb(straight_lin);
    vec3 premul_srgb = clamp(straight_srgb * a, 0.0, 1.0);

    float w = clamp(texelFetch(u_glyph_w, coord, 0).r, 0.0, 1.0);
    if (w <= 1e-6) {
        out_color = vec4(srgb_to_linear(premul_srgb), a);
        return;
    }

    float t = clamp(w / max(a, 1e-6), 0.0, 1.0);
    vec3 m_lin = clamp(pc.nominal_backdrop_linear.rgb, 0.0, 1.0);
    vec3 m_srgb = linear_to_srgb(m_lin);
    vec3 buf_rgb = clamp(src.rgb, vec3(0.0), vec3(a));
    vec3 target_lin = clamp(buf_rgb + (1.0 - a) * m_lin, 0.0, 1.0);
    vec3 target_srgb = linear_to_srgb(target_lin);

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
    vec3 rgb_lin_sw = clamp(target_srgb - (1.0 - a_lin) * m_srgb, vec3(0.0), vec3(a_lin));

    float a_out = clamp(mix(a, a_lin, t), 0.0, 1.0);
    vec3 rgb_sw = clamp(mix(premul_srgb, rgb_lin_sw, t), vec3(0.0), vec3(a_out));
    out_color = vec4(srgb_to_linear(rgb_sw), a_out);
}
