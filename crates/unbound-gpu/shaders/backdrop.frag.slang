// ---------------------------------------------------------------------------
// 应用内亚克力（In-App Acrylic）与背景虚化两 Pass 精确预乘合成（ADR-0069，Slang 迁移版）。
//
// 通过特化常量 `BACKDROP_PASS_MODE`（`constant_id = 0`）复用同一片元着色器模块：
// - Pass 1（`BACKDROP_PASS_MODE == 1u`，`backdrop_erase`）：
//   计算圆角矩形 SDF 覆盖率与淡入淡出权重 `eff_cov = cov * fade_opacity` 并输出
//   `float4(0.0, 0.0, 0.0, eff_cov)`，配合 Color/Alpha 均为 `ZERO / ONE_MINUS_SRC_ALPHA`
//   的混合状态将圆角内原始未模糊像素擦除为 `dst * (1 - cov * fade_opacity)`；
// - Pass 2（`BACKDROP_PASS_MODE == 0u`，`backdrop_composite`）：
//   采样全分辨率模糊背景，完成预乘还原、Vibrancy、明度混合、Tint 叠层与微噪点合成。
// ---------------------------------------------------------------------------

import common;

[SpecializationConstant]
const uint BACKDROP_PASS_MODE = 0u;
static const uint BACKDROP_PASS_COMPOSITE = 0u;
static const uint BACKDROP_PASS_ERASE = 1u;

[[vk::binding(0, 0)]]
Sampler2D u_blurred;

struct BackdropCompositePush {
    // 物理像素矩形：(x, y, width, height)。
    float4 rect;
    // 圆角半径：左上、右上、右下、左下。
    float4 radii;
    // 亚克力色调叠层：rgb 为归一化 sRGB 色值，a 为 tint_opacity。
    float4 tint_color;
    // 物理材质参数：x = luminosity_opacity，y = noise_opacity，z = saturation，w = corner_n（<= 0 回退 2.0）。
    float4 params;
    // 扩展调制参数：x = fade_opacity（[0.0, 1.0]），yz = 逻辑全分辨率目标尺寸（<=0 时回退 u_blurred 尺寸 * 2），w 保留为 0。
    float4 extra;
};

[[vk::push_constant]]
ConstantBuffer<BackdropCompositePush, Std430DataLayout> pc;

struct FragOut {
    float4 out_color : SV_Target0;
    float4 out_glyph_w : SV_Target1;
};

float luma(float3 c) {
    return dot(c, float3(0.299, 0.587, 0.114));
}

// W3C Compositing / WinUI 3 标准 Luminosity 混合：保留色相与饱和度，替换明度。
float3 clip_color(float3 c) {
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

float3 set_lum(float3 c, float target_l) {
    float d = target_l - luma(c);
    return clip_color(c + float3(d));
}

float interleaved_gradient_noise(float2 pixel) {
    return frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715))));
}

[shader("fragment")]
FragOut main(
    float4 frag_coord : SV_Position,
    [[vk::location(0)]] float2 v_uv : TEXCOORD0
) {
    float2 center = pc.rect.xy + pc.rect.zw * 0.5;
    float corner_n = (pc.params.w > 0.0) ? pc.params.w : 2.0;
    float sd = sd_superellipse_box(frag_coord.xy - center, pc.rect.zw * 0.5, pc.radii, corner_n);
    float cov = clamp(0.5 - sd, 0.0, 1.0);
    float fade_op = clamp(pc.extra.x, 0.0, 1.0);
    float eff_cov = cov * fade_op;
    if (eff_cov <= 0.0) {
        discard;
    }

    FragOut o;
    if (BACKDROP_PASS_MODE == BACKDROP_PASS_ERASE) {
        o.out_color = float4(0.0, 0.0, 0.0, eff_cov);
        // 同步按 `1 - eff_cov` 衰减或清零底层字形权重，防止被亚克力覆盖的底层文字权重泄露。
        o.out_glyph_w = float4(0.0, 0.0, 0.0, eff_cov);
        return o;
    }

    uint bw, bh;
    u_blurred.GetDimensions(bw, bh);
    float2 blurred_size = float2(float(bw), float(bh));
    float2 texel_size = 1.0 / max(blurred_size, float2(1.0));
    // `pc.extra.yz` 传入逻辑全分辨率目标尺寸 `(width, height)`；未设置时回退 `blurred_size * 2.0`。
    float2 logical_size = (pc.extra.y > 0.0 && pc.extra.z > 0.0)
        ? pc.extra.yz
        : (blurred_size * 2.0);
    // 半分辨率 `mip[0]` 仅写入 `max(width >> 1, 1) x max(height >> 1, 1)` 有效区域，
    // 按半纹素内缩钳制 UV，防止底边/右边及奇数宽高向下取整时采样到 256px 桶对齐 padding。
    float2 valid_size = max(floor(logical_size * 0.5), float2(1.0));
    float2 uv_min = 0.5 * texel_size;
    float2 uv_max = max(uv_min, (valid_size - 0.5) * texel_size);
    float2 sample_uv = clamp(frag_coord.xy * 0.5 * texel_size, uv_min, uv_max);
    float4 texel = u_blurred.Sample(sample_uv);

    float tint_op = clamp(pc.tint_color.a, 0.0, 1.0);
    float lum_op = clamp(pc.params.x, 0.0, 1.0);
    float noise_op = clamp(pc.params.y, 0.0, 0.25);
    float sat = pc.params.z;

    if (tint_op <= 0.0 && lum_op <= 0.0 && noise_op <= 0.0 && sat <= 0.0) {
        o.out_color = texel * eff_cov;
        o.out_glyph_w = float4(0.0);
        return o;
    }

    // 颜色附件中透明窗口后景像素为预乘清屏 (0,0,0,0)；对覆盖度大于阈值的区域反预乘还原
    // 真实底层颜色，确保压在窗口内卡片/图片上保持完整应用内亚克力模糊。
    float bg_cov = clamp(texel.a, 0.0, 1.0);
    // `R8G8B8A8_UNORM` Dual-Kawase 12 权重归一化在实底上可能产生 254/255 (= 0.99608) 舍入误差，收敛至 1.0 保证实底 Alpha=255。
    if (bg_cov >= 0.995) {
        bg_cov = 1.0;
    }
    float3 bg_linear = (bg_cov > 1e-4)
        ? clamp(texel.rgb / bg_cov, 0.0, 1.0)
        : float3(0.0);
    float3 bg_srgb = linear_to_srgb(bg_linear);
    if (sat > 0.0) {
        float bg_l = luma(bg_srgb);
        bg_srgb = clamp(lerp(float3(bg_l), bg_srgb, sat), 0.0, 1.0);
    }

    float3 tint_srgb = clamp(pc.tint_color.rgb, 0.0, 1.0);
    float3 after_lum = (lum_op > 0.0)
        ? lerp(bg_srgb, set_lum(bg_srgb, luma(tint_srgb)), lum_op)
        : bg_srgb;
    float3 opaque_srgb = (tint_op > 0.0)
        ? lerp(after_lum, tint_srgb, tint_op)
        : after_lum;
    // 在透明 DWM Mica/Tabbed 穿透区（bg_cov -> 0）避免将黑清屏底混暗，连续过渡至纯 tint_srgb。
    float3 final_srgb = lerp(tint_srgb, opaque_srgb, bg_cov);

    if (noise_op > 0.0) {
        float ign = interleaved_gradient_noise(floor(frag_coord.xy));
        final_srgb = clamp(final_srgb + float3((ign - 0.5) * 2.0 * noise_op), 0.0, 1.0);
    }

    // Pass 2（`backdrop_composite`）采用 Color/Alpha 均为 `ONE / ONE` 的预乘加法混合：
    // 按 tint 亮度明暗分流：深色校准为 0.32..0.84（ADR-0127），浅色下限保持 0.44 防洗白。
    float min_translucent_alpha = (luma(tint_srgb) > 0.5) ? 0.44 : 0.32;
    float translucent_alpha = clamp(tint_op + lum_op * 0.25, min_translucent_alpha, 0.84);
    float effective_alpha = lerp(translucent_alpha, 1.0, bg_cov);
    float out_alpha = effective_alpha * eff_cov;
    o.out_color = float4(srgb_to_linear(final_srgb) * out_alpha, out_alpha);
    o.out_glyph_w = float4(0.0);
    return o;
}
