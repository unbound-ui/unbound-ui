// ---------------------------------------------------------------------------
// 实时动效（LiveMotion）全屏程序化 Vulkan 片元着色器（Slang 迁移版）。
//
// 复用全屏三角形顶点着色器 `backdrop.vert`（3 顶点零顶点缓冲 `vkCmdDraw(3, 1, 0, 0)`）。
// 通过 48 字节 Push Constants 驱动全部 10 款预设，零描述符集、零每帧缓冲分配：
//   0: vector_field     — 精密向量场（高密微针网格 + 双涡旋势场 + 2D/3D 透视倾斜与仅 3D 旋转）
//   1: neural_topology  — 神经张量拓扑（3x3 邻域 Voronoi/Jittered 节点 + 解析线段距离场 + 推理脉冲波）
//   2: latent_manifold  — 潜空间点云（3D 球面/环形分层流形点云 + 赤道参考环 + 仅 3D 旋转）
//   3: attention_matrix — 注意力微阵（精密微十字准星 + 正交扫描权重波）
//   4: dot_matrix       — 点阵波场（3D 透视起伏微点阵）
//   5: topo_contours    — 等高线波纹（连续标量场 frac(h * N) 解析抗锯齿等高线，支持 2D/3D 倾斜）
//   6: fluid_mesh       — 流体色域（多节点低饱和有机色域融合，纯 2D）
//   7: silk_ribbons     — 丝绸波浪（多层半透明波带 + 细高光边，纯 2D）
//   8: prism_facets     — 棱镜折射（斜向雾面玻璃切面与折射光带，纯 2D）
//   9: ambient_drift    — 微尘景深（多层视差散景微粒，支持 2D/3D）
//
// 输出严格遵循 Premultiplied Alpha 线性色彩空间，可直接叠加于底层 DWM 后景材质之上、业务 UI 之下。
// ---------------------------------------------------------------------------

import common;

struct LiveMotionPushConstants {
    // 目标视口物理像素尺寸 (width, height)。
    float2 resolution;
    // 连续动效相位秒数（已由 LiveMotionClock 完成速率与失焦平滑放慢积分）。
    float phase;
    // 叠加层总体不透明度 [0.0, 1.0]。
    float opacity;
    // 可读性压暗遮罩强度 [0.0, 1.0]。
    float scrim;
    // 预设编号 (0..=9)。
    uint preset_id;
    // 连续画面密度倍率 (0.4..=3.0)。
    float density;
    // 保留字段（固定为 0，保持 48 字节对齐）。
    uint reserved;
    // 主题强调色（归一化 sRGB r, g, b）。
    float accent_r;
    float accent_g;
    float accent_b;
    // 状态位：bit0=is_dark, bit1=is_3d, bit2=rotate_3d, bit3=sync_accent, bit4=is_high_contrast。
    uint flags;
};

[[vk::push_constant]]
ConstantBuffer<LiveMotionPushConstants, Std430DataLayout> pc;

struct FragOut {
    float4 out_color : SV_Target0;
    float4 out_glyph_w : SV_Target1;
};

static const float PI = 3.14159265359;
static const float TAU = 6.28318530718;

static const uint FLAG_DARK = 1u << 0u;
static const uint FLAG_3D = 1u << 1u;
static const uint FLAG_ROTATE_3D = 1u << 2u;
static const uint FLAG_SYNC_ACCENT = 1u << 3u;
static const uint FLAG_HIGH_CONTRAST = 1u << 4u;

float hash21(float2 p) {
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return frac(p.x * p.y);
}

float2 hash22(float2 p) {
    float3 p3 = frac(float3(p.xyx) * float3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return frac((p3.xx + p3.yz) * p3.zy);
}

// 与 GLSL `mat2(c, -s, s, c)` 列主序矩阵（col0=(c, -s), col1=(s, c)）严格等价。
float2x2 rot2(float a) {
    float c = cos(a);
    float s = sin(a);
    return float2x2(c, s, -s, c);
}

float lm_sd_segment(float2 p, float2 a, float2 b) {
    float2 pa = p - a;
    float2 ba = b - a;
    float denom = max(dot(ba, ba), 1e-6);
    float h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h);
}

float density_factor(float raw_density) {
    return clamp(raw_density, 0.4, 3.0);
}

// ---------------------------------------------------------------------------
// 调色板解析（固定克制低饱和强调色逻辑，支持主题强调色或自定义颜色覆盖）
// ---------------------------------------------------------------------------
struct Palette {
    float3 base_start;
    float3 base_end;
    float3 primary;
    float3 secondary;
    float3 highlight;
    float ink_strength;
};

Palette resolve_palette(bool is_dark, bool is_hc, bool sync_accent, float3 accent_srgb) {
    Palette pal;
    if (is_hc) {
        pal.base_start = float3(0.0);
        pal.base_end = float3(0.07);
        pal.primary = accent_srgb;
        pal.secondary = float3(0.86);
        pal.highlight = float3(1.0);
        pal.ink_strength = 0.85;
        return pal;
    }

    float sync = sync_accent ? 1.0 : 0.0;

    float3 dark_a = float3(0.071, 0.078, 0.102);
    float3 dark_b = float3(0.110, 0.125, 0.165);
    float3 light_a = float3(0.957, 0.965, 0.980);
    float3 light_b = float3(0.902, 0.922, 0.957);

    float3 base_a = is_dark ? dark_a : light_a;
    float3 base_b = is_dark ? dark_b : light_b;

    pal.base_start = lerp(base_a, accent_srgb, 0.08 * sync);
    pal.base_end = lerp(base_b, accent_srgb, 0.14 * sync);
    pal.primary = is_dark
        ? lerp(float3(0.533, 0.635, 0.800), accent_srgb, 0.48 * sync)
        : lerp(float3(0.267, 0.337, 0.447), accent_srgb, 0.45 * sync);
    pal.secondary = is_dark
        ? lerp(float3(0.424, 0.494, 0.620), accent_srgb, 0.32 * sync)
        : lerp(float3(0.439, 0.502, 0.596), accent_srgb, 0.30 * sync);
    pal.highlight = is_dark
        ? lerp(pal.primary, float3(0.92, 0.95, 1.0), 0.38)
        : lerp(pal.primary, float3(0.12, 0.18, 0.28), 0.22);
    pal.ink_strength = is_dark ? 0.82 : 0.65;
    return pal;
}

// ---------------------------------------------------------------------------
// 1. vector_field（精密向量场：高密微针网格 + 双涡旋势场 + 2D/3D 透视与仅 3D 旋转）
// ---------------------------------------------------------------------------
float3 render_vector_field(float2 p, float aspect, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = mul(rot2(sin(t * 0.18) * 0.28 + t * 0.05), sp);
        }
        float z_plane = 1.45 - sp.y * 0.55;
        if (z_plane < 0.35) {
            return float3(0.0);
        }
        sp = float2(sp.x / z_plane, (sp.y + 0.12) / z_plane);
        fade = smoothstep(0.35, 0.95, z_plane) * smoothstep(2.6, 1.15, z_plane);
    }

    float grid_freq = 18.0 * d_scale;
    float2 uv = sp * grid_freq;
    float2 cell_id = floor(uv);
    float2 f = frac(uv) - 0.5;
    float2 c_world = (cell_id + 0.5) / grid_freq;

    // 双涡旋势场方向与能量强度。
    float2 v1 = float2(sin(t * 0.27) * 0.42 * aspect, cos(t * 0.22) * 0.28);
    float2 v2 = float2(-cos(t * 0.19) * 0.38 * aspect, sin(t * 0.25) * 0.32);
    float2 d1 = c_world - v1;
    float2 d2 = c_world - v2;
    float e1 = exp(-dot(d1, d1) * 3.8);
    float e2 = exp(-dot(d2, d2) * 3.4);
    float2 flow = float2(-d1.y, d1.x) / (dot(d1, d1) + 0.06)
                - float2(-d2.y, d2.x) / (dot(d2, d2) + 0.07)
                + 0.35 * float2(sin(c_world.y * 3.5 + t * 0.4), cos(c_world.x * 3.1 - t * 0.3));
    float angle = atan2(flow.y, flow.x);
    float energy = clamp(e1 * 0.75 + e2 * 0.70 + 0.25 * (0.5 + 0.5 * sin(length(flow) * 2.0 - t * 0.8)), 0.0, 1.0);

    float2 dir = float2(cos(angle), sin(angle));
    float needle_len = lerp(0.18, 0.36, energy);
    float d_line = lm_sd_segment(f, -dir * needle_len * 0.45, dir * needle_len * 0.55);
    float aa = max(fwidth(d_line), 0.012);
    float line_w = lerp(0.018, 0.030, energy);
    float needle = 1.0 - smoothstep(line_w - aa, line_w + aa, d_line);

    // 针尖微亮点。
    float tip_d = length(f - dir * needle_len * 0.55);
    float tip = 1.0 - smoothstep(0.036 - aa, 0.036 + aa, tip_d);

    float3 col = lerp(pal.secondary, pal.primary, energy);
    float alpha = (needle * lerp(0.28, 0.88, energy) + tip * energy * 0.45) * fade * pal.ink_strength;
    return col * alpha;
}

// ---------------------------------------------------------------------------
// 2. neural_topology（神经张量拓扑：3x3 邻域 Jittered 节点 + 解析线段 + 脉冲波）
// ---------------------------------------------------------------------------
float2 neural_node(float2 id, float t) {
    float2 r = hash22(id);
    return id + 0.5 + 0.34 * sin(t * (0.35 + 0.25 * r.x) + TAU * r);
}

float3 render_neural_topology(float2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = mul(rot2(sin(t * 0.14) * 0.22), sp);
        }
        float z_tilt = 1.35 - sp.y * 0.38;
        sp = float2(sp.x / max(z_tilt, 0.45), sp.y / max(z_tilt, 0.45));
        fade = smoothstep(0.45, 0.95, z_tilt);
    }

    float scale = 10.0 * d_scale;
    float2 uv = sp * scale;
    float2 id = floor(uv);
    float aa = max(fwidth(uv.x), 0.014);

    float2 center_node = neural_node(id, t);
    float min_node_d = 10.0;
    float edge_acc = 0.0;
    float pulse_acc = 0.0;

    // 3x3 邻域节点距离与拓扑连边。
    for (int j = -1; j <= 1; ++j) {
        for (int i = -1; i <= 1; ++i) {
            float2 nid = id + float2(float(i), float(j));
            float2 npos = neural_node(nid, t);
            float nd = length(uv - npos);
            min_node_d = min(min_node_d, nd);

            if (i == 0 && j == 0) continue;
            float dist_pair = length(npos - center_node);
            if (dist_pair < 1.38) {
                float d_seg = lm_sd_segment(uv, center_node, npos);
                float weight = smoothstep(1.38, 0.65, dist_pair);
                float edge = (1.0 - smoothstep(0.009 - aa, 0.009 + aa, d_seg)) * weight;
                edge_acc = max(edge_acc, edge * 0.55);

                // 沿边行进的推理脉冲波。
                float proj = clamp(dot(uv - center_node, npos - center_node) / max(dot(npos - center_node, npos - center_node), 1e-5), 0.0, 1.0);
                float wave_pos = frac(t * 0.28 + hash21(nid) * 1.7);
                float d_wave = (proj - wave_pos) * 7.5;
                float pulse = exp(-(d_wave * d_wave)) * edge;
                pulse_acc = max(pulse_acc, pulse);
            }
        }
    }

    float node_core = 1.0 - smoothstep(0.032 - aa, 0.032 + aa, min_node_d);
    float node_halo = exp(-min_node_d * 11.5) * 0.28;

    float3 col = pal.secondary * edge_acc
               + pal.primary * (node_core * 0.85 + node_halo)
               + pal.highlight * pulse_acc * 0.95;
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 3. latent_manifold（潜空间点云：3D 球面/环形分层流形 + 赤道参考环 + 仅 3D 旋转）
// ---------------------------------------------------------------------------
float3 render_latent_manifold(float2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float radius = 0.58;
    float d = length(p);
    float aa = max(fwidth(d), 0.003);

    float3 acc = float3(0.0);
    // 赤道与经纬参考环。
    float tilt = is_3d ? 0.52 : 1.0;
    float ring_rot = (is_3d && rot_3d) ? t * 0.14 : 0.0;
    float2 rp = mul(rot2(ring_rot), p);
    float eq_r = length(float2(rp.x, rp.y / max(tilt, 0.35)));
    float eq = (1.0 - smoothstep(0.0025, 0.0025 + aa, abs(eq_r - radius))) * 0.36;
    float eq_inner = (1.0 - smoothstep(0.002, 0.002 + aa, abs(eq_r - radius * 0.72))) * 0.20;
    acc += pal.secondary * (eq + eq_inner);

    // 球面/环形分层流形点云（使用球面坐标网格 + 空间哈希，零 CPU 开销）。
    if (d < radius * 1.18) {
        float layers = is_3d ? 3.0 : 2.0;
        float n_lat = floor(14.0 * d_scale);
        float n_lon = floor(28.0 * d_scale);
        for (float l = 0.0; l < 3.0; ++l) {
            if (l >= layers) break;
            float r_layer = radius * lerp(0.68, 1.02, l / max(layers - 1.0, 1.0));
            if (d > r_layer * 1.06) continue;
            float z = sqrt(max(r_layer * r_layer - d * d, 0.0));
            float3 sp = float3(p.x, p.y, (l == 1.0) ? -z : z);

            if (is_3d) {
                float pitch = 0.48;
                float yaw = rot_3d ? (t * 0.16 + l * 0.4) : (0.35 + l * 0.25);
                sp.xz = mul(rot2(yaw), sp.xz);
                sp.yz = mul(rot2(pitch), sp.yz);
            }
            float lat = asin(clamp(sp.y / r_layer, -1.0, 1.0)) / PI + 0.5;
            float lon = (abs(sp.x) + abs(sp.z) > 1e-6) ? (atan2(sp.z, sp.x) / TAU + 0.5) : 0.5;
            float2 g = float2(lon * n_lon, lat * n_lat);
            float2 gid = floor(g);
            float2 gf = frac(g) - 0.5;
            float rnd = hash21(gid + l * 13.7);
            float2 jitter = (hash22(gid + 5.1) - 0.5) * 0.42;
            float pd = length(gf - jitter);
            float dot_r = lerp(0.048, 0.105, rnd);
            float depth_w = lerp(0.32, 0.95, 0.5 + 0.5 * (z / r_layer));
            float breathe = 0.72 + 0.28 * sin(t * 1.1 + rnd * TAU);
            float pt = (1.0 - smoothstep(dot_r - 0.06, dot_r + 0.06, pd)) * depth_w * breathe;
            float3 dot_col = lerp(pal.secondary, pal.primary, rnd * 0.75 + 0.25);
            acc += dot_col * pt * 0.52;
        }
    }

    // 核心微光晕。
    acc += pal.primary * exp(-d * d * 5.2) * 0.16;
    return acc * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 4. attention_matrix（注意力微阵：精密微十字准星 + 正交扫描权重波）
// ---------------------------------------------------------------------------
float3 render_attention_matrix(float2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = mul(rot2(sin(t * 0.12) * 0.16), sp);
        }
        float z_tilt = 1.32 - sp.y * 0.34;
        sp = float2(sp.x / max(z_tilt, 0.45), sp.y / max(z_tilt, 0.45));
        fade = smoothstep(0.42, 0.92, z_tilt);
    }

    float freq = 15.0 * d_scale;
    float2 uv = sp * freq;
    float2 id = floor(uv);
    float2 f = frac(uv) - 0.5;
    float aa = max(fwidth(uv.x), 0.014);

    // 正交扫描注意力权重波。
    float scan_x = sin(id.x * 0.45 - t * 0.95) * 0.5 + 0.5;
    float scan_y = cos(id.y * 0.52 + t * 0.72) * 0.5 + 0.5;
    float pulse = pow(max(scan_x * scan_y, 1e-5), 2.2);
    float rnd = hash21(id);
    float weight = clamp(pulse * 0.85 + 0.18 * sin(t * 0.8 + rnd * TAU) * 0.5 + 0.18, 0.0, 1.0);

    // 精密微十字准星。
    float arm = lerp(0.09, 0.21, weight);
    float thick = lerp(0.013, 0.024, weight);
    float hx = (1.0 - smoothstep(thick - aa, thick + aa, abs(f.y)))
             * (1.0 - smoothstep(arm - aa, arm + aa, abs(f.x)));
    float hy = (1.0 - smoothstep(thick - aa, thick + aa, abs(f.x)))
             * (1.0 - smoothstep(arm - aa, arm + aa, abs(f.y)));
    float cross_m = max(hx, hy);

    // 激活单元格微柔光。
    float box = (1.0 - smoothstep(0.32 - aa, 0.32 + aa, max(abs(f.x), abs(f.y)))) * pulse * 0.18;

    float3 col = lerp(pal.secondary, pal.primary, weight) * cross_m * lerp(0.24, 0.88, weight)
               + pal.highlight * box;
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 5. dot_matrix（点阵波场：3D 透视起伏微点阵）
// ---------------------------------------------------------------------------
float3 render_dot_matrix(float2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = mul(rot2(t * 0.04 + sin(t * 0.15) * 0.14), sp);
        }
        float z_plane = 1.48 - sp.y * 0.62;
        if (z_plane < 0.32) return float3(0.0);
        sp = float2(sp.x / z_plane, (sp.y + 0.16) / z_plane);
        fade = smoothstep(0.32, 0.88, z_plane) * smoothstep(2.5, 1.15, z_plane);
    }

    float freq = 24.0 * d_scale;
    float2 uv = sp * freq;
    float2 id = floor(uv);
    float2 f = frac(uv) - 0.5;
    float2 w = (id + 0.5) / freq;

    // 叠加正弦波高度起伏。
    float h = 0.5 + 0.5 * sin(w.x * 5.2 + t * 0.85) * cos(w.y * 4.4 - t * 0.62);
    float ripple = 0.5 + 0.5 * sin(length(w) * 8.5 - t * 1.15);
    float wave = lerp(h, ripple, 0.42);
    f.y -= (wave - 0.5) * (is_3d ? 0.36 : 0.08);

    float d = length(f);
    float aa = max(fwidth(d), 0.015);
    float dot_r = lerp(0.042, 0.125, wave);
    float dot_m = 1.0 - smoothstep(dot_r - aa, dot_r + aa, d);

    float3 col = lerp(pal.secondary, pal.primary, wave) * dot_m * lerp(0.24, 0.90, wave);
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 6. topo_contours（等高线波纹：frac(h * N) 解析抗锯齿等高线）
// ---------------------------------------------------------------------------
float topo_height(float2 p, float t) {
    float h = sin(p.x * 2.8 + t * 0.24) * cos(p.y * 2.4 - t * 0.18) * 0.48;
    h += sin((p.x + p.y) * 2.1 - t * 0.15) * 0.28;
    h += cos(length(p - float2(0.32 * sin(t * 0.2), 0.24 * cos(t * 0.17))) * 4.5 - t * 0.3) * 0.24;
    return h * 0.5 + 0.5;
}

float3 render_topo_contours(float2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = mul(rot2(t * 0.05 + sin(t * 0.12) * 0.12), sp);
        }
        float z_tilt = 1.38 - sp.y * 0.42;
        sp = float2(sp.x / max(z_tilt, 0.42), sp.y / max(z_tilt, 0.42));
        fade = smoothstep(0.42, 0.92, z_tilt);
    }

    float h = topo_height(sp, t);
    float bands = 10.0 * d_scale;
    float v = h * bands;
    float dist_to_line = abs(frac(v - 0.5) - 0.5);
    float fw = max(fwidth(v), 0.008);
    float line = 1.0 - smoothstep(fw * 0.65, fw * 1.65, dist_to_line);

    // 主等高线（每 3 条加亮）。
    float major_v = h * (bands / 3.0);
    float major_d = abs(frac(major_v - 0.5) - 0.5);
    float major_fw = max(fwidth(major_v), 0.004);
    float major = 1.0 - smoothstep(major_fw * 0.75, major_fw * 1.85, major_d);

    float3 col = pal.secondary * line * 0.42 + pal.primary * major * 0.72;
    // 极微地形明暗层次。
    col += pal.primary * smoothstep(0.55, 0.98, h) * 0.08;
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 7. fluid_mesh（流体色域：多节点低饱和有机色域融合，纯 2D）
// ---------------------------------------------------------------------------
float3 render_fluid_mesh(float2 p, float t, float d_scale, Palette pal) {
    float freq = lerp(0.82, 1.85, clamp((d_scale - 0.4) / 2.6, 0.0, 1.0));
    float2 fp = p * freq + float2(
        sin(p.y * (1.8 + 0.9 * d_scale) + t * 0.21),
        cos(p.x * (1.6 + 0.8 * d_scale) - t * 0.17)
    ) * (0.04 + 0.03 * d_scale);

    float2 c1 = float2(sin(t * 0.23) * 0.45, cos(t * 0.19) * 0.32);
    float2 c2 = float2(cos(t * 0.17) * 0.48, sin(t * 0.29) * 0.28);
    float2 c3 = float2(sin(t * 0.31 + 1.8) * 0.36, -cos(t * 0.21 + 0.7) * 0.34);
    float2 c4 = float2(-cos(t * 0.15 + 2.3) * 0.52, sin(t * 0.22 + 1.4) * 0.24);

    float falloff = lerp(1.6, 3.8, clamp((d_scale - 0.4) / 2.6, 0.0, 1.0));
    float b1 = exp(-dot(fp - c1, fp - c1) * falloff);
    float b2 = exp(-dot(fp - c2, fp - c2) * falloff * 1.12);
    float b3 = exp(-dot(fp - c3, fp - c3) * falloff * 0.95);
    float b4 = exp(-dot(fp - c4, fp - c4) * falloff * 1.25);

    float3 col = pal.primary * (b1 * 0.52 + b3 * 0.38)
               + pal.secondary * (b2 * 0.48 + b4 * 0.35)
               + pal.highlight * (b1 * b2 * 0.42);
    return col * 0.75 * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 8. silk_ribbons（丝绸波浪：多层半透明波带 + 细高光边，纯 2D）
// ---------------------------------------------------------------------------
float3 render_silk_ribbons(float2 p, float t, float d_scale, Palette pal) {
    float3 acc = float3(0.0);
    int layers = clamp(int(round(6.0 * d_scale)), 3, 18);
    for (int i = 0; i < 18; ++i) {
        if (i >= layers) break;
        float fi = float(i);
        float k = fi / max(float(layers - 1), 1.0);
        float base_y = lerp(-0.38, 0.38, k);
        float wave = sin(p.x * (2.4 + 0.30 * fi) + t * (0.28 + 0.03 * fi) + fi * 1.1) * (0.10 + 0.022 * sin(fi))
                   + cos(p.x * (1.3 - 0.06 * fi) - t * 0.19 + fi * 0.7) * 0.045;
        float dist = p.y - (base_y + wave);
        float band = smoothstep(0.20, -0.02, abs(dist)) * (0.95 / max(float(layers), 4.0));
        float aa = max(fwidth(dist), 0.0025);
        float edge = 1.0 - smoothstep(0.0018, 0.0018 + aa * 1.35, abs(dist));
        float3 c = lerp(pal.secondary, pal.primary, k);
        acc += c * band + lerp(c, pal.highlight, 0.45) * edge * 0.48;
    }
    return acc * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 9. prism_facets（棱镜折射：斜向雾面玻璃切面与折射光带，纯 2D）
// ---------------------------------------------------------------------------
float3 render_prism_facets(float2 p, float t, float d_scale, Palette pal) {
    float2 rp = mul(rot2(0.46), p);
    float bands = 7.0 * d_scale;
    float x = rp.x * bands + sin(rp.y * 1.8 + t * 0.22) * 0.25;
    float cell = frac(x);
    float facet_id = floor(x);
    float rnd = hash21(float2(facet_id, 3.7));
    float sweep = 0.5 + 0.5 * sin(rp.x * 2.2 - rp.y * 0.9 + t * 0.42 + rnd * TAU);

    float aa = max(fwidth(x), 0.008);
    float edge = 1.0 - smoothstep(0.015, 0.015 + aa * 1.8, min(cell, 1.0 - cell));
    float sheen = smoothstep(0.0, 0.35, cell) * smoothstep(1.0, 0.45, cell) * (0.28 + 0.72 * sweep);
    float d_beam = (rp.x + rp.y * 0.35 - sin(t * 0.18) * 0.45) * 3.8;
    float beam = exp(-(d_beam * d_beam));

    float3 col = lerp(pal.secondary, pal.primary, rnd) * sheen * 0.30
               + pal.highlight * (edge * 0.42 + beam * 0.26);
    return col * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 10. ambient_drift（微尘景深：多层视差散景微粒，支持 2D/3D）
// ---------------------------------------------------------------------------
float3 render_ambient_drift(float2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float3 acc = float3(0.0);
    int layers = is_3d ? 4 : 3;
    for (int l = 0; l < 4; ++l) {
        if (l >= layers) break;
        float fl = float(l);
        float scale = (5.2 + fl * 3.4) * d_scale;
        float2 drift = float2(t * (0.04 + fl * 0.025), -t * (0.025 + fl * 0.018));
        float2 sp = p;
        if (is_3d && rot_3d) {
            sp = mul(rot2(sin(t * 0.08 + fl) * 0.12), sp);
        }
        float2 uv = sp * scale + drift + float2(fl * 4.3, fl * 2.7);
        float2 id = floor(uv);
        float2 f = frac(uv) - 0.5;
        float2 r = hash22(id + fl * 19.1);
        float2 pos = (r - 0.5) * 0.62 + 0.08 * sin(t * (0.5 + r.x) + r * TAU);
        float d = length(f - pos);
        float rad = lerp(0.032, 0.088, 1.0 - fl / 3.5);
        float bokeh = smoothstep(rad + 0.065, rad * 0.32, d);
        float twinkle = 0.55 + 0.45 * sin(t * (0.9 + r.y * 1.4) + r.x * TAU);
        float layer_w = lerp(0.32, 0.80, fl / 3.0);
        acc += lerp(pal.secondary, pal.primary, r.x) * bokeh * twinkle * layer_w * 0.46;
    }
    return acc * pal.ink_strength;
}

[shader("fragment")]
FragOut main([[vk::location(0)]] float2 v_uv : TEXCOORD0) {
    FragOut o;
    float opacity = clamp(pc.opacity, 0.0, 1.0);
    if (opacity <= 0.001) {
        o.out_color = float4(0.0);
        o.out_glyph_w = float4(0.0);
        return o;
    }

    bool is_dark = (pc.flags & FLAG_DARK) != 0u;
    bool is_3d = (pc.flags & FLAG_3D) != 0u;
    bool rot_3d = (pc.flags & FLAG_ROTATE_3D) != 0u;
    bool sync_accent = (pc.flags & FLAG_SYNC_ACCENT) != 0u;
    bool is_hc = (pc.flags & FLAG_HIGH_CONTRAST) != 0u;

    float2 res = max(pc.resolution, float2(1.0));
    float aspect = res.x / res.y;
    float2 p = (v_uv - 0.5) * float2(aspect, 1.0);

    float3 accent_srgb = clamp(float3(pc.accent_r, pc.accent_g, pc.accent_b), 0.0, 1.0);
    Palette pal = resolve_palette(is_dark, is_hc, sync_accent, accent_srgb);

    // 渐变基底。
    float grad_t = clamp(v_uv.x * 0.42 + v_uv.y * 0.58, 0.0, 1.0);
    float3 base_srgb = lerp(pal.base_start, pal.base_end, grad_t);

    float d_scale = density_factor(pc.density);
    float t = pc.phase;

    // 调度全部 10 款预设。
    float3 fx_srgb = float3(0.0);
    if (pc.preset_id == 0u) {
        fx_srgb = render_vector_field(p, aspect, t, d_scale, is_3d, rot_3d, pal);
    } else if (pc.preset_id == 1u) {
        fx_srgb = render_neural_topology(p, t, d_scale, is_3d, rot_3d, pal);
    } else if (pc.preset_id == 2u) {
        fx_srgb = render_latent_manifold(p, t, d_scale, is_3d, rot_3d, pal);
    } else if (pc.preset_id == 3u) {
        fx_srgb = render_attention_matrix(p, t, d_scale, is_3d, rot_3d, pal);
    } else if (pc.preset_id == 4u) {
        fx_srgb = render_dot_matrix(p, t, d_scale, is_3d, rot_3d, pal);
    } else if (pc.preset_id == 5u) {
        fx_srgb = render_topo_contours(p, t, d_scale, is_3d, rot_3d, pal);
    } else if (pc.preset_id == 6u) {
        fx_srgb = render_fluid_mesh(p, t, d_scale, pal);
    } else if (pc.preset_id == 7u) {
        fx_srgb = render_silk_ribbons(p, t, d_scale, pal);
    } else if (pc.preset_id == 8u) {
        fx_srgb = render_prism_facets(p, t, d_scale, pal);
    } else {
        fx_srgb = render_ambient_drift(p, t, d_scale, is_3d, rot_3d, pal);
    }

    // 合成效果层与基底（深色主题采用柔和叠加，浅色主题按覆盖度向墨色插值以保持清晰对比）。
    float fx_luma = clamp(length(fx_srgb), 0.0, 1.0);
    float3 light_ink = fx_srgb / max(fx_luma, 1e-4);
    float3 light_mixed = lerp(
        base_srgb,
        clamp(light_ink * 0.62, 0.0, 1.0),
        clamp(fx_luma * 0.48, 0.0, 0.58)
    );
    float3 final_srgb = is_dark
        ? clamp(base_srgb + fx_srgb * 0.72, 0.0, 1.0)
        : clamp(light_mixed, 0.0, 1.0);

    // 边缘微暗角（深色压暗收敛视觉中心，浅色极轻柔微晕）。
    float r_norm = length((v_uv - 0.5) * float2(1.18, 1.12));
    float vig = smoothstep(0.35, 1.25, r_norm);
    final_srgb = is_dark
        ? final_srgb * (1.0 - vig * 0.26)
        : lerp(final_srgb, pal.base_end, vig * 0.16);

    // 可读性压暗遮罩（主题适配 scrim）。
    float scrim = clamp(pc.scrim, 0.0, 1.0);
    if (scrim > 0.0) {
        float3 scrim_target = is_dark ? float3(0.04, 0.05, 0.07) : float3(0.97, 0.98, 0.99);
        final_srgb = lerp(final_srgb, scrim_target, scrim * 0.72);
    }

    // 线性预乘 Alpha 输出，确保与底层 DWM 材质及上层 UI 正确混合。
    float3 final_linear = srgb_to_linear(clamp(final_srgb, 0.0, 1.0));
    o.out_color = float4(final_linear * opacity, opacity);
    o.out_glyph_w = float4(0.0);
    return o;
}
