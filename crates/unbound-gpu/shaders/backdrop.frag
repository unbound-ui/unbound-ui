#version 460

// ---------------------------------------------------------------------------
// 应用内亚克力（In-App Acrylic）与背景虚化两 Pass 精确预乘合成（ADR-0069）。
//
// 通过特化常量 `BACKDROP_PASS_MODE` 复用同一片元着色器模块：
// - Pass 1（`BACKDROP_PASS_MODE == 1u`，`backdrop_erase`）：
//   计算圆角矩形 SDF 覆盖率与淡入淡出权重 `eff_cov = cov * fade_opacity` 并输出
//   `vec4(0.0, 0.0, 0.0, eff_cov)`，配合 Color/Alpha 均为 `ZERO / ONE_MINUS_SRC_ALPHA`
//   的混合状态将圆角内原始未模糊像素擦除为 `dst * (1 - cov * fade_opacity)`；
// - Pass 2（`BACKDROP_PASS_MODE == 0u`，`backdrop_composite`）：
//   采样全分辨率模糊背景，依次完成：
//   1. 预乘 Alpha 感知背景还原（兼容实底内容与透明 DWM Mica/Tabbed 后景穿透区）；
//   2. 可选色彩饱和度微调（Vibrancy）；
//   3. Fluent 2 / WinUI 3 明度混合（Luminosity Blend）——保留下层色彩色相，
//      将明度收敛至目标色调可读区间；
//   4. 色调叠层（Tint Overlay）与透明后景连续 Alpha 混合；
//   5. 屏幕空间 Interleaved Gradient Noise 微噪点，消除深色渐变色带；
//   6. 输出预乘 `vec4(srgb_to_linear(final_srgb) * effective_alpha * eff_cov, effective_alpha * eff_cov)`
//      （纯模糊回退分支输出 `texel * eff_cov`），配合 Color/Alpha 均为 `ONE / ONE` 的
//      混合状态得到精确 `dst * (1 - cov * fade_opacity) + src_premul * cov * fade_opacity`。
// ---------------------------------------------------------------------------

layout(constant_id = 0) const uint BACKDROP_PASS_MODE = 0u;
const uint BACKDROP_PASS_COMPOSITE = 0u;
const uint BACKDROP_PASS_ERASE = 1u;

layout(set = 0, binding = 0) uniform sampler2D u_blurred;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;
layout(location = 1) out vec4 out_glyph_w;

layout(push_constant) uniform BackdropCompositePush {
    // 物理像素矩形：(x, y, width, height)。
    vec4 rect;
    // 圆角半径：左上、右上、右下、左下。
    vec4 radii;
    // 亚克力色调叠层：rgb 为归一化 sRGB 色值，a 为 tint_opacity。
    vec4 tint_color;
    // 物理材质参数：x = luminosity_opacity，y = noise_opacity，z = saturation，w = corner_n（<= 0 回退 2.0）。
    vec4 params;
    // 扩展调制参数：x = fade_opacity（[0.0, 1.0]），yz = 逻辑全分辨率目标尺寸（<=0 时回退 u_blurred 尺寸 * 2），w 保留为 0。
    vec4 extra;
} pc;

// 与 `common.glsl` / `unbound_math::sd_superellipse_box` 严格一致的超椭圆圆角矩形 SDF。
float sd_superellipse_box(vec2 p, vec2 half_size, vec4 radii, float n) {
    float r = (p.x > 0.0)
        ? ((p.y > 0.0) ? radii.z : radii.y)   // 右下 / 右上
        : ((p.y > 0.0) ? radii.w : radii.x);  // 左下 / 左上
    r = clamp(r, 0.0, max(min(half_size.x, half_size.y), 0.0));
    vec2 q = abs(p) - half_size + vec2(r);
    if (r <= 1e-4 || n <= 0.0 || abs(n - 2.0) < 1e-3) {
        return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
    }
    if (q.x > 0.0 && q.y > 0.0) {
        float nc = clamp(n, 1.0, 10.0);
        vec2 u = q / r;
        float m = max(u.x, u.y);
        if (m <= 1e-6) {
            return -r;
        }
        vec2 t = u / m;
        float sum_t = pow(max(t.x, 0.0), nc) + pow(max(t.y, 0.0), nc);
        float norm_t = pow(max(sum_t, 1e-12), 1.0 / nc);
        float l = m * norm_t;
        vec2 grad = (nc <= 1.0001)
            ? vec2(1.0)
            : pow(max(t / max(norm_t, 1e-6), vec2(1e-6)), vec2(nc - 1.0));
        float g = length(grad);
        return r * (l - 1.0) / max(g, 1e-4);
    }
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

vec3 linear_to_srgb(vec3 c) {
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), c));
}

vec3 srgb_to_linear(vec3 c) {
    vec3 lo = c / 12.92;
    vec3 hi = pow(max((c + 0.055) / 1.055, vec3(0.0)), vec3(2.4));
    return mix(lo, hi, step(vec3(0.04045), c));
}

float luma(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

// W3C Compositing / WinUI 3 标准 Luminosity 混合：保留色相与饱和度，替换明度。
vec3 clip_color(vec3 c) {
    float l = luma(c);
    float n = min(min(c.r, c.g), c.b);
    float x = max(max(c.r, c.g), c.b);
    if (n < 0.0) {
        c = l + (((c - l) * l) / max(l - n, 1e-5));
    }
    if (x > 1.0) {
        c = l + (((c - l) * (1.0 - l)) / max(x - l, 1e-5));
    }
    return clamp(c, 0.0, 1.0);
}

vec3 set_lum(vec3 c, float target_l) {
    float d = target_l - luma(c);
    return clip_color(c + vec3(d));
}

float interleaved_gradient_noise(vec2 pixel) {
    return fract(52.9829189 * fract(dot(pixel, vec2(0.06711056, 0.00583715))));
}

void main() {
    vec2 center = pc.rect.xy + pc.rect.zw * 0.5;
    float corner_n = (pc.params.w > 0.0) ? pc.params.w : 2.0;
    float sd = sd_superellipse_box(gl_FragCoord.xy - center, pc.rect.zw * 0.5, pc.radii, corner_n);
    float cov = clamp(0.5 - sd, 0.0, 1.0);
    float fade_op = clamp(pc.extra.x, 0.0, 1.0);
    float eff_cov = cov * fade_op;
    if (eff_cov <= 0.0) {
        discard;
    }

    if (BACKDROP_PASS_MODE == BACKDROP_PASS_ERASE) {
        out_color = vec4(0.0, 0.0, 0.0, eff_cov);
        // 同步按 `1 - eff_cov` 衰减或清零底层字形权重，防止被亚克力覆盖的底层文字权重泄露。
        out_glyph_w = vec4(0.0, 0.0, 0.0, eff_cov);
        return;
    }

    vec2 blurred_size = vec2(textureSize(u_blurred, 0));
    vec2 texel_size = 1.0 / max(blurred_size, vec2(1.0));
    // `pc.extra.yz` 传入逻辑全分辨率目标尺寸 `(width, height)`；未设置时回退 `blurred_size * 2.0`。
    vec2 logical_size = (pc.extra.y > 0.0 && pc.extra.z > 0.0)
        ? pc.extra.yz
        : (blurred_size * 2.0);
    // 半分辨率 `mip[0]` 仅写入 `max(width >> 1, 1) x max(height >> 1, 1)` 有效区域，
    // 按半纹素内缩钳制 UV，防止底边/右边及奇数宽高向下取整时采样到 256px 桶对齐 padding。
    vec2 valid_size = max(floor(logical_size * 0.5), vec2(1.0));
    vec2 uv_min = 0.5 * texel_size;
    vec2 uv_max = max(uv_min, (valid_size - 0.5) * texel_size);
    vec2 sample_uv = clamp(gl_FragCoord.xy * 0.5 * texel_size, uv_min, uv_max);
    vec4 texel = texture(u_blurred, sample_uv);

    float tint_op = clamp(pc.tint_color.a, 0.0, 1.0);
    float lum_op = clamp(pc.params.x, 0.0, 1.0);
    float noise_op = clamp(pc.params.y, 0.0, 0.25);
    float sat = pc.params.z;

    if (tint_op <= 0.0 && lum_op <= 0.0 && noise_op <= 0.0 && sat <= 0.0) {
        out_color = texel * eff_cov;
        out_glyph_w = vec4(0.0);
        return;
    }

    // 颜色附件中透明窗口后景像素为预乘清屏 (0,0,0,0)；对覆盖度大于阈值的区域反预乘还原
    // 真实底层颜色，确保压在窗口内卡片/图片上保持完整应用内亚克力模糊。
    float bg_cov = clamp(texel.a, 0.0, 1.0);
    // `R8G8B8A8_UNORM` Dual-Kawase 12 权重归一化在实底上可能产生 254/255 (= 0.99608) 舍入误差，收敛至 1.0 保证实底 Alpha=255。
    if (bg_cov >= 0.995) {
        bg_cov = 1.0;
    }
    vec3 bg_linear = (bg_cov > 1e-4)
        ? clamp(texel.rgb / bg_cov, 0.0, 1.0)
        : vec3(0.0);
    vec3 bg_srgb = linear_to_srgb(bg_linear);
    if (sat > 0.0) {
        float bg_l = luma(bg_srgb);
        bg_srgb = clamp(mix(vec3(bg_l), bg_srgb, sat), 0.0, 1.0);
    }

    vec3 tint_srgb = clamp(pc.tint_color.rgb, 0.0, 1.0);
    vec3 after_lum = (lum_op > 0.0)
        ? mix(bg_srgb, set_lum(bg_srgb, luma(tint_srgb)), lum_op)
        : bg_srgb;
    vec3 opaque_srgb = (tint_op > 0.0)
        ? mix(after_lum, tint_srgb, tint_op)
        : after_lum;
    // 在透明 DWM Mica/Tabbed 穿透区（bg_cov -> 0）避免将黑清屏底混暗，连续过渡至纯 tint_srgb。
    vec3 final_srgb = mix(tint_srgb, opaque_srgb, bg_cov);

    if (noise_op > 0.0) {
        float ign = interleaved_gradient_noise(floor(gl_FragCoord.xy));
        final_srgb = clamp(final_srgb + vec3((ign - 0.5) * 2.0 * noise_op), 0.0, 1.0);
    }

    // Pass 2（`backdrop_composite`）采用 Color/Alpha 均为 `ONE / ONE` 的预乘加法混合：
    // 压在实底内容上（bg_cov == 1）保持 `effective_alpha = 1.0`；压在透明后景穿透区
    // （bg_cov -> 0）输出半透明预乘 `(final_linear * effective_alpha * cov, effective_alpha * cov)`，
    // 既彻底消除未模糊 `SHARP_DST` 透射，又保留 DWM 云母通透感与圆角几何 AA。
    // 按 tint 亮度明暗分流：深色按 OPT-4（#2316 / #2317）校准为 0.32..0.84（ADR-0127），浅色下限保持 0.44 防洗白。
    float min_translucent_alpha = (luma(tint_srgb) > 0.5) ? 0.44 : 0.32;
    float translucent_alpha = clamp(tint_op + lum_op * 0.25, min_translucent_alpha, 0.84);
    float effective_alpha = mix(translucent_alpha, 1.0, bg_cov);
    float out_alpha = effective_alpha * eff_cov;
    out_color = vec4(srgb_to_linear(final_srgb) * out_alpha, out_alpha);
    out_glyph_w = vec4(0.0);
}
