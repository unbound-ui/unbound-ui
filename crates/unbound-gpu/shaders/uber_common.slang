// ---------------------------------------------------------------------------
// Uber 共享片元着色模块（供 `uber.frag.slang` 与 `exploded_uber.frag.slang` 复用）。
//
// 单一实现统一处理矩形、边框、图像（含 7 档重建滤波、9 步 HDR 扩展检视、双纹理对比差值）、
// 字形（灰度 + MSDF + 彩色）、程序化网格、曲线、圆弧、外凹圆角、三角形与内外阴影：
//   * 零 `discard`——保持硬件 Early-Z 路径完整，
//   * 2D 像素对齐双槽位圆角裁剪 / 3D 透视解析嵌套裁剪（通过编译期泛型 `IS_EXPLODED_3D` 零开销特化），
//   * 解析盒阴影——基于 erf 近似，无需离屏模糊目标，
//   * 感知文本伽马校正——按主题明暗极性补偿字干变粗效应。
// ---------------------------------------------------------------------------

module uber_common;

import common;

[[vk::binding(0, 0)]]
public Sampler2D u_atlas_r8[64];

[[vk::binding(1, 0)]]
public Sampler2D u_atlas_rgba[560];

[[vk::push_constant]]
public ConstantBuffer<PC, Std430DataLayout> pc;

public struct UberFragIn {
    public float2 v_local;
    public float2 v_rel;
    public float2 v_size;
    public float4 v_radii;
    public float2 v_border_pad;
    public uint4  v_tokens;
    public float  v_opacity;
    public float  v_shadow;
    public uint2  v_misc;
    public float2 v_chunk_base;
};

public struct UberFragOut {
    public float4 out_color : SV_Target0;
    public float4 out_glyph_w : SV_Target1;
};

// 与 GLSL `mod(x, y)` 严格等价（始终满足 `x - y * floor(x / y)`，负数输入亦保持非负余数）。
float glsl_mod(float x, float y) {
    return x - y * floor(x / y);
}

float2 glsl_mod(float2 x, float y) {
    return x - y * floor(x / y);
}

int2 atlas_rgba_size(uint layer, int mip) {
    uint w = 0u;
    uint h = 0u;
    uint levels = 0u;
    u_atlas_rgba[NonUniformResourceIndex(layer)].GetDimensions(uint(max(mip, 0)), w, h, levels);
    return max(int2(int(w), int(h)), int2(1, 1));
}

int atlas_rgba_levels(uint layer) {
    uint w = 0u;
    uint h = 0u;
    uint levels = 0u;
    u_atlas_rgba[NonUniformResourceIndex(layer)].GetDimensions(0u, w, h, levels);
    return max(int(levels), 1);
}

// ---------------------------------------------------------------------------
// 2D / 3D 裁剪覆盖率
// ---------------------------------------------------------------------------

float clip_slot_coverage_2d(float2 v_rel, float2 v_chunk_base, float4 rect, uint2 radii_packed, float slot_corner_n) {
    float2 center_rel = v_chunk_base + rect.xy;
    float2 half_size = rect.zw;
    // 退化的“无限大”矩形或零半径槽位均为空操作：直接跳过 SDF 计算
    // （轴对齐矩形裁剪边界已由顶点阶段 `c.aabb` 严格保证）。
    if ((radii_packed.x | radii_packed.y) == 0u || half_size.x >= 1.0e8 || half_size.y >= 1.0e8) {
        return 1.0;
    }
    float scale = pc.camera_zoom * pc.dpi_scale;
    if (scale > 1e-5) {
        // 与顶点阶段一致：将轴对齐裁剪槽边界外扩对齐至整数物理像素边缘，
        // 避免分数缩放下紧贴 CLIP 容器边缘的 1px 边框被亚像素 SDF 裁剪削薄。
        float2 half_vp = pc.viewport_size * 0.5;
        float2 min_s = floor(rel_to_screen(center_rel - half_size, scale, half_vp) + 1e-4);
        float2 max_s = ceil(rel_to_screen(center_rel + half_size, scale, half_vp) - 1e-4);
        if (max_s.x > min_s.x && max_s.y > min_s.y) {
            center_rel = screen_to_rel((min_s + max_s) * 0.5, scale, half_vp);
            half_size = (max_s - min_s) * (0.5 / scale);
        }
    }
    float cn = (slot_corner_n > 0.0) ? slot_corner_n : 2.0;
    float sd = sd_superellipse_box(v_rel - center_rel, half_size, unpack_radii(radii_packed), cn);
    // 世界空间单位下的抗锯齿宽度：varying 的导数给出每像素对应的世界单位，
    // 使边缘在任意缩放下恒为 1 像素宽。
    float aa = max(fwidth(v_rel.x), fwidth(v_rel.y));
    return coverage_from_sd(sd, aa);
}

float clip_aabb_coverage_3d(float2 v_rel, float2 v_chunk_base, float4 aabb) {
    float2 min_rel = v_chunk_base + aabb.xy;
    float2 max_rel = v_chunk_base + aabb.zw;
    if (min_rel.x >= max_rel.x || min_rel.y >= max_rel.y) {
        return 0.0;
    }
    float2 center_rel = (min_rel + max_rel) * 0.5;
    float2 half_size = (max_rel - min_rel) * 0.5;
    float sd = sd_rounded_box(v_rel - center_rel, half_size, float4(0.0));
    float aa = max(length(float2(ddx(sd), ddy(sd))), 1e-5);
    return coverage_from_sd(sd, aa);
}

float clip_slot_coverage_3d(float2 v_rel, float2 v_chunk_base, float4 rect, uint2 radii_packed, float slot_corner_n) {
    float2 center_rel = v_chunk_base + rect.xy;
    float2 half_size = rect.zw;
    // 退化的“无限大”矩形或零半径槽位均为空操作：直接跳过 SDF 计算
    // （3D 轴对齐矩形裁剪边界已由 `clip_aabb_coverage_3d` 严格保证）。
    if ((radii_packed.x | radii_packed.y) == 0u || half_size.x >= 1.0e8 || half_size.y >= 1.0e8) {
        return 1.0;
    }
    float cn = (slot_corner_n > 0.0) ? slot_corner_n : 2.0;
    float sd = sd_superellipse_box(v_rel - center_rel, half_size, unpack_radii(radii_packed), cn);
    // 3D 透视下取消 2D 像素对齐，采用真实标量场梯度模长保持各向异性 1px 抗锯齿。
    float aa = max(length(float2(ddx(sd), ddy(sd))), 1e-5);
    return coverage_from_sd(sd, aa);
}

float spatial_sanitize_finite(float v) {
    return (isnan(v) || isinf(v)) ? 0.0 : v;
}

float spatial_sanitize_non_negative(float v) {
    return (!isnan(v) && !isinf(v) && v > 0.0) ? v : 0.0;
}

float spatial_wrap_angle_tau(float angle) {
    static const float TAU = 6.28318530717958647692;
    if (isnan(angle) || isinf(angle)) {
        return 0.0;
    }
    float wrapped = angle - TAU * floor(angle / TAU);
    if (wrapped >= TAU || wrapped < 0.0) {
        wrapped = 0.0;
    }
    return wrapped;
}

float evaluate_spatial_clip(float2 frag_xy, float dpi_scale, SpatialClipParams sp) {
    static const float PI = 3.14159265358979323846;
    static const float TAU = 6.28318530717958647692;

    if (sp.mode == SPATIAL_CLIP_MODE_NONE) {
        return 1.0;
    }
    float dpi = (!isnan(dpi_scale) && !isinf(dpi_scale) && dpi_scale > 1.0e-4)
        ? dpi_scale
        : 1.0;
    float2 logical_xy = float2(
        spatial_sanitize_finite(frag_xy.x),
        spatial_sanitize_finite(frag_xy.y)
    ) / dpi;

    bool normalized_rect = (sp.flags & SPATIAL_CLIP_FLAG_NORMALIZED_RECT) != 0u;
    bool anti_alias = (sp.flags & SPATIAL_CLIP_FLAG_ANTI_ALIAS) != 0u;
    float feather = spatial_sanitize_non_negative(sp.feather_px);
    bool use_aa = anti_alias && feather > 0.0;

    if (sp.mode == SPATIAL_CLIP_MODE_LINEAR_BAND) {
        bool lower_open = (sp.flags & SPATIAL_CLIP_FLAG_LOWER_OPEN) != 0u;
        bool upper_open = (sp.flags & SPATIAL_CLIP_FLAG_UPPER_OPEN) != 0u;
        if (lower_open && upper_open) {
            return 1.0;
        }
        float2 raw_n = float2(
            spatial_sanitize_finite(sp.dir_or_bounds.x),
            spatial_sanitize_finite(sp.dir_or_bounds.y)
        );
        float n_len = length(raw_n);
        float2 n = (n_len > 1.0e-6) ? (raw_n / n_len) : float2(1.0, 0.0);
        float t_min = spatial_sanitize_finite(sp.band_range.x);
        float t_max = spatial_sanitize_finite(sp.band_range.y);
        if (!lower_open && !upper_open && t_min >= t_max) {
            return 0.0;
        }

        float2 anchor;
        float span = 1.0;
        if (normalized_rect) {
            float2 ro = float2(
                spatial_sanitize_finite(sp.rect_origin.x),
                spatial_sanitize_finite(sp.rect_origin.y)
            );
            float2 rs = float2(
                spatial_sanitize_non_negative(sp.rect_size.x),
                spatial_sanitize_non_negative(sp.rect_size.y)
            );
            float2 anc = float2(
                spatial_sanitize_finite(sp.origin_or_center.x),
                spatial_sanitize_finite(sp.origin_or_center.y)
            );
            anchor = ro + anc * rs;
            span = max(abs(n.x) * rs.x + abs(n.y) * rs.y, 1.0e-4);
        } else {
            anchor = float2(
                spatial_sanitize_finite(sp.origin_or_center.x),
                spatial_sanitize_finite(sp.origin_or_center.y)
            );
        }

        float proj = dot(logical_xy - anchor, n);
        float val = normalized_rect ? (proj / span + 0.5) : proj;

        if (!use_aa) {
            bool pass_lo = lower_open || (val >= t_min);
            bool pass_hi = upper_open || (val < t_max);
            return (pass_lo && pass_hi) ? 1.0 : 0.0;
        }

        float dist_lo = (val - t_min) * span;
        float dist_hi = (t_max - val) * span;
        float cov_lo = lower_open ? 1.0 : clamp(0.5 + dist_lo / feather, 0.0, 1.0);
        float cov_hi = upper_open ? 1.0 : clamp(0.5 + dist_hi / feather, 0.0, 1.0);
        return min(cov_lo, cov_hi);
    }

    if (sp.mode == SPATIAL_CLIP_MODE_RADIAL_WEDGE) {
        float start = spatial_wrap_angle_tau(spatial_sanitize_finite(sp.dir_or_bounds.x));
        float sweep = spatial_sanitize_non_negative(sp.dir_or_bounds.y);
        if (sweep <= 1.0e-7) {
            return 0.0;
        }
        if (sweep >= TAU - 1.0e-5) {
            return 1.0;
        }

        float2 center;
        if (normalized_rect) {
            float2 ro = float2(
                spatial_sanitize_finite(sp.rect_origin.x),
                spatial_sanitize_finite(sp.rect_origin.y)
            );
            float2 rs = float2(
                spatial_sanitize_non_negative(sp.rect_size.x),
                spatial_sanitize_non_negative(sp.rect_size.y)
            );
            float2 cn = float2(
                spatial_sanitize_finite(sp.origin_or_center.x),
                spatial_sanitize_finite(sp.origin_or_center.y)
            );
            center = ro + cn * rs;
        } else {
            center = float2(
                spatial_sanitize_finite(sp.origin_or_center.x),
                spatial_sanitize_finite(sp.origin_or_center.y)
            );
        }

        float2 d = logical_xy - center;
        if (!use_aa) {
            float r = length(d);
            float phi = (r <= 1.0e-6) ? 0.0 : atan2(d.y, d.x);
            if (phi < 0.0) {
                phi += TAU;
            }
            if (phi >= TAU) {
                phi = 0.0;
            }
            float rel = phi - start;
            if (rel < 0.0) {
                rel += TAU;
            }
            if (rel >= TAU) {
                rel -= TAU;
            }
            return (rel < sweep) ? 1.0 : 0.0;
        }

        float end_a = spatial_wrap_angle_tau(start + sweep);
        float s0 = sin(start);
        float c0 = cos(start);
        float s1 = sin(end_a);
        float c1 = cos(end_a);
        float sd_start = -d.x * s0 + d.y * c0;
        float sd_end = d.x * s1 - d.y * c1;
        float sd_wedge = (sweep <= PI) ? min(sd_start, sd_end) : max(sd_start, sd_end);
        return clamp(0.5 + sd_wedge / feather, 0.0, 1.0);
    }

    return 1.0;
}

// ---------------------------------------------------------------------------
// 感知字形伽马校正
// ---------------------------------------------------------------------------

// 判断字形自身颜色是否较亮（即是否位于深色表面上）。
//
// `FLAG_DARK_BG` 用于覆盖少数仅凭文本颜色无法判断的场景（如彩色背景上的彩色标签）。
bool glyph_on_dark_surface(float3 text_rgb, uint flags) {
    if ((flags & FLAG_DARK_BG) != 0u) {
        return true;
    }
    // 主题 LUT 存储线性颜色；0.214 为 sRGB 中灰的线性值，此处判断文本是否亮于中灰。
    float luma = dot(text_rgb, float3(0.2126, 0.7152, 0.0722));
    return luma > 0.214;
}

float glyph_alpha(float a, bool light_text) {
    float c = clamp(a, 0.0, 1.0);
    // WinUI 3（Direct2D / DirectWrite 灰度抗锯齿）采用伽马校正线性混合：
    // 深色浅字严格冻结 pow(c, 1.05)，浅底深字恢复 #460 标定基线 k=0.55；
    // 透明预乘窗口下由 glyph_weight MRT + 比例线性等效 Resolve 统一收口。
    // 曲线只在这一处施加，避免与图集构建叠加放大圆角切点边缘。
    return light_text ? pow(c, 1.05) : c + 0.55 * c * (1.0 - c);
}

// ---------------------------------------------------------------------------
// 7 档图像重建采样核（Catmull-Rom / Mitchell-Netravali / Lanczos2 / Lanczos3）
// ---------------------------------------------------------------------------

float weight_catmull_rom(float d) {
    float x = abs(d);
    if (x < 1.0) {
        return (1.5 * x - 2.5) * x * x + 1.0;
    }
    if (x < 2.0) {
        return ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0;
    }
    return 0.0;
}

float weight_mitchell(float d) {
    float x = abs(d);
    if (x < 1.0) {
        return ((7.0 * x - 12.0) * x * x + (16.0 / 3.0)) * (1.0 / 6.0);
    }
    if (x < 2.0) {
        return ((((-7.0 / 3.0) * x + 12.0) * x - 20.0) * x + (32.0 / 3.0)) * (1.0 / 6.0);
    }
    return 0.0;
}

float weight_lanczos(float d, float a) {
    float x = abs(d);
    if (x < 1e-5) {
        return 1.0;
    }
    if (x >= a) {
        return 0.0;
    }
    float pix = 3.14159265358979323846 * x;
    return (sin(pix) / pix) * (sin(pix / a) / (pix / a));
}

// 按 UV 寻址模式将整数纹素索引折叠至有效范围 `[0, dim - 1]`。
// 严禁对可能为负的 `idx` 执行有符号 `%`（负数取余在不同后端上可能降级为无符号取余，
// 导致 `idx = -1` 在非 2 的幂尺寸下跳变到图内无关行/列，在镜像交界产生异色接缝）。
int wrap_texel_index(int idx, int dim, uint address_mode) {
    if (dim <= 1) {
        return 0;
    }
    uint udim = uint(dim);
    if (address_mode == IMAGE_ADDRESS_REPEAT) {
        if (idx >= 0 && idx < dim) {
            return idx;
        }
        uint um = (idx >= 0)
            ? (uint(idx) % udim)
            : ((udim - (uint(-idx) % udim)) % udim);
        return int(um);
    }
    if (address_mode == IMAGE_ADDRESS_MIRRORED_REPEAT) {
        if (idx >= 0 && idx < dim) {
            return idx;
        }
        uint uperiod = udim * 2u;
        uint um = (idx >= 0)
            ? (uint(idx) % uperiod)
            : ((uperiod - (uint(-idx) % uperiod)) % uperiod);
        uint mirrored = (um >= udim) ? (uperiod - 1u - um) : um;
        return int(mirrored);
    }
    return clamp(idx, 0, dim - 1);
}

// 将整数纹素索引解析为归一化纹素中心坐标：重复/镜像模式按 `[sub_min, sub_min + sub_dim)` 周期折叠，
// 钳制模式维持子区防渗色区间。
float resolve_texel_uv(
    int texel_idx,
    int sub_min,
    int sub_dim,
    float inv_dim,
    float clamp_lo,
    float clamp_hi,
    uint address_mode
) {
    if (address_mode != IMAGE_ADDRESS_CLAMP_TO_EDGE) {
        int wrapped = sub_min + wrap_texel_index(texel_idx - sub_min, sub_dim, address_mode);
        return (float(wrapped) + 0.5) * inv_dim;
    }
    return clamp((float(texel_idx) + 0.5) * inv_dim, clamp_lo, clamp_hi);
}

// 将图集子区整数纹素索引折叠或钳制到 `[sub_min, sub_min + sub_dim)` 有效纹素域，供 `Load` 精确读取。
int resolve_texel_index(int texel_idx, int sub_min, int sub_dim, uint address_mode) {
    if (address_mode != IMAGE_ADDRESS_CLAMP_TO_EDGE) {
        return sub_min + wrap_texel_index(texel_idx - sub_min, sub_dim, address_mode);
    }
    return clamp(texel_idx, sub_min, sub_min + sub_dim - 1);
}

// 在指定整数 Mip 层级按保守内收子区范围执行 4-tap 精确连续回绕/镜像双线性采样。
float4 sample_subrect_tile_bilinear_at_mip(
    uint layer,
    float2 uv,
    float2 uv_lo,
    float2 uv_hi,
    uint address_mode,
    int mip_i
) {
    int2 tex_dim = atlas_rgba_size(layer, mip_i);
    float2 tex_size = float2(tex_dim);

    int2 sub_min = clamp(int2(ceil(uv_lo * tex_size - 1e-4)), int2(0), tex_dim - int2(1));
    int2 sub_max = clamp(int2(floor(uv_hi * tex_size + 1e-4)), sub_min + int2(1), tex_dim);
    int2 sub_dim = max(sub_max - sub_min, int2(1));

    float2 uv_span_safe = max(uv_hi - uv_lo, float2(1e-6));
    float2 local_uv = clamp((uv - uv_lo) / uv_span_safe, float2(0.0), float2(1.0));
    float2 pos = float2(sub_min) + local_uv * float2(sub_dim) - 0.5;
    int2 base = int2(floor(pos));
    float2 f = pos - float2(base);
    int wx0 = resolve_texel_index(base.x, sub_min.x, sub_dim.x, address_mode);
    int wx1 = resolve_texel_index(base.x + 1, sub_min.x, sub_dim.x, address_mode);
    int wy0 = resolve_texel_index(base.y, sub_min.y, sub_dim.y, address_mode);
    int wy1 = resolve_texel_index(base.y + 1, sub_min.y, sub_dim.y, address_mode);
    float2 inv_tex = 1.0 / tex_size;
    float sample_lod = float(mip_i);
    // 保守内收整型索引后的精确纹素中心坐标：避免 Mesa llvmpipe (Vulkan 1.4.318) 在非一致层 + mip>=1 下
    // `texelFetch` 偶发返回 (0,0,0,0) 暴露背景色，同时仍严格隔离相邻图集格毒边。
    float4 c00 = u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel((float2(wx0, wy0) + 0.5) * inv_tex, sample_lod);
    float4 c10 = u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel((float2(wx1, wy0) + 0.5) * inv_tex, sample_lod);
    float4 c01 = u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel((float2(wx0, wy1) + 0.5) * inv_tex, sample_lod);
    float4 c11 = u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel((float2(wx1, wy1) + 0.5) * inv_tex, sample_lod);
    return lerp(lerp(c00, c10, f.x), lerp(c01, c11, f.x), f.y);
}

// 按 7 档滤波模式与 UV 寻址模式采样 `u_atlas_rgba[layer]`；支持整图与图集子区的重复/镜像连续滤波、隐式 Mip LOD 估算与半纹素防渗色钳制。
float4 sample_image_filtered(
    uint layer,
    float2 uv,
    float2 uv_lo,
    float2 uv_hi,
    uint filter_mode,
    bool halo_uv,
    uint address_mode,
    bool subrect_tile,
    float2 tile_grid_dx,
    float2 tile_grid_dy,
    bool explicit_mip,
    float mip_level,
    bool linear_input
) {
    int levels = atlas_rgba_levels(layer);
    float max_lod = float(levels - 1);
    float lod = clamp(mip_level, 0.0, max_lod);
    bool is_edge_clamped = !halo_uv && address_mode == IMAGE_ADDRESS_CLAMP_TO_EDGE;
    if ((filter_mode == IMAGE_FILTER_BILINEAR || filter_mode == IMAGE_FILTER_TRILINEAR)
        && !subrect_tile
        && !is_edge_clamped) {
        if (explicit_mip) {
            return u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel(uv, lod);
        }
        return u_atlas_rgba[NonUniformResourceIndex(layer)].Sample(uv);
    }
    int mip_i = explicit_mip ? clamp(int(floor(lod + 0.5)), 0, levels - 1) : 0;
    float sample_lod = explicit_mip ? lod : 0.0;
    if (!explicit_mip && subrect_tile && address_mode != IMAGE_ADDRESS_CLAMP_TO_EDGE && levels > 1) {
        float2 base_size = float2(atlas_rgba_size(layer, 0));
        float2 uv_span = (uv_hi - uv_lo) * base_size;
        float2 dx = tile_grid_dx * uv_span;
        float2 dy = tile_grid_dy * uv_span;
        float rho_sq = max(dot(dx, dx), dot(dy, dy));
        float implicit_lod = clamp(0.5 * log2(max(rho_sq, 1e-12)), 0.0, max_lod);
        if (filter_mode == IMAGE_FILTER_BILINEAR || filter_mode == IMAGE_FILTER_TRILINEAR) {
            int mip0 = clamp(int(floor(implicit_lod)), 0, levels - 1);
            int mip1 = min(mip0 + 1, levels - 1);
            float lod_frac = implicit_lod - float(mip0);
            float4 col0 = sample_subrect_tile_bilinear_at_mip(
                layer, uv, uv_lo, uv_hi, address_mode, mip0
            );
            if (mip0 == mip1 || lod_frac <= 1e-4) {
                return col0;
            }
            float4 col1 = sample_subrect_tile_bilinear_at_mip(
                layer, uv, uv_lo, uv_hi, address_mode, mip1
            );
            return lerp(col0, col1, lod_frac);
        }
        mip_i = clamp(int(floor(implicit_lod + 0.5)), 0, levels - 1);
        sample_lod = float(mip_i);
    }
    int2 tex_dim = atlas_rgba_size(layer, mip_i);
    float2 tex_size = float2(tex_dim);
    float2 inv_tex = 1.0 / tex_size;
    float2 half_texel = 0.5 * inv_tex;
    float2 clamp_lo = halo_uv ? half_texel : (uv_lo + half_texel);
    float2 clamp_hi = halo_uv ? (float2(1.0) - half_texel) : (uv_hi - half_texel);
    float2 mid_uv = 0.5 * (clamp_lo + clamp_hi);
    clamp_lo = min(clamp_lo, mid_uv);
    clamp_hi = max(clamp_hi, mid_uv);

    int2 sub_min = int2(0);
    int2 sub_dim = tex_dim;
    float2 subrect_local_uv = uv;
    if (subrect_tile) {
        sub_min = clamp(int2(ceil(uv_lo * tex_size - 1e-4)), int2(0), tex_dim - int2(1));
        int2 sub_max = clamp(int2(floor(uv_hi * tex_size + 1e-4)), sub_min + int2(1), tex_dim);
        sub_dim = max(sub_max - sub_min, int2(1));
        float2 uv_span_safe = max(uv_hi - uv_lo, float2(1e-6));
        subrect_local_uv = clamp((uv - uv_lo) / uv_span_safe, float2(0.0), float2(1.0));
    }
    if (filter_mode == IMAGE_FILTER_BILINEAR || filter_mode == IMAGE_FILTER_TRILINEAR) {
        if (subrect_tile && address_mode != IMAGE_ADDRESS_CLAMP_TO_EDGE) {
            float2 pos = float2(sub_min) + subrect_local_uv * float2(sub_dim) - 0.5;
            int2 base = int2(floor(pos));
            float2 f = pos - float2(base);
            int wx0 = resolve_texel_index(base.x, sub_min.x, sub_dim.x, address_mode);
            int wx1 = resolve_texel_index(base.x + 1, sub_min.x, sub_dim.x, address_mode);
            int wy0 = resolve_texel_index(base.y, sub_min.y, sub_dim.y, address_mode);
            int wy1 = resolve_texel_index(base.y + 1, sub_min.y, sub_dim.y, address_mode);
            float4 c00 = u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(wx0, wy0, mip_i));
            float4 c10 = u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(wx1, wy0, mip_i));
            float4 c01 = u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(wx0, wy1, mip_i));
            float4 c11 = u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(wx1, wy1, mip_i));
            return lerp(lerp(c00, c10, f.x), lerp(c01, c11, f.x), f.y);
        }
        float2 safe_uv = clamp(uv, clamp_lo, clamp_hi);
        if (explicit_mip) {
            return u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel(safe_uv, lod);
        }
        return u_atlas_rgba[NonUniformResourceIndex(layer)].Sample(safe_uv);
    }

    if (filter_mode == IMAGE_FILTER_NEAREST) {
        if (subrect_tile) {
            int2 ti = int2(floor(float2(sub_min) + subrect_local_uv * float2(sub_dim)));
            int wx = resolve_texel_index(ti.x, sub_min.x, sub_dim.x, address_mode);
            int wy = resolve_texel_index(ti.y, sub_min.y, sub_dim.y, address_mode);
            return u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(wx, wy, mip_i));
        }
        int2 ti = int2(floor(uv * tex_size));
        float sx = resolve_texel_uv(ti.x, sub_min.x, sub_dim.x, inv_tex.x, clamp_lo.x, clamp_hi.x, address_mode);
        float sy = resolve_texel_uv(ti.y, sub_min.y, sub_dim.y, inv_tex.y, clamp_lo.y, clamp_hi.y, address_mode);
        return u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel(float2(sx, sy), sample_lod);
    }

    float2 pos = subrect_tile
        ? (float2(sub_min) + subrect_local_uv * float2(sub_dim) - 0.5)
        : (uv * tex_size - 0.5);
    int2 base = int2(floor(pos));
    float2 f = pos - float2(base);

    if (filter_mode == IMAGE_FILTER_LANCZOS3) {
        float wx[6];
        float wy[6];
        for (int i = 0; i < 6; ++i) {
            float offset = float(i - 2);
            wx[i] = weight_lanczos(f.x - offset, 3.0);
            wy[i] = weight_lanczos(f.y - offset, 3.0);
        }
        float4 acc = float4(0.0);
        float w_sum = 0.0;
        for (int j = 0; j < 6; ++j) {
            float wj = wy[j];
            if (subrect_tile) {
                int iy = resolve_texel_index(base.y + j - 2, sub_min.y, sub_dim.y, address_mode);
                for (int i = 0; i < 6; ++i) {
                    int ix = resolve_texel_index(base.x + i - 2, sub_min.x, sub_dim.x, address_mode);
                    float w = wx[i] * wj;
                    acc += u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(ix, iy, mip_i)) * w;
                    w_sum += w;
                }
            } else {
                float sy = resolve_texel_uv(
                    base.y + j - 2, sub_min.y, sub_dim.y, inv_tex.y, clamp_lo.y, clamp_hi.y, address_mode
                );
                for (int i = 0; i < 6; ++i) {
                    float sx = resolve_texel_uv(
                        base.x + i - 2, sub_min.x, sub_dim.x, inv_tex.x, clamp_lo.x, clamp_hi.x, address_mode
                    );
                    float w = wx[i] * wj;
                    acc += u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel(float2(sx, sy), sample_lod) * w;
                    w_sum += w;
                }
            }
        }
        float4 res = acc / max(w_sum, 1e-6);
        return (linear_input || explicit_mip) ? res : clamp(res, float4(0.0), float4(1.0));
    }

    float wx[4];
    float wy[4];
    for (int i = 0; i < 4; ++i) {
        float offset = float(i - 1);
        float dx = f.x - offset;
        float dy = f.y - offset;
        if (filter_mode == IMAGE_FILTER_MITCHELL) {
            wx[i] = weight_mitchell(dx);
            wy[i] = weight_mitchell(dy);
        } else if (filter_mode == IMAGE_FILTER_LANCZOS2) {
            wx[i] = weight_lanczos(dx, 2.0);
            wy[i] = weight_lanczos(dy, 2.0);
        } else {
            wx[i] = weight_catmull_rom(dx);
            wy[i] = weight_catmull_rom(dy);
        }
    }
    float4 acc = float4(0.0);
    float w_sum = 0.0;
    for (int j = 0; j < 4; ++j) {
        float wj = wy[j];
        if (subrect_tile) {
            int iy = resolve_texel_index(base.y + j - 1, sub_min.y, sub_dim.y, address_mode);
            for (int i = 0; i < 4; ++i) {
                int ix = resolve_texel_index(base.x + i - 1, sub_min.x, sub_dim.x, address_mode);
                float w = wx[i] * wj;
                acc += u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(ix, iy, mip_i)) * w;
                w_sum += w;
            }
        } else {
            float sy = resolve_texel_uv(
                base.y + j - 1, sub_min.y, sub_dim.y, inv_tex.y, clamp_lo.y, clamp_hi.y, address_mode
            );
            for (int i = 0; i < 4; ++i) {
                float sx = resolve_texel_uv(
                    base.x + i - 1, sub_min.x, sub_dim.x, inv_tex.x, clamp_lo.x, clamp_hi.x, address_mode
                );
                float w = wx[i] * wj;
                acc += u_atlas_rgba[NonUniformResourceIndex(layer)].SampleLevel(float2(sx, sy), sample_lod) * w;
                w_sum += w;
            }
        }
    }
    float4 res = acc / max(w_sum, 1e-6);
    return (linear_input || explicit_mip) ? res : clamp(res, float4(0.0), float4(1.0));
}

// ---------------------------------------------------------------------------
// 9 步 HDR 扩展检视管线（与 Rust `HdrInspectorParams::evaluate_texel` 100% 数学一致）
// ---------------------------------------------------------------------------

// 使用 `Load` 精确读取原始未滤波纹素，供诊断判定使用，杜绝高阶核负瓣假负值与 NaN 扩散。
float4 sample_image_raw_texel(
    uint layer,
    float2 uv,
    float2 uv_lo,
    float2 uv_hi,
    uint address_mode,
    bool subrect_tile,
    float2 tile_grid_dx,
    float2 tile_grid_dy,
    bool explicit_mip,
    float mip_level
) {
    int levels = atlas_rgba_levels(layer);
    int mip_i = explicit_mip ? clamp(int(floor(max(mip_level, 0.0) + 0.5)), 0, levels - 1) : 0;
    if (!explicit_mip && subrect_tile && address_mode != IMAGE_ADDRESS_CLAMP_TO_EDGE && levels > 1) {
        float2 base_size = float2(atlas_rgba_size(layer, 0));
        float2 uv_span = (uv_hi - uv_lo) * base_size;
        float2 dx = tile_grid_dx * uv_span;
        float2 dy = tile_grid_dy * uv_span;
        float rho_sq = max(dot(dx, dx), dot(dy, dy));
        float implicit_lod = clamp(0.5 * log2(max(rho_sq, 1e-12)), 0.0, float(levels - 1));
        mip_i = clamp(int(floor(implicit_lod + 0.5)), 0, levels - 1);
    }
    int2 tex_dim = atlas_rgba_size(layer, mip_i);
    float2 tex_size = float2(tex_dim);
    int2 sub_min = int2(0);
    int2 sub_dim = tex_dim;
    int2 ti = int2(floor(uv * tex_size));
    if (subrect_tile || any(uv_lo > float2(0.0)) || any(uv_hi < float2(1.0))) {
        sub_min = clamp(int2(ceil(uv_lo * tex_size - 1e-4)), int2(0), tex_dim - int2(1));
        int2 sub_max = clamp(int2(floor(uv_hi * tex_size + 1e-4)), sub_min + int2(1), tex_dim);
        sub_dim = max(sub_max - sub_min, int2(1));
        float2 uv_span_safe = max(uv_hi - uv_lo, float2(1e-6));
        float2 local_uv = clamp((uv - uv_lo) / uv_span_safe, float2(0.0), float2(1.0));
        ti = int2(floor(float2(sub_min) + local_uv * float2(sub_dim)));
    }
    int wx = resolve_texel_index(ti.x, sub_min.x, sub_dim.x, address_mode);
    int wy = resolve_texel_index(ti.y, sub_min.y, sub_dim.y, address_mode);
    return u_atlas_rgba[NonUniformResourceIndex(layer)].Load(int3(wx, wy, mip_i));
}

float hdr_sanitize_non_negative(float v) {
    if (isnan(v) || v <= 0.0) {
        return 0.0;
    }
    if (isinf(v)) {
        return 1.0e6;
    }
    return v;
}

float hdr_safe_srgb_to_linear_ch(float v) {
    if (isnan(v) || isinf(v) || v <= 0.0) {
        return 0.0;
    }
    if (v >= 1.0) {
        return 1.0;
    }
    return (v <= 0.04045) ? (v / 12.92) : pow((v + 0.055) / 1.055, 2.4);
}

float3 hdr_safe_srgb_to_linear(float3 c) {
    return float3(
        hdr_safe_srgb_to_linear_ch(c.r),
        hdr_safe_srgb_to_linear_ch(c.g),
        hdr_safe_srgb_to_linear_ch(c.b)
    );
}

float hdr_aces_filmic_ch(float x) {
    float num = x * (2.51 * x + 0.03);
    float den = x * (2.43 * x + 0.59) + 0.14;
    if (den <= 0.0 || isnan(num) || isinf(num) || isnan(den) || isinf(den)) {
        return 1.0;
    }
    return clamp(num / den, 0.0, 1.0);
}

float3 hdr_agx_tone_map(float3 rgb) {
    static const float3 INSET_R = float3(0.84247906, 0.0784336, 0.07922375);
    static const float3 INSET_G = float3(0.04232824, 0.87846863, 0.07916613);
    static const float3 INSET_B = float3(0.042375655, 0.0784336, 0.879143);
    static const float3 OUTSET_R = float3(1.196879, -0.09802088, -0.09902974);
    static const float3 OUTSET_G = float3(-0.05289685, 1.1519031, -0.09896118);
    static const float3 OUTSET_B = float3(-0.052971636, -0.09804345, 1.1510737);
    static const float MIN_EV = -12.47393;
    static const float MAX_EV = 4.026069;

    float3 inset = float3(dot(INSET_R, rgb), dot(INSET_G, rgb), dot(INSET_B, rgb));
    float3 log_v = clamp(log2(max(inset, float3(1.0e-10))), float3(MIN_EV), float3(MAX_EV));
    float3 x = (log_v - float3(MIN_EV)) / (MAX_EV - MIN_EV);
    float3 x2 = x * x;
    float3 x4 = x2 * x2;
    float3 work = clamp(
        15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x
            + 0.4298 * x2 + 0.1191 * x - 0.00232,
        float3(0.0),
        float3(1.0)
    );
    float3 encoded = clamp(
        float3(dot(OUTSET_R, work), dot(OUTSET_G, work), dot(OUTSET_B, work)),
        float3(0.0),
        float3(1.0)
    );
    return clamp(pow(encoded, float3(2.2)), float3(0.0), float3(1.0));
}

float3 hdr_khronos_pbr_neutral(float3 rgb) {
    static const float START_COMPRESSION = 0.8 - 0.04;
    static const float DESATURATION = 0.15;

    float x = min(rgb.r, min(rgb.g, rgb.b));
    float offset = x < 0.08 ? (x - 6.25 * x * x) : 0.04;
    float3 c = rgb - float3(offset);

    float peak = max(c.r, max(c.g, c.b));
    if (peak < START_COMPRESSION) {
        return clamp(c, float3(0.0), float3(1.0));
    }

    float d = 1.0 - START_COMPRESSION;
    float new_peak = 1.0 - d * d / (peak + d - START_COMPRESSION);
    c *= (new_peak / peak);

    float g = 1.0 / (DESATURATION * (peak - new_peak) + 1.0);
    return clamp(c * g + float3(new_peak * (1.0 - g)), float3(0.0), float3(1.0));
}

float3 hdr_reinhard_extended(float3 rgb, float white_point) {
    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    if (luma <= 1.0e-7) {
        return float3(0.0);
    }
    float lw = (!isnan(white_point) && !isinf(white_point) && white_point > 1.0e-3)
        ? white_point
        : 4.0;
    float lw2 = lw * lw;
    float luma_out = (luma * (1.0 + luma / lw2)) / (1.0 + luma);
    return clamp(rgb * (luma_out / luma), float3(0.0), float3(1.0));
}

float3 hdr_apply_tone_map(float3 rgb, uint op, float white_point) {
    float3 s = float3(
        hdr_sanitize_non_negative(rgb.r),
        hdr_sanitize_non_negative(rgb.g),
        hdr_sanitize_non_negative(rgb.b)
    );
    if (op == INSPECTOR_TONEMAP_ACES_FILMIC) {
        return float3(
            hdr_aces_filmic_ch(s.r),
            hdr_aces_filmic_ch(s.g),
            hdr_aces_filmic_ch(s.b)
        );
    }
    if (op == INSPECTOR_TONEMAP_AGX) {
        return hdr_agx_tone_map(s);
    }
    if (op == INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL) {
        return hdr_khronos_pbr_neutral(s);
    }
    if (op == INSPECTOR_TONEMAP_REINHARD_EXTENDED) {
        return hdr_reinhard_extended(s, white_point);
    }
    return clamp(s, float3(0.0), float3(1.0));
}

float3 hdr_reconstruct_normal_z(float x_in, float y_in, bool is_signed, bool flip_green) {
    float xr = (isnan(x_in) || isinf(x_in)) ? 0.0 : x_in;
    float yr = (isnan(y_in) || isinf(y_in)) ? 0.0 : y_in;
    float nx = is_signed ? clamp(xr, -1.0, 1.0) : clamp(xr * 2.0 - 1.0, -1.0, 1.0);
    float ny = is_signed ? clamp(yr, -1.0, 1.0) : clamp(yr * 2.0 - 1.0, -1.0, 1.0);
    if (flip_green) {
        ny = -ny;
    }
    float nz = sqrt(max(1.0 - nx * nx - ny * ny, 0.0));
    float len = length(float3(nx, ny, nz));
    return len > 1.0e-6 ? (float3(nx, ny, nz) / len) : float3(0.0, 0.0, 1.0);
}

// 输出适配硬件 `*_SRGB` 交换链的线性 RGB：
// - `srgb_output == true`：返回线性值（按需叠加 gamma），由硬件 `*_SRGB` 完成 sRGB 编码；
// - `srgb_output == false`：计算编码值后再经 `srgb_to_linear` 预补偿，抵消硬件 sRGB 编码。
float3 hdr_encode_output_linear(float3 c, bool srgb_output, float gamma) {
    float3 clamped = float3(
        (isnan(c.r) || isinf(c.r)) ? 0.0 : clamp(c.r, 0.0, 1.0),
        (isnan(c.g) || isinf(c.g)) ? 0.0 : clamp(c.g, 0.0, 1.0),
        (isnan(c.b) || isinf(c.b)) ? 0.0 : clamp(c.b, 0.0, 1.0)
    );
    bool has_gamma = !isnan(gamma) && !isinf(gamma) && gamma > 1.0e-3 && abs(gamma - 1.0) > 1.0e-4;
    float3 adjusted = clamped;
    if (has_gamma) {
        float inv_g = 1.0 / max(gamma, 1.0e-4);
        adjusted = float3(
            clamped.r <= 0.0 ? 0.0 : clamp(pow(clamped.r, inv_g), 0.0, 1.0),
            clamped.g <= 0.0 ? 0.0 : clamp(pow(clamped.g, inv_g), 0.0, 1.0),
            clamped.b <= 0.0 ? 0.0 : clamp(pow(clamped.b, inv_g), 0.0, 1.0)
        );
    }
    return srgb_output ? adjusted : hdr_safe_srgb_to_linear(adjusted);
}

float4 evaluate_extended_inspector(float4 sampled, float4 raw_texel, InspectorParams ext, float2 frag_xy) {
    bool diag_enabled = (ext.flags & INSPECTOR_FLAG_DIAG_ENABLED) != 0u;
    float threshold = (!isnan(ext.overexposure_threshold) && !isinf(ext.overexposure_threshold))
        ? ext.overexposure_threshold
        : 1.0;

    bool is_nan = any(isnan(raw_texel));
    bool is_inf = any(isinf(raw_texel));
    bool is_negative =
        (!isnan(raw_texel.r) && !isinf(raw_texel.r) && raw_texel.r < 0.0) ||
        (!isnan(raw_texel.g) && !isinf(raw_texel.g) && raw_texel.g < 0.0) ||
        (!isnan(raw_texel.b) && !isinf(raw_texel.b) && raw_texel.b < 0.0);
    bool is_overexposed =
        (!isnan(raw_texel.r) && !isinf(raw_texel.r) && raw_texel.r > threshold) ||
        (!isnan(raw_texel.g) && !isinf(raw_texel.g) && raw_texel.g > threshold) ||
        (!isnan(raw_texel.b) && !isinf(raw_texel.b) && raw_texel.b > threshold);

    // 1. RenderDoc 级硬异常诊断叠加（NaN / ±Inf / 负值），警示色经 srgb_to_linear 预补偿输出。
    if (diag_enabled) {
        if ((ext.flags & INSPECTOR_FLAG_DIAG_NAN) != 0u && is_nan) {
            return float4(hdr_safe_srgb_to_linear(float3(1.0, 0.0, 1.0)), 1.0);
        }
        if ((ext.flags & INSPECTOR_FLAG_DIAG_INF) != 0u && is_inf) {
            return float4(hdr_safe_srgb_to_linear(float3(0.0, 1.0, 1.0)), 1.0);
        }
        if ((ext.flags & INSPECTOR_FLAG_DIAG_NEGATIVE) != 0u && is_negative) {
            return float4(hdr_safe_srgb_to_linear(float3(72.0 / 255.0, 48.0 / 255.0, 1.0)), 1.0);
        }
    }

    bool snorm_remap = (ext.flags & INSPECTOR_FLAG_SNORM_REMAP) != 0u;
    bool flip_green = (ext.flags & INSPECTOR_FLAG_FLIP_NORMAL_GREEN) != 0u;

    // 2. 法线贴图 Z 轴重建模式。
    if (ext.normal_mode != INSPECTOR_NORMAL_NONE) {
        float x_ch = (ext.normal_mode == INSPECTOR_NORMAL_DXT5NM) ? sampled.a : sampled.r;
        float y_ch = sampled.g;
        float3 n = hdr_reconstruct_normal_z(x_ch, y_ch, snorm_remap, flip_green);
        float3 disp = n * 0.5 + float3(0.5);
        float3 out_srgb = disp;
        if (ext.channel_mode == INSPECTOR_CHANNEL_RED) {
            out_srgb = float3(disp.r);
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_GREEN) {
            out_srgb = float3(disp.g);
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_BLUE) {
            out_srgb = float3(disp.b);
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_ALPHA) {
            out_srgb = float3(1.0);
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_LUMA) {
            out_srgb = float3(clamp(dot(disp, float3(0.2126, 0.7152, 0.0722)), 0.0, 1.0));
        }
        return float4(hdr_safe_srgb_to_linear(out_srgb), 1.0);
    }

    // 3. 源数据空间归一化。
    float3 rgb = ((ext.flags & INSPECTOR_FLAG_SOURCE_SRGB) != 0u)
        ? hdr_safe_srgb_to_linear(sampled.rgb)
        : sampled.rgb;
    float alpha = (isnan(sampled.a) || isinf(sampled.a)) ? 1.0 : clamp(sampled.a, 0.0, 1.0);

    // 4. Alpha 语义处理（在线性空间反预乘或强制不透明）。
    if (ext.alpha_mode == INSPECTOR_ALPHA_OPAQUE) {
        alpha = 1.0;
    } else if (ext.alpha_mode == INSPECTOR_ALPHA_PREMULTIPLIED) {
        rgb = (alpha > 1.0e-5) ? (rgb / alpha) : float3(0.0);
    }

    // 5. SNORM [-1, 1] -> [0, 1] 偏置重映射。
    if (snorm_remap) {
        rgb = rgb * 0.5 + float3(0.5);
    }

    // 6. 值域映射（Range Control）[range_min, range_max] -> [0, 1]。
    if ((ext.flags & INSPECTOR_FLAG_RANGE_ENABLED) != 0u) {
        float span = ext.range_max - ext.range_min;
        if (!isnan(span) && !isinf(span) && abs(span) > 1.0e-7) {
            rgb = (rgb - float3(ext.range_min)) / span;
        }
    }

    // 7. 曝光 EV 乘法（2^EV）。
    float ev = clamp(ext.exposure_ev, -12.0, 12.0);
    float exposure_scale = abs(ev) > 1.0e-6 ? exp2(ev) : 1.0;
    rgb *= exposure_scale;

    // 8. 通道隔离、HDR 色调映射与 sRGB/Gamma 输出曲线编码。
    bool srgb_output = (ext.flags & INSPECTOR_FLAG_SRGB_OUTPUT) != 0u;
    float3 out_linear;
    float out_a = 1.0;
    if (ext.channel_mode == INSPECTOR_CHANNEL_ALPHA) {
        out_linear = hdr_safe_srgb_to_linear(float3(alpha));
        out_a = 1.0;
    } else {
        float3 tm = hdr_apply_tone_map(rgb, ext.tone_map_op, ext.reinhard_white_point);
        if (ext.channel_mode == INSPECTOR_CHANNEL_RGBA) {
            out_linear = hdr_encode_output_linear(tm, srgb_output, ext.gamma);
            out_a = alpha;
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_RGB) {
            out_linear = hdr_encode_output_linear(tm, srgb_output, ext.gamma);
            out_a = 1.0;
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_RED) {
            out_linear = hdr_encode_output_linear(float3(tm.r), srgb_output, ext.gamma);
            out_a = 1.0;
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_GREEN) {
            out_linear = hdr_encode_output_linear(float3(tm.g), srgb_output, ext.gamma);
            out_a = 1.0;
        } else if (ext.channel_mode == INSPECTOR_CHANNEL_BLUE) {
            out_linear = hdr_encode_output_linear(float3(tm.b), srgb_output, ext.gamma);
            out_a = 1.0;
        } else {
            float luma = dot(tm, float3(0.2126, 0.7152, 0.0722));
            out_linear = hdr_encode_output_linear(float3(luma), srgb_output, ext.gamma);
            out_a = 1.0;
        }
    }

    // 9. HDR 过曝（> threshold）屏幕空间斜纹斑马纹叠加。
    if (diag_enabled && (ext.flags & INSPECTOR_FLAG_DIAG_OVEREXPOSED) != 0u && is_overexposed) {
        int2 fp = int2(floor(frag_xy));
        int sum_xy = fp.x + fp.y;
        int band = (sum_xy >= 0) ? (sum_xy / 4) : ((sum_xy - 3) / 4);
        bool stripe = (band & 1) == 0;
        if (stripe) {
            out_linear = hdr_safe_srgb_to_linear(float3(1.0, 72.0 / 255.0, 24.0 / 255.0));
        } else {
            float3 disp_srgb = linear_to_srgb(out_linear);
            out_linear = hdr_safe_srgb_to_linear(disp_srgb * 0.55);
        }
        out_a = 1.0;
    }

    return float4(out_linear, out_a);
}

// ---------------------------------------------------------------------------
// 双 Bindless 纹理视觉对比与像素差值管线（与 Rust `evaluate_compare_texels` 100% 数学一致）
// ---------------------------------------------------------------------------

float compare_sanitize_finite(float v) {
    return (isnan(v) || isinf(v)) ? 0.0 : v;
}

float compare_sanitize_alpha(float v) {
    return (isnan(v) || isinf(v)) ? 0.0 : clamp(v, 0.0, 1.0);
}

float compare_linear_to_srgb_ch(float v) {
    if (isnan(v) || isinf(v) || v <= 0.0) {
        return 0.0;
    }
    if (v >= 1.0) {
        return 1.0;
    }
    return (v <= 0.0031308) ? (12.92 * v) : (1.055 * pow(v, 1.0 / 2.4) - 0.055);
}

float3 compare_linear_to_srgb(float3 c) {
    return float3(
        compare_linear_to_srgb_ch(c.r),
        compare_linear_to_srgb_ch(c.g),
        compare_linear_to_srgb_ch(c.b)
    );
}

float compare_rec709_luma(float3 rgb) {
    return 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
}

float4 compare_normalize_source_rgba(float4 raw, bool source_is_linear, bool linear_diff_space) {
    float r = compare_sanitize_finite(raw.r);
    float g = compare_sanitize_finite(raw.g);
    float b = compare_sanitize_finite(raw.b);
    float a = compare_sanitize_alpha(raw.a);
    if (linear_diff_space) {
        if (source_is_linear) {
            return float4(r, g, b, a);
        }
        return float4(hdr_safe_srgb_to_linear(float3(r, g, b)), a);
    }
    if (source_is_linear) {
        return float4(compare_linear_to_srgb(float3(r, g, b)), a);
    }
    return float4(clamp(float3(r, g, b), float3(0.0), float3(1.0)), a);
}

float4 compare_display_channel_isolated(float4 rgba, bool linear_space, uint channel_mode) {
    float3 rgb = linear_space
        ? compare_linear_to_srgb(rgba.rgb)
        : clamp(rgba.rgb, float3(0.0), float3(1.0));
    float a = clamp(rgba.a, 0.0, 1.0);
    if (channel_mode == INSPECTOR_CHANNEL_RGBA) {
        return float4(rgb, a);
    }
    if (channel_mode == INSPECTOR_CHANNEL_RGB) {
        return float4(rgb, 1.0);
    }
    if (channel_mode == INSPECTOR_CHANNEL_RED) {
        return float4(float3(rgb.r), 1.0);
    }
    if (channel_mode == INSPECTOR_CHANNEL_GREEN) {
        return float4(float3(rgb.g), 1.0);
    }
    if (channel_mode == INSPECTOR_CHANNEL_BLUE) {
        return float4(float3(rgb.b), 1.0);
    }
    if (channel_mode == INSPECTOR_CHANNEL_ALPHA) {
        return float4(float3(a), 1.0);
    }
    float l = clamp(compare_rec709_luma(rgb), 0.0, 1.0);
    return float4(float3(l), 1.0);
}

float3 compare_turbo_colormap(float t) {
    float x = (isnan(t) || isinf(t)) ? 0.0 : clamp(t, 0.0, 1.0);
    float x2 = x * x;
    float x3 = x2 * x;
    float x4 = x2 * x2;
    float x5 = x4 * x;
    float r = clamp(
        0.13572138 + 4.6153926 * x - 42.660324 * x2 + 132.13109 * x3
            - 152.9424 * x4 + 59.28638 * x5,
        0.0,
        1.0
    );
    float g = clamp(
        0.09140261 + 2.1941884 * x + 4.8429666 * x2 - 14.185033 * x3
            + 4.2772985 * x4 + 2.829566 * x5,
        0.0,
        1.0
    );
    float b = clamp(
        0.1066733 + 12.641946 * x - 60.582047 * x2 + 110.36277 * x3
            - 89.90311 * x4 + 27.34825 * x5,
        0.0,
        1.0
    );
    return float3(r, g, b);
}

float3 compare_false_color_log_colormap(float magnitude) {
    if (isnan(magnitude) || isinf(magnitude) || magnitude <= 1.0e-6) {
        return float3(0.0);
    }
    static const float MIN_LOG2 = -12.0;
    static const float MAX_LOG2 = 6.0;
    float t = clamp((log2(magnitude) - MIN_LOG2) / (MAX_LOG2 - MIN_LOG2), 0.0, 1.0);

    // 6 段高对比停靠色：深靛 → 蓝 → 青 → 黄 → 红 → 白。
    static const float3 STOPS[6] = {
        float3(0.08, 0.02, 0.28),
        float3(0.05, 0.25, 0.85),
        float3(0.0, 0.80, 0.90),
        float3(0.98, 0.90, 0.12),
        float3(0.95, 0.15, 0.08),
        float3(1.0, 1.0, 1.0)
    };
    float scaled = t * 5.0;
    int idx = clamp(int(floor(scaled)), 0, 4);
    float seg_frac = clamp(scaled - float(idx), 0.0, 1.0);
    return lerp(STOPS[idx], STOPS[idx + 1], seg_frac);
}

float compare_rel_abs(float va, float vb) {
    return abs(va - vb) / (max(abs(va), abs(vb)) + COMPARE_REL_EPSILON);
}

// 返回 float4(signed_diff, abs_diff, squared_diff, rel_abs_diff)。
float4 compare_channel_diff_metrics(float4 a, float4 b, uint channel_mode, bool swap_direction) {
    float4 dv = swap_direction ? (b - a) : (a - b);
    if (channel_mode == INSPECTOR_CHANNEL_RGBA) {
        float s = (dv.r + dv.g + dv.b + dv.a) * 0.25;
        float ab = max(max(abs(dv.r), abs(dv.g)), max(abs(dv.b), abs(dv.a)));
        float sq = dot(dv, dv) * 0.25;
        float rl = max(
            max(compare_rel_abs(a.r, b.r), compare_rel_abs(a.g, b.g)),
            max(compare_rel_abs(a.b, b.b), compare_rel_abs(a.a, b.a))
        );
        return float4(s, ab, sq, rl);
    }
    if (channel_mode == INSPECTOR_CHANNEL_RGB) {
        float s = (dv.r + dv.g + dv.b) / 3.0;
        float ab = max(max(abs(dv.r), abs(dv.g)), abs(dv.b));
        float sq = dot(dv.rgb, dv.rgb) / 3.0;
        float rl = max(
            max(compare_rel_abs(a.r, b.r), compare_rel_abs(a.g, b.g)),
            compare_rel_abs(a.b, b.b)
        );
        return float4(s, ab, sq, rl);
    }
    if (channel_mode == INSPECTOR_CHANNEL_RED) {
        float d = dv.r;
        return float4(d, abs(d), d * d, compare_rel_abs(a.r, b.r));
    }
    if (channel_mode == INSPECTOR_CHANNEL_GREEN) {
        float d = dv.g;
        return float4(d, abs(d), d * d, compare_rel_abs(a.g, b.g));
    }
    if (channel_mode == INSPECTOR_CHANNEL_BLUE) {
        float d = dv.b;
        return float4(d, abs(d), d * d, compare_rel_abs(a.b, b.b));
    }
    if (channel_mode == INSPECTOR_CHANNEL_ALPHA) {
        float d = dv.a;
        return float4(d, abs(d), d * d, compare_rel_abs(a.a, b.a));
    }
    float la = compare_rec709_luma(a.rgb);
    float lb = compare_rec709_luma(b.rgb);
    float d = swap_direction ? (lb - la) : (la - lb);
    return float4(d, abs(d), d * d, compare_rel_abs(la, lb));
}

float3 compare_apply_color_map(
    float signed_val,
    float magnitude,
    uint diff_op,
    uint color_map,
    bool colorblind_safe
) {
    if (color_map == COMPARE_COLORMAP_GRAYSCALE) {
        if (diff_op == COMPARE_DIFF_OP_SIGNED) {
            float v = clamp(0.5 + 0.5 * clamp(signed_val, -1.0, 1.0), 0.0, 1.0);
            return float3(v);
        }
        return float3(clamp(magnitude, 0.0, 1.0));
    }
    if (color_map == COMPARE_COLORMAP_POS_NEG) {
        float s = clamp(signed_val, -1.0, 1.0);
        if (colorblind_safe) {
            if (s >= 0.0) {
                return float3(0.0, 0.45 * s, 0.90 * s);
            }
            float n = -s;
            return float3(0.95 * n, 0.50 * n, 0.0);
        }
        if (s >= 0.0) {
            return float3(0.0, s, 0.0);
        }
        return float3(-s, 0.0, 0.0);
    }
    if (color_map == COMPARE_COLORMAP_TURBO) {
        return compare_turbo_colormap(magnitude);
    }
    return compare_false_color_log_colormap(magnitude);
}

// 统一求解卷帘归一化坐标：支持子视口局部裁剪矩形（`COMPARE_FLAG_WIPE_CLIP_RECT`，
// 逻辑坐标下归一化，与 DPI 解耦）、整窗屏幕空间及图元局部 UV 三级路径。
float compute_compare_wipe_coord(float2 local_uv, float2 frag_xy, CompareDiffParams cmp) {
    bool vertical_wipe = (cmp.flags & COMPARE_FLAG_VERTICAL_WIPE) != 0u;
    bool screen_space_wipe = (cmp.flags & COMPARE_FLAG_SCREEN_SPACE_WIPE) != 0u;
    bool wipe_clip_rect = (cmp.flags & COMPARE_FLAG_WIPE_CLIP_RECT) != 0u;
    if (wipe_clip_rect) {
        float dpi = (!isnan(pc.dpi_scale) && !isinf(pc.dpi_scale) && pc.dpi_scale > 1e-4)
            ? pc.dpi_scale
            : 1.0;
        float2 logical_xy = frag_xy / dpi;
        float axis_pos = vertical_wipe ? logical_xy.y : logical_xy.x;
        float origin = (!isnan(cmp.threshold) && !isinf(cmp.threshold)) ? cmp.threshold : 0.0;
        float extent = (!isnan(cmp.checker_size) && !isinf(cmp.checker_size) && cmp.checker_size > 1e-4)
            ? cmp.checker_size
            : 1.0;
        return clamp((axis_pos - origin) / extent, 0.0, 1.0);
    }
    if (screen_space_wipe) {
        float2 wipe_uv = clamp(frag_xy / max(pc.viewport_size, float2(1.0)), float2(0.0), float2(1.0));
        return vertical_wipe ? wipe_uv.y : wipe_uv.x;
    }
    return vertical_wipe ? local_uv.y : local_uv.x;
}

// 返回显示域 sRGB [0.0, 1.0] RGBA（与 Rust `evaluate_compare_texels` 严格对齐）。
float4 evaluate_compare_diff(
    float4 primary_rgba,
    float4 second_rgba,
    float2 local_uv,
    float2 frag_xy,
    CompareDiffParams cmp
) {
    bool linear_diff_space = (cmp.flags & COMPARE_FLAG_LINEAR_DIFF_SPACE) != 0u;
    bool swap_direction = (cmp.flags & COMPARE_FLAG_SWAP_DIRECTION) != 0u;
    bool colorblind_safe = (cmp.flags & COMPARE_FLAG_COLORBLIND_SAFE) != 0u;
    bool alpha_checkerboard = (cmp.flags & COMPARE_FLAG_ALPHA_CHECKERBOARD) != 0u;
    bool vertical_wipe = (cmp.flags & COMPARE_FLAG_VERTICAL_WIPE) != 0u;
    bool screen_space_wipe = (cmp.flags & COMPARE_FLAG_SCREEN_SPACE_WIPE) != 0u;
    bool second_linear_source = (cmp.flags & COMPARE_FLAG_SECOND_LINEAR_SOURCE) != 0u;
    bool primary_linear_source = (cmp.flags & COMPARE_FLAG_PRIMARY_LINEAR_SOURCE) != 0u;

    float4 a = compare_normalize_source_rgba(primary_rgba, primary_linear_source, linear_diff_space);
    float4 b = compare_normalize_source_rgba(second_rgba, second_linear_source, linear_diff_space);

    if (cmp.mode == COMPARE_MODE_WIPE) {
        float split = (isnan(cmp.split_or_alpha) || isinf(cmp.split_or_alpha))
            ? 0.5
            : clamp(cmp.split_or_alpha, 0.0, 1.0);
        float coord = compute_compare_wipe_coord(local_uv, frag_xy, cmp);
        float4 chosen = (coord < split) ? a : b;
        return compare_display_channel_isolated(chosen, linear_diff_space, cmp.channel_mode);
    }
    if (cmp.mode == COMPARE_MODE_BLEND) {
        float t = (isnan(cmp.split_or_alpha) || isinf(cmp.split_or_alpha))
            ? 0.5
            : clamp(cmp.split_or_alpha, 0.0, 1.0);
        float4 blended = lerp(a, b, t);
        return compare_display_channel_isolated(blended, linear_diff_space, cmp.channel_mode);
    }
    if (cmp.mode == COMPARE_MODE_BLINK) {
        bool show_a = isnan(cmp.split_or_alpha) || isinf(cmp.split_or_alpha) || cmp.split_or_alpha < 0.5;
        float4 chosen = show_a ? a : b;
        return compare_display_channel_isolated(chosen, linear_diff_space, cmp.channel_mode);
    }
    if (cmp.mode == COMPARE_MODE_CHECKERBOARD) {
        float cell = (!isnan(cmp.checker_size) && !isinf(cmp.checker_size) && cmp.checker_size >= 1.0)
            ? cmp.checker_size
            : 1.0;
        int cx = int(floor(frag_xy.x / cell));
        int cy = int(floor(frag_xy.y / cell));
        bool pick_a = ((cx + cy) & 1) == 0;
        float4 chosen = pick_a ? a : b;
        return compare_display_channel_isolated(chosen, linear_diff_space, cmp.channel_mode);
    }

    float4 metrics = compare_channel_diff_metrics(a, b, cmp.channel_mode, swap_direction);
    float gain = (!isnan(cmp.gain) && !isinf(cmp.gain) && cmp.gain > 0.0) ? cmp.gain : 1.0;
    float threshold = (!isnan(cmp.threshold) && !isinf(cmp.threshold) && cmp.threshold > 0.0)
        ? cmp.threshold
        : 0.0;

    float signed_val = 0.0;
    float magnitude = 0.0;
    if (cmp.diff_op == COMPARE_DIFF_OP_SIGNED) {
        signed_val = metrics.x * gain;
        magnitude = abs(signed_val);
    } else if (cmp.diff_op == COMPARE_DIFF_OP_ABS) {
        magnitude = metrics.y * gain;
        signed_val = magnitude;
    } else if (cmp.diff_op == COMPARE_DIFF_OP_SQUARED) {
        magnitude = metrics.z * gain;
        signed_val = magnitude;
    } else if (cmp.diff_op == COMPARE_DIFF_OP_REL_ABS) {
        magnitude = metrics.w * gain;
        signed_val = magnitude;
    } else {
        if (metrics.y <= threshold) {
            signed_val = 0.0;
            magnitude = 0.0;
        } else {
            signed_val = (metrics.x < 0.0) ? -1.0 : 1.0;
            magnitude = 1.0;
        }
    }

    float3 rgb = compare_apply_color_map(
        signed_val,
        magnitude,
        cmp.diff_op,
        cmp.color_map,
        colorblind_safe
    );

    // 独立 Alpha 差异模式叠加棋盘格底，使透明差异与零差异在视觉上清晰可辨。
    if (cmp.channel_mode == INSPECTOR_CHANNEL_ALPHA && alpha_checkerboard) {
        int cx = int(floor(frag_xy.x / COMPARE_ALPHA_CHECKER_CELL_PX));
        int cy = int(floor(frag_xy.y / COMPARE_ALPHA_CHECKER_CELL_PX));
        float bg = (((cx + cy) & 1) == 0)
            ? COMPARE_ALPHA_CHECKER_LIGHT
            : COMPARE_ALPHA_CHECKER_DARK;
        float weight = clamp(magnitude, 0.0, 1.0);
        rgb = lerp(float3(bg), rgb, weight);
    }

    return float4(rgb, 1.0);
}

// 双纹理对比与 64B 扩展检视管线正交共存路径：输出适配硬件 `*_SRGB` 交换链的线性 RGBA。
float4 evaluate_compare_with_inspector(
    float4 primary_rgba,
    float4 second_rgba,
    float4 primary_raw,
    float4 second_raw,
    float2 local_uv,
    float2 frag_xy,
    CompareDiffParams cmp,
    InspectorParams ext
) {
    InspectorParams ext_adj = ext;
    ext_adj.flags &= ~INSPECTOR_FLAG_SOURCE_SRGB;

    if (cmp.mode == COMPARE_MODE_DIFF) {
        float4 cmp_srgb = evaluate_compare_diff(primary_rgba, second_rgba, local_uv, frag_xy, cmp);
        float4 cmp_lin = float4(hdr_safe_srgb_to_linear(cmp_srgb.rgb), cmp_srgb.a);
        return evaluate_extended_inspector(cmp_lin, cmp_lin, ext_adj, frag_xy);
    }

    bool linear_diff_space = (cmp.flags & COMPARE_FLAG_LINEAR_DIFF_SPACE) != 0u;
    bool vertical_wipe = (cmp.flags & COMPARE_FLAG_VERTICAL_WIPE) != 0u;
    bool screen_space_wipe = (cmp.flags & COMPARE_FLAG_SCREEN_SPACE_WIPE) != 0u;
    bool second_linear_source = (cmp.flags & COMPARE_FLAG_SECOND_LINEAR_SOURCE) != 0u;
    bool primary_linear_source = (cmp.flags & COMPARE_FLAG_PRIMARY_LINEAR_SOURCE) != 0u;

    float4 a = compare_normalize_source_rgba(primary_rgba, primary_linear_source, linear_diff_space);
    float4 b = compare_normalize_source_rgba(second_rgba, second_linear_source, linear_diff_space);

    float4 chosen;
    float4 chosen_raw;
    if (cmp.mode == COMPARE_MODE_WIPE) {
        float split = (isnan(cmp.split_or_alpha) || isinf(cmp.split_or_alpha))
            ? 0.5
            : clamp(cmp.split_or_alpha, 0.0, 1.0);
        float coord = compute_compare_wipe_coord(local_uv, frag_xy, cmp);
        bool pick_a = coord < split;
        chosen = pick_a ? a : b;
        chosen_raw = pick_a ? primary_raw : second_raw;
    } else if (cmp.mode == COMPARE_MODE_BLEND) {
        float t = (isnan(cmp.split_or_alpha) || isinf(cmp.split_or_alpha))
            ? 0.5
            : clamp(cmp.split_or_alpha, 0.0, 1.0);
        chosen = lerp(a, b, t);
        chosen_raw = lerp(primary_raw, second_raw, t);
    } else if (cmp.mode == COMPARE_MODE_BLINK) {
        bool pick_a = isnan(cmp.split_or_alpha) || isinf(cmp.split_or_alpha) || cmp.split_or_alpha < 0.5;
        chosen = pick_a ? a : b;
        chosen_raw = pick_a ? primary_raw : second_raw;
    } else {
        float cell = (!isnan(cmp.checker_size) && !isinf(cmp.checker_size) && cmp.checker_size >= 1.0)
            ? cmp.checker_size
            : 1.0;
        int cx = int(floor(frag_xy.x / cell));
        int cy = int(floor(frag_xy.y / cell));
        bool pick_a = ((cx + cy) & 1) == 0;
        chosen = pick_a ? a : b;
        chosen_raw = pick_a ? primary_raw : second_raw;
    }

    float4 chosen_lin = linear_diff_space
        ? chosen
        : float4(hdr_safe_srgb_to_linear(chosen.rgb), chosen.a);
    return evaluate_extended_inspector(chosen_lin, chosen_raw, ext_adj, frag_xy);
}

// ---------------------------------------------------------------------------
// Uber 主片元着色求值入口（通过编译期布尔泛型零开销分流 2D / 3D 爆炸视图）
// ---------------------------------------------------------------------------

public UberFragOut evaluate_uber_fragment<let IS_EXPLODED_3D : bool>(
    UberFragIn inp,
    float4 frag_coord
) {
    float2 v_local = inp.v_local;
    float2 v_rel = inp.v_rel;
    float2 v_size = inp.v_size;
    float4 v_radii = inp.v_radii;
    float2 v_border_pad = inp.v_border_pad;
    uint4 v_tokens = inp.v_tokens;
    float v_opacity = inp.v_opacity;
    float v_shadow = inp.v_shadow;
    uint2 v_misc = inp.v_misc;
    float2 v_chunk_base = inp.v_chunk_base;

    uint type_flags = v_tokens.z;
    uint prim_type = type_flags & 0xFFu;
    float corner_n = unpack_corner_n(type_flags);
    uint flags = (type_flags >> 16) & 0xFFFFu;
    bool use_opaque_lut = (flags & FLAG_OPAQUE_SURFACE) != 0u;
    uint clip_idx = v_tokens.w;

    float spatial_clip_cov = 1.0;
    ClipNode cached_clip = {};
    bool has_loaded_clip = false;
    if (clip_idx != CLIP_NONE) {
        cached_clip = load_clip(pc.clips_bda, clip_idx);
        has_loaded_clip = true;
        if ((cached_clip._pad.x & CLIP_FLAG_SPATIAL_CLIP) != 0u && pc.scratch_bda3 != 0ull) {
            SpatialClipParams sp = load_spatial_clip_params(pc.scratch_bda3, cached_clip._pad.y);
            spatial_clip_cov = evaluate_spatial_clip(frag_coord.xy, pc.dpi_scale, sp);
            if (spatial_clip_cov <= 0.0) {
                UberFragOut empty_out;
                empty_out.out_color = float4(0.0);
                empty_out.out_glyph_w = float4(0.0);
                return empty_out;
            }
        }
    }

    float4 fill = resolve_color_for(pc, v_tokens.x, (flags & FLAG_DIRECT_RGBA_FILL) != 0u, use_opaque_lut);
    float opacity = v_opacity;

    float2 size = max(v_size, float2(1e-4));
    // `v_local` 已处于矩形自身坐标系：原点在矩形角点，矩形占据 [0, size]，而外扩后的
    // 四边形范围为 [-pad, size + pad]。因此阴影 SDF 直接基于 `v_local` 求值——
    // 若再次减去 pad 会导致整个图元按阴影半径发生平移。
    float2 p = v_local;
    float2 center = size * 0.5;
    float2 half_size = center;

    float aa = max(fwidth(p.x), fwidth(p.y));
    aa = max(aa, 1e-5);

    // 字形四边形是图集矩形而非圆角框：覆盖率已存储在字形位图中，圆角矩形 SDF
    // 绝不可对其裁剪或淡化；但旋转/仿射字形的屏幕保守 AABB 四角会落在 `[0, size]` 之外，
    // 必须裁剪盒外片元（`glyph_inside`），避免外角采样图集相邻槽位导致白边/串色。
    // 带 `FLAG_NO_AA` 的图片图元（如无缝拼接瓦片）跳过边缘抗锯齿过渡，但仍须保留
    // 二值硬边 SDF 裁剪 `step(sd, 0.0)`，避免旋转/仿射图元在屏幕 AABB 外角溢出条纹。
    bool is_glyph = prim_type == PRIM_GLYPH || prim_type == PRIM_GLYPH_COLOR;
    bool glyph_inside = p.x >= 0.0 && p.y >= 0.0 && p.x <= size.x && p.y <= size.y;
    bool is_no_aa_image = prim_type == PRIM_IMAGE && (flags & FLAG_NO_AA) != 0u;
    bool is_no_aa_line = prim_type == PRIM_LINE && (flags & FLAG_NO_AA) != 0u;
    float sd = sd_superellipse_box(p - center, half_size, v_radii, corner_n);
    float aa_self = IS_EXPLODED_3D
        ? max(length(float2(ddx(sd), ddy(sd))), 1e-5)
        : aa;
    float self_alpha = is_glyph
        ? (glyph_inside ? 1.0 : 0.0)
        : ((is_no_aa_image || is_no_aa_line) ? step(sd, 0.0) : coverage_from_sd(sd, aa_self));

    // `InnerShadow` 子元素绘制在矩形内部，绝不可同时投射外部投影。
    uint sub_element = flags & SUB_ELEMENT_MASK;
    bool is_inner_shadow =
        (flags & FLAG_INNER_SHADOW) != 0u || sub_element == SUB_INNER_SHADOW;

    // ---- 外阴影 ----------------------------------------------------------
    float4 shadow_color = theme_color_for(pc, SHADOW_TOKEN, use_opaque_lut);
    float shadow_alpha = 0.0;
    if (v_shadow > 0.0 && !is_inner_shadow) {
        float sigma = max(v_shadow * 0.5, 0.5);
        // 高 n 超椭圆远场易出现对角线折痕，阴影距离场将超椭圆指数封顶至 4.5。
        float sd_shadow = (corner_n > 4.5)
            ? sd_superellipse_box(p - center, half_size, v_radii, 4.5)
            : sd;
        shadow_alpha = box_shadow_alpha(sd_shadow, sigma) * shadow_color.a;
        // 绝不加深内部区域：虽然填充层会合成在上方，但阴影透出半透明填充会显得发脏。
        shadow_alpha *= 1.0 - self_alpha;
    }

    float3 rgb = shadow_color.rgb;
    float alpha = shadow_alpha;

    float4 surface = float4(fill.rgb, fill.a * self_alpha);
    float3 texel = float3(1.0);
    float tex_a = 1.0;

    // ---- 渐变填充 --------------------------------------------------------
    //
    // 在边框分支之前执行，使渐变保留外环：边框分支仅合成 `surface`，不重新计算内部。
    if (prim_type == PRIM_ROUNDED_RECT && (flags & FLAG_GRADIENT_ANY) != 0u) {
        Payload pl = load_payload(pc.payloads_bda, v_misc.x);
        float2 n = v_local / size;
        float t;
        if ((flags & FLAG_GRADIENT_RADIAL) != 0u) {
            // `p1` 为逐轴半径向量，因此天然支持椭圆渐变。
            float2 r = max(abs(pl.p1), float2(1e-5));
            t = length((n - pl.p0) / r);
        } else {
            float2 d = pl.p1 - pl.p0;
            t = dot(n - pl.p0, d) / max(dot(d, d), 1e-8);
        }
        t = clamp(t, 0.0, 1.0);
        if ((flags & FLAG_GRADIENT_RADIAL) == 0u && (pl.flags & GRADIENT_FLAG_MIRRORED) != 0u) {
            // 对称钟形包络（0 -> 1 -> 0）：两端柔和羽化，中段高光平滑过渡。
            float bell = 1.0 - abs(2.0 * t - 1.0);
            t = smoothstep(0.0, 1.0, bell);
        }
        float e = pl.p2.y;
        if (e > 0.0 && abs(e - 1.0) > 1e-4) {
            t = pow(t, e);
        }
        float4 g = gradient_color_for(pc, pl, t, use_opaque_lut);
        // 叠加 1 LSB 蓝噪声抖动：在线性交换链上，8 位输出量化会使长渐变出现马赫带。
        surface = float4(g.rgb + gradient_dither(frag_coord.xy), g.a * self_alpha);
    }

    // ---- 像素级正方形程序化棋盘格 ----------------------------------------
    //
    // 基于图元局部逻辑像素坐标 `v_local` 计算棋盘格索引，不随窗口或容器宽高比拉伸变形。
    if (prim_type == PRIM_ROUNDED_RECT && (flags & FLAG_CHECKERBOARD) != 0u) {
        Payload pl = load_payload(pc.payloads_bda, v_misc.x);
        float cell_size = max(pl.p1.x, 1.0);
        float2 cell = floor((v_local - pl.p0) / cell_size);
        float parity = glsl_mod(cell.x + cell.y, 2.0);
        float4 ca = unpack_srgb_rgba8(pl.extra);
        float4 cb = unpack_srgb_rgba8(pl.flags);
        float4 chosen = lerp(ca, cb, step(0.5, parity));
        surface = float4(chosen.rgb, chosen.a * self_alpha);
    }

    if (prim_type == PRIM_GLYPH || prim_type == PRIM_GLYPH_COLOR || prim_type == PRIM_IMAGE) {
        Payload pl = load_payload(pc.payloads_bda, v_misc.x);
        uint layer = v_tokens.y;
        float2 tile = v_local / size;
        bool is_bitmap_image = prim_type == PRIM_IMAGE && (flags & FLAG_MSDF) == 0u;
        bool inspector_params = is_bitmap_image && (pl.flags & IMAGE_FLAG_INSPECTOR_PARAMS) != 0u;
        bool extended_inspector = is_bitmap_image
            && (pl.flags & IMAGE_FLAG_EXTENDED_INSPECTOR) != 0u
            && pc.scratch_bda5 != 0ull;
        bool compare_diff = is_bitmap_image
            && (pl.flags & IMAGE_FLAG_COMPARE_DIFF) != 0u
            && pc.scratch_bda4 != 0ull;
        // 仅对旧 bit 12 互斥，与新 bit 15 扩展检视参数通道完全正交共存。
        bool subrect_tile = is_bitmap_image && !inspector_params && (pl.flags & IMAGE_FLAG_SUBRECT_TILE) != 0u;
        uint address_mode = (pl.flags >> IMAGE_ADDRESS_MODE_SHIFT) & IMAGE_ADDRESS_MODE_MASK;
        float2 resolved_tile = tile;
        float2 tile_grid_dx = float2(0.0);
        float2 tile_grid_dy = float2(0.0);
        if (subrect_tile) {
            float2 tile_uv0 = pl.p2;
            float2 tile_uv1 = float2(pl.line_width, asfloat(pl.extra));
            float2 tile_grid = lerp(tile_uv0, tile_uv1, tile);
            // 在周期折叠前对连续平铺网格求屏幕空间导数，避免瓦片接缝处导数跳变。
            tile_grid_dx = ddx(tile_grid);
            tile_grid_dy = ddy(tile_grid);
            if (address_mode == IMAGE_ADDRESS_REPEAT) {
                resolved_tile = frac(tile_grid);
            } else if (address_mode == IMAGE_ADDRESS_MIRRORED_REPEAT) {
                float2 m = glsl_mod(tile_grid, 2.0);
                resolved_tile = 1.0 - abs(m - 1.0);
            } else {
                resolved_tile = clamp(tile_grid, float2(0.0), float2(1.0));
            }
        }
        bool rotate_ccw90 = is_bitmap_image && (pl.flags & IMAGE_FLAG_ROTATE_CCW90) != 0u;
        float2 sample_tile = rotate_ccw90
            ? float2(1.0 - resolved_tile.y, resolved_tile.x)
            : resolved_tile;
        if (subrect_tile && rotate_ccw90) {
            tile_grid_dx = float2(-tile_grid_dx.y, tile_grid_dx.x);
            tile_grid_dy = float2(-tile_grid_dy.y, tile_grid_dy.x);
        }
        float2 uv_tile = is_glyph ? clamp(sample_tile, float2(0.0), float2(1.0)) : sample_tile;
        float2 uv = lerp(pl.p0, pl.p1, uv_tile);
        bool on_dark = glyph_on_dark_surface(fill.rgb, flags);
        if (prim_type == PRIM_GLYPH) {
            tex_a = u_atlas_r8[NonUniformResourceIndex(layer)].Sample(uv).r;
            tex_a = glyph_alpha(tex_a, on_dark);
            texel = fill.rgb;
        } else {
            float4 t;
            float4 raw_texel = float4(0.0);
            float4 second_t = float4(0.0);
            float4 second_raw_texel = float4(0.0);
            InspectorParams ext_params = {};
            CompareDiffParams cmp_params = {};
            bool linear_input = (pl.flags & IMAGE_FLAG_LINEAR_INPUT) != 0u;
            if (is_bitmap_image) {
                uint filter_mode = (pl.flags >> IMAGE_FILTER_SHIFT) & IMAGE_FILTER_MASK;
                bool halo_uv = (pl.flags & IMAGE_FLAG_HALO_UV) != 0u;
                bool explicit_mip = inspector_params;
                float mip_level = inspector_params ? asfloat(pl.pad0) : 0.0;
                if (extended_inspector) {
                    ext_params = load_inspector_params(pc.scratch_bda5, pl.pad1);
                    explicit_mip = ext_params.mip_level >= 0.0;
                    mip_level = max(ext_params.mip_level, 0.0);
                }
                float2 uv_lo = min(pl.p0, pl.p1);
                float2 uv_hi = max(pl.p0, pl.p1);
                bool transparent_border = (pl.flags & IMAGE_FLAG_TRANSPARENT_BORDER) != 0u || compare_diff;
                bool primary_in_bounds = !transparent_border
                    || (!isnan(uv.x) && !isinf(uv.x) && !isnan(uv.y) && !isinf(uv.y)
                        && uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0);

                // 提前加载双源对比参数并在 COMPARE_MODE_WIPE 路径做单边条件采样剪枝，将卷帘纹理采样带宽减半。
                bool need_primary = true;
                bool need_second = false;
                if (compare_diff) {
                    cmp_params = load_compare_diff_params(pc.scratch_bda4, pl.pad2);
                    if (cmp_params.mode == COMPARE_MODE_WIPE) {
                        float split = (isnan(cmp_params.split_or_alpha) || isinf(cmp_params.split_or_alpha))
                            ? 0.5
                            : clamp(cmp_params.split_or_alpha, 0.0, 1.0);
                        float coord = compute_compare_wipe_coord(tile, frag_coord.xy, cmp_params);
                        need_primary = coord < split;
                        need_second = !need_primary;
                    } else {
                        need_second = true;
                    }
                }

                if (need_primary && primary_in_bounds) {
                    float2 primary_sample_uv = transparent_border ? clamp(uv, float2(0.0), float2(1.0)) : uv;
                    float2 primary_uv_lo = transparent_border ? float2(0.0) : uv_lo;
                    float2 primary_uv_hi = transparent_border ? float2(1.0) : uv_hi;
                    t = sample_image_filtered(
                        layer,
                        primary_sample_uv,
                        primary_uv_lo,
                        primary_uv_hi,
                        filter_mode,
                        halo_uv || transparent_border,
                        address_mode,
                        subrect_tile,
                        tile_grid_dx,
                        tile_grid_dy,
                        explicit_mip,
                        mip_level,
                        linear_input || extended_inspector || compare_diff
                    );
                    if (extended_inspector && (ext_params.flags & INSPECTOR_FLAG_DIAG_ENABLED) != 0u) {
                        raw_texel = sample_image_raw_texel(
                            layer,
                            primary_sample_uv,
                            primary_uv_lo,
                            primary_uv_hi,
                            address_mode,
                            subrect_tile,
                            tile_grid_dx,
                            tile_grid_dy,
                            explicit_mip,
                            mip_level
                        );
                    } else {
                        raw_texel = t;
                    }
                } else {
                    t = float4(0.0);
                    raw_texel = float4(0.0);
                }

                if (need_second) {
                    // 副源 B 与主源 A 同步应用预旋转变换，杜绝单边旋转错位。
                    float2 second_tile = rotate_ccw90
                        ? float2(1.0 - tile.y, tile.x)
                        : tile;
                    float2 second_uv = cmp_params.second_uv0
                        + (cmp_params.second_uv1 - cmp_params.second_uv0) * second_tile
                        + cmp_params.align_offset_uv;
                    bool second_in_bounds = !isnan(second_uv.x) && !isinf(second_uv.x)
                        && !isnan(second_uv.y) && !isinf(second_uv.y)
                        && second_uv.x >= 0.0 && second_uv.x <= 1.0
                        && second_uv.y >= 0.0 && second_uv.y <= 1.0;
                    if (second_in_bounds) {
                        float2 clamped_second_uv = clamp(second_uv, float2(0.0), float2(1.0));
                        second_t = sample_image_filtered(
                            cmp_params.second_texture_slot,
                            clamped_second_uv,
                            float2(0.0),
                            float2(1.0),
                            filter_mode,
                            true,
                            IMAGE_ADDRESS_CLAMP_TO_EDGE,
                            false,
                            float2(0.0),
                            float2(0.0),
                            explicit_mip,
                            mip_level,
                            true
                        );
                        if (extended_inspector && (ext_params.flags & INSPECTOR_FLAG_DIAG_ENABLED) != 0u) {
                            second_raw_texel = sample_image_raw_texel(
                                cmp_params.second_texture_slot,
                                clamped_second_uv,
                                float2(0.0),
                                float2(1.0),
                                IMAGE_ADDRESS_CLAMP_TO_EDGE,
                                false,
                                float2(0.0),
                                float2(0.0),
                                explicit_mip,
                                mip_level
                            );
                        } else {
                            second_raw_texel = second_t;
                        }
                    } else {
                        second_t = float4(0.0);
                        second_raw_texel = float4(0.0);
                    }
                }
            } else {
                t = u_atlas_rgba[NonUniformResourceIndex(layer)].Sample(uv);
                raw_texel = t;
            }
            if ((flags & FLAG_MSDF) != 0u) {
                // 三通道距离取中值：在任意缩放下均保持锐利。
                float m = max(min(t.r, t.g), min(max(t.r, t.g), t.b));
                // 真实的距离场梯度是屏幕空间导数的*模长*，而非最大分量。在斜边上 `fwidth`
                // 会低估多达 √2 倍，导致过渡带展宽至 ~2.8 px 并使字干糊成一团。
                float grad = length(float2(ddx(m), ddy(m)));
                float w = max(grad * 0.5, 1e-4);
                float coverage = clamp((m - 0.5) / (2.0 * w) + 0.5, 0.0, 1.0);
                tex_a = glyph_alpha(coverage, on_dark);
                texel = fill.rgb;
            } else if (prim_type == PRIM_IMAGE) {
                // 位图纹素是 sRGB 编码，必须转到线性空间才能与令牌颜色正确混合。
                // `Token::NONE` 表示「保持纹理原色」：槽位 0 解析为全透明黑，
                // 既不能拿来做乘法（整图乘成黑），也不能留作 alpha（整图不可见）。
                float3 tint = fill.rgb;
                if (fill.a <= 0.0) {
                    tint = float3(1.0);
                    fill.a = 1.0;
                }
                uint ch_mask = pl.flags & IMAGE_CHANNEL_MASK;
                bool disable_alpha = (pl.flags & IMAGE_FLAG_DISABLE_ALPHA) != 0u;
                bool linear_source = (pl.flags & IMAGE_FLAG_LINEAR_SOURCE) != 0u;
                float3 lin = (linear_input || linear_source) ? t.rgb : srgb_to_linear(t.rgb);
                if (compare_diff) {
                    if (extended_inspector) {
                        float4 cmp_out = evaluate_compare_with_inspector(
                            t,
                            second_t,
                            raw_texel,
                            second_raw_texel,
                            tile,
                            frag_coord.xy,
                            cmp_params,
                            ext_params
                        );
                        texel = cmp_out.rgb * tint;
                        tex_a = cmp_out.a;
                    } else {
                        float4 cmp_srgb = evaluate_compare_diff(
                            t,
                            second_t,
                            tile,
                            frag_coord.xy,
                            cmp_params
                        );
                        texel = hdr_safe_srgb_to_linear(cmp_srgb.rgb) * tint;
                        tex_a = cmp_srgb.a;
                    }
                } else if (extended_inspector) {
                    float4 ext_out = evaluate_extended_inspector(t, raw_texel, ext_params, frag_coord.xy);
                    texel = ext_out.rgb * tint;
                    tex_a = ext_out.a;
                } else if (inspector_params) {
                    float range_min = pl.p2.x;
                    float span = max(pl.p2.y - range_min, 1e-6);
                    float3 mapped = (lin - float3(range_min)) / span;
                    float exp_scale = exp2(pl.line_width);
                    float inv_gamma = 1.0 / max(asfloat(pl.extra), 1e-4);
                    bool apply_gamma = abs(inv_gamma - 1.0) > 1e-4;
                    float3 toned = max(mapped * exp_scale, float3(0.0));
                    if (apply_gamma) {
                        toned = pow(toned, float3(inv_gamma));
                    }
                    toned = clamp(toned, float3(0.0), float3(1.0));
                    if (ch_mask == 1u) {
                        texel = float3(toned.r) * tint;
                        tex_a = 1.0;
                    } else if (ch_mask == 2u) {
                        texel = float3(toned.g) * tint;
                        tex_a = 1.0;
                    } else if (ch_mask == 3u) {
                        texel = float3(toned.b) * tint;
                        tex_a = 1.0;
                    } else if (ch_mask == 4u) {
                        float a_norm = clamp((t.a - range_min) / span, 0.0, 1.0);
                        texel = float3(a_norm) * tint;
                        tex_a = 1.0;
                    } else if (ch_mask == 5u) {
                        float luma_raw = dot(mapped, float3(0.2126, 0.7152, 0.0722));
                        float luma_toned = max(luma_raw * exp_scale, 0.0);
                        if (apply_gamma) {
                            luma_toned = pow(luma_toned, inv_gamma);
                        }
                        texel = float3(clamp(luma_toned, 0.0, 1.0)) * tint;
                        tex_a = 1.0;
                    } else {
                        texel = toned * tint;
                        tex_a = disable_alpha ? 1.0 : clamp(t.a, 0.0, 1.0);
                    }
                } else if (ch_mask == 1u) {
                    // 仅隔离 R 通道并灰度广播。
                    texel = float3(lin.r) * tint;
                    tex_a = 1.0;
                } else if (ch_mask == 2u) {
                    // 仅隔离 G 通道并灰度广播。
                    texel = float3(lin.g) * tint;
                    tex_a = 1.0;
                } else if (ch_mask == 3u) {
                    // 仅隔离 B 通道并灰度广播。
                    texel = float3(lin.b) * tint;
                    tex_a = 1.0;
                } else if (ch_mask == 4u) {
                    // 仅隔离 Alpha 通道，按需经 sRGB 转线性后灰度显示。
                    texel = (linear_source ? float3(t.a) : srgb_to_linear(float3(t.a))) * tint;
                    tex_a = 1.0;
                } else if (ch_mask == 5u) {
                    // Rec.709 线性感知亮度灰度。
                    float luma = dot(lin, float3(0.2126, 0.7152, 0.0722));
                    texel = float3(luma) * tint;
                    tex_a = disable_alpha ? 1.0 : t.a;
                } else {
                    // 标准 RGBA 输出（可选禁用源纹理 Alpha）。
                    texel = lin * tint;
                    tex_a = disable_alpha ? 1.0 : t.a;
                }
            } else {
                texel = t.rgb;
                tex_a = t.a;
            }
        }
        surface = float4(texel, tex_a * fill.a * self_alpha);
    } else if (prim_type == PRIM_PROCEDURAL_GRID) {
        // 单图元解析抗锯齿程序化网格：支持任意视口旋转与线格 / 点格切换，
        // 先分别计算次/主两级覆盖率，再在线性预乘空间执行 Over 合成。
        Payload pl = load_payload(pc.payloads_bda, v_misc.x);
        float2 delta = v_local - pl.p0;
        float rot = pl.line_width;
        float cs = cos(rot);
        float sn = sin(rot);
        float2 gp = float2(delta.x * cs + delta.y * sn, -delta.x * sn + delta.y * cs);
        float2 fw = max(fwidth(gp), float2(1e-4));
        float fw_dot = max(fw.x, fw.y);
        uint grid_mode = pl.pad0;

        float minor_cov = 0.0;
        if (pl.p1.x > 0.0 && pl.p2.x > 0.0) {
            float s = pl.p1.x;
            float lw = pl.p2.x;
            float2 d = abs(glsl_mod(gp + 0.5 * s, s) - 0.5 * s);
            if (grid_mode == 1u) {
                float dist = length(d);
                float rad = max(lw * 0.5, 0.5);
                minor_cov = 1.0 - smoothstep(rad - 0.5 * fw_dot, rad + 0.5 * fw_dot, dist);
            } else {
                float2 cov = 1.0 - smoothstep(float2(lw * 0.5) - 0.5 * fw, float2(lw * 0.5) + 0.5 * fw, d);
                minor_cov = max(cov.x, cov.y);
            }
        }

        float major_cov = 0.0;
        if (pl.p1.y > 0.0 && pl.p2.y > 0.0) {
            float s = pl.p1.y;
            float lw = pl.p2.y;
            float2 d = abs(glsl_mod(gp + 0.5 * s, s) - 0.5 * s);
            if (grid_mode == 1u) {
                float dist = length(d);
                float rad = max(lw * 0.5, 0.5);
                major_cov = 1.0 - smoothstep(rad - 0.5 * fw_dot, rad + 0.5 * fw_dot, dist);
            } else {
                float2 cov = 1.0 - smoothstep(float2(lw * 0.5) - 0.5 * fw, float2(lw * 0.5) + 0.5 * fw, d);
                major_cov = max(cov.x, cov.y);
            }
        }

        float4 minor_c = unpack_unorm4x8(pl.extra);
        float4 major_c = unpack_unorm4x8(pl.flags);
        float3 minor_rgb = srgb_to_linear(minor_c.rgb);
        float3 major_rgb = srgb_to_linear(major_c.rgb);
        float minor_a = minor_c.a * minor_cov;
        float major_a = major_c.a * major_cov;
        float grid_a = major_a + minor_a * (1.0 - major_a);
        float3 grid_premul = major_rgb * major_a + minor_rgb * (minor_a * (1.0 - major_a));
        float3 grid_rgb = grid_a > 1e-5 ? grid_premul / grid_a : float3(0.0);
        surface = float4(grid_rgb, grid_a * self_alpha);
    } else if (prim_type == PRIM_CURVE) {
        Payload pl = load_payload(pc.payloads_bda, v_misc.x);
        float d = sd_quadratic_bezier(v_local, pl.p0, pl.p1, pl.p2);
        float w = max(pl.line_width * 0.5, 0.5);
        // 描边解析抗锯齿：以描边边缘为中心的 1px 过渡带。
        float cov = ((flags & FLAG_NO_AA) != 0u)
            ? step(d, w)
            : clamp((w - d) / aa + 0.5, 0.0, 1.0);
        surface = float4(fill.rgb, fill.a * cov);
    } else if (prim_type == PRIM_ARC) {
        Payload pl = load_payload(pc.payloads_bda, v_misc.x);
        float d = sd_arc(v_local, pl.p0, pl.p1.x, pl.p2.x, pl.p2.y);
        float w = max(pl.line_width * 0.5, 0.5);
        float cov = ((flags & FLAG_NO_AA) != 0u)
            ? step(d, w)
            : clamp((w - d) / aa + 0.5, 0.0, 1.0);
        surface = float4(fill.rgb, fill.a * cov);
    } else if (prim_type == PRIM_CONCAVE_CORNER) {
        // 外凹圆角：实例矩形为 r × r，`v_radii.xy` 存放圆心局部坐标，`v_radii.z` 存放半径 r。
        // 当半径退化为 0（直角折叠）时直接将覆盖率归零，不产生残留像素。
        if (v_radii.z <= 1e-4) {
            surface = float4(fill.rgb, 0.0);
        } else {
            float radius = v_radii.z;
            float2 d_corner = v_local - v_radii.xy;
            float sd_concave;
            if (corner_n <= 0.0 || abs(corner_n - 2.0) < 1e-3) {
                sd_concave = radius - length(d_corner);
            } else {
                float nc = clamp(corner_n, 1.0, 10.0);
                float2 u = abs(d_corner) / radius;
                float m = max(u.x, u.y);
                if (m <= 1e-6) {
                    sd_concave = radius;
                } else {
                    float2 t = u / m;
                    float sum_t = pow(max(t.x, 0.0), nc) + pow(max(t.y, 0.0), nc);
                    float norm_t = pow(max(sum_t, 1e-12), 1.0 / nc);
                    float l = m * norm_t;
                    float2 grad = (nc <= 1.0001)
                        ? float2(1.0)
                        : pow(max(t / max(norm_t, 1e-6), float2(1e-6)), float2(nc - 1.0));
                    float g = length(grad);
                    sd_concave = radius * (1.0 - l) / max(g, 1e-4);
                }
            }
            float aa_corner = IS_EXPLODED_3D
                ? max(length(float2(ddx(sd_concave), ddy(sd_concave))), 1e-5)
                : max(fwidth(sd_concave), 1e-4);
            float cov = coverage_from_sd(sd_concave, aa_corner);
            surface = float4(fill.rgb, fill.a * cov);
        }
    } else if (prim_type == PRIM_TRIANGLE) {
        // 任意填充三角形：内部共享边采用严格左上角半平面归属规则（零缝隙、零双重混合），
        // 外轮廓边（`pl.flags` 低 3 位标记）使用 1px 解析抗锯齿。
        Payload pl = load_payload(pc.payloads_bda, v_misc.x);
        float2 e0 = pl.p1 - pl.p0;
        float2 e1 = pl.p2 - pl.p1;
        float2 e2 = pl.p0 - pl.p2;
        float area2 = e0.x * (pl.p2.y - pl.p0.y) - e0.y * (pl.p2.x - pl.p0.x);
        float sgn = area2 >= 0.0 ? 1.0 : -1.0;

        float c0 = sgn * (e0.x * (v_local.y - pl.p0.y) - e0.y * (v_local.x - pl.p0.x));
        float c1 = sgn * (e1.x * (v_local.y - pl.p1.y) - e1.y * (v_local.x - pl.p1.x));
        float c2 = sgn * (e2.x * (v_local.y - pl.p2.y) - e2.y * (v_local.x - pl.p2.x));

        float2 ne0 = sgn * e0;
        float2 ne1 = sgn * e1;
        float2 ne2 = sgn * e2;
        bool tl0 = (ne0.y > 0.0) || (ne0.y == 0.0 && ne0.x > 0.0);
        bool tl1 = (ne1.y > 0.0) || (ne1.y == 0.0 && ne1.x > 0.0);
        bool tl2 = (ne2.y > 0.0) || (ne2.y == 0.0 && ne2.x > 0.0);

        float cov0 = ((pl.flags & 1u) != 0u)
            ? clamp(0.5 + (c0 / max(length(e0), 1e-6)) / aa, 0.0, 1.0)
            : ((c0 > 0.0 || (c0 == 0.0 && tl0)) ? 1.0 : 0.0);
        float cov1 = ((pl.flags & 2u) != 0u)
            ? clamp(0.5 + (c1 / max(length(e1), 1e-6)) / aa, 0.0, 1.0)
            : ((c1 > 0.0 || (c1 == 0.0 && tl1)) ? 1.0 : 0.0);
        float cov2 = ((pl.flags & 4u) != 0u)
            ? clamp(0.5 + (c2 / max(length(e2), 1e-6)) / aa, 0.0, 1.0)
            : ((c2 > 0.0 || (c2 == 0.0 && tl2)) ? 1.0 : 0.0);

        float tri_cov = min(cov0, min(cov1, cov2));
        surface = float4(fill.rgb, fill.a * tri_cov);
    } else if (prim_type == PRIM_STROKE) {
        // 描边即无填充的边框：颜色存放在边框令牌中，填充令牌保持为“无”，
        // 与有边框无内部填充的圆角矩形完全一致。
        float4 stroke = resolve_color_for(pc, v_tokens.y, (flags & FLAG_DIRECT_RGBA_BORDER) != 0u, use_opaque_lut);
        float inv_scale = 1.0 / max(pc.camera_zoom * pc.dpi_scale, 1e-5);
        float bw = v_border_pad.x > 0.0 ? v_border_pad.x : inv_scale;
        float outer = self_alpha;
        // 非标准圆弧且边框较粗时使用缩进超椭圆内轮廓，避免纯距离偏移带来的角部厚薄不均。
        float inner_sd = (bw > 1.5 && abs(corner_n - 2.0) >= 0.05)
            ? sd_superellipse_box(
                  p - center,
                  max(half_size - float2(bw), float2(0.0)),
                  max(v_radii - float4(bw), float4(0.0)),
                  corner_n
              )
            : (sd + bw);
        float aa_inner = IS_EXPLODED_3D
            ? max(length(float2(ddx(inner_sd), ddy(inner_sd))), 1e-5)
            : aa;
        float inner = coverage_from_sd(inner_sd, aa_inner);
        float ring = clamp(outer - inner, 0.0, 1.0);
        surface = float4(stroke.rgb, stroke.a * ring);
    } else if (v_border_pad.x > 0.0) {
        // 带边框的填充矩形：外环使用边框令牌，内部使用填充令牌，两者共享外边缘抗锯齿覆盖率。
        //
        // 外环覆盖率为 `self_alpha - inner_a` 而非 `1 - inner_a`：在图元外部 `inner_a` 为 0，
        // `1 - inner_a` 会把边框颜色涂满矩形周围的整个区域。
        float4 border = resolve_color_for(pc, v_tokens.y, (flags & FLAG_DIRECT_RGBA_BORDER) != 0u, use_opaque_lut);
        float bw = v_border_pad.x;
        float inner_sd = (bw > 1.5 && abs(corner_n - 2.0) >= 0.05)
            ? sd_superellipse_box(
                  p - center,
                  max(half_size - float2(bw), float2(0.0)),
                  max(v_radii - float4(bw), float4(0.0)),
                  corner_n
              )
            : (sd + bw);
        float aa_inner = IS_EXPLODED_3D
            ? max(length(float2(ddx(inner_sd), ddy(inner_sd))), 1e-5)
            : aa;
        float inner_a = coverage_from_sd(inner_sd, aa_inner);
        float fill_a = surface.a * inner_a;
        float border_a = border.a * max(self_alpha - inner_a, 0.0);
        float a = fill_a + border_a;
        float3 c = (surface.rgb * fill_a + border.rgb * border_a) / max(a, 1e-5);
        surface = float4(c, a);
    }

    // ---- 解析内阴影 ------------------------------------------------------
    //
    // `1 - blurred coverage` 即经典内阴影：边缘处恰好为 0.5，向内约 3σ 处衰减至 0，
    // 并由 `self_alpha` 裁剪以防溢出圆角矩形外部。填充令牌即为阴影颜色；
    // 子元素排序会将其绘制在内容之上。
    if (is_inner_shadow && !is_glyph) {
        float sigma = max(v_shadow * 0.5, 0.5);
        float sd_shadow = (corner_n > 4.5)
            ? sd_superellipse_box(p - center, half_size, v_radii, 4.5)
            : sd;
        float inner_a = (1.0 - box_shadow_alpha(sd_shadow, sigma)) * self_alpha;
        surface = float4(fill.rgb, fill.a * inner_a);
    }

    // ---- 合成：先阴影，后表面 ---------------------------------------------
    //
    // 混合状态为 `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`，即硬件会再次将输出颜色乘以输出 alpha。
    // 因此着色器必须输出*非预乘*（straight）RGB：若在此将表面与阴影颜色混合并保留
    // `surface.rgb * sa`，硬件会二次乘以 `sa`，产生 `sa^2` 衰减并使深色阴影渗入每条
    // 抗锯齿边缘（导致白字带黑边、同色圆角矩形出现灰弧）。
    //
    // 非预乘 alpha 的 Over 合成需在分母除以合成后的总 alpha：
    // `out = (src·a_src + dst·a_dst·(1-a_src)) / a_out`。
    float sa = surface.a;
    float shadow_term = alpha * (1.0 - sa);
    float out_a = sa + shadow_term;
    float3 premul = surface.rgb * sa + rgb * shadow_term;
    rgb = out_a > 1e-5 ? premul / out_a : float3(0.0);
    alpha = out_a;

    // ---- 双槽位圆角裁剪（3D 爆炸视图额外叠加 AABB 解析裁剪） ----------------
    if (has_loaded_clip) {
        ClipNode c = cached_clip;
        if (IS_EXPLODED_3D) {
            alpha *= clip_aabb_coverage_3d(v_rel, v_chunk_base, c.aabb);
            alpha *= clip_slot_coverage_3d(v_rel, v_chunk_base, c.rounded0, c.radii0, c.corner_n.x);
            alpha *= clip_slot_coverage_3d(v_rel, v_chunk_base, c.rounded1, c.radii1, c.corner_n.y);
        } else {
            alpha *= clip_slot_coverage_2d(v_rel, v_chunk_base, c.rounded0, c.radii0, c.corner_n.x);
            alpha *= clip_slot_coverage_2d(v_rel, v_chunk_base, c.rounded1, c.radii1, c.corner_n.y);
        }
    }

    alpha *= spatial_clip_cov;
    alpha *= opacity;

    UberFragOut o;
    // 全透明片元仍会消耗一次混合开销；此处跳过输出写入几乎零成本，
    // 因为可见几何体不会出现 `alpha == 0`，且该早退是高度可预测的分支。
    if (alpha <= 0.0) {
        o.out_color = float4(0.0);
        o.out_glyph_w = float4(0.0);
        return o;
    }
    o.out_color = float4(rgb, alpha);
    bool is_glyph_weight = (prim_type == PRIM_GLYPH) || ((flags & FLAG_MSDF) != 0u);
    o.out_glyph_w = float4(is_glyph_weight ? alpha : 0.0, 0.0, 0.0, alpha);
    return o;
}
