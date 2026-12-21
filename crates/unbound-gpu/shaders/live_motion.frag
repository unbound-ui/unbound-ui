#version 460

// ---------------------------------------------------------------------------
// 实时动效（LiveMotion）全屏程序化 Vulkan 片元着色器。
//
// 复用全屏三角形顶点着色器 `backdrop.vert`（3 顶点零顶点缓冲 `vkCmdDraw(3, 1, 0, 0)`）。
// 通过 48 字节 Push Constants 驱动全部 10 款预设，零描述符集、零每帧缓冲分配：
//   0: vector_field     — 精密向量场（高密微针网格 + 双涡旋势场 + 2D/3D 透视倾斜与仅 3D 旋转）
//   1: neural_topology  — 神经张量拓扑（3x3 邻域 Voronoi/Jittered 节点 + 解析线段距离场 + 推理脉冲波）
//   2: latent_manifold  — 潜空间点云（3D 球面/环形分层流形点云 + 赤道参考环 + 仅 3D 旋转）
//   3: attention_matrix — 注意力微阵（精密微十字准星 + 正交扫描权重波）
//   4: dot_matrix       — 点阵波场（3D 透视起伏微点阵）
//   5: topo_contours    — 等高线波纹（连续标量场 fract(h * N) 解析抗锯齿等高线，支持 2D/3D 倾斜）
//   6: fluid_mesh       — 流体色域（多节点低饱和有机色域融合，纯 2D）
//   7: silk_ribbons     — 丝绸波浪（多层半透明波带 + 细高光边，纯 2D）
//   8: prism_facets     — 棱镜折射（斜向雾面玻璃切面与折射光带，纯 2D）
//   9: ambient_drift    — 微尘景深（多层视差散景微粒，支持 2D/3D）
//
// 输出严格遵循 Premultiplied Alpha 线性色彩空间，可直接叠加于底层 DWM 后景材质之上、业务 UI 之下。
// ---------------------------------------------------------------------------

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;
layout(location = 1) out vec4 out_glyph_w;

layout(push_constant) uniform LiveMotionPushConstants {
    // 目标视口物理像素尺寸 (width, height)。
    vec2 resolution;
    // 连续动效相位秒数（已由 LiveMotionClock 完成速率与失焦平滑放慢积分）。
    float phase;
    // 叠加层总体不透明度 [0.0, 1.0]。
    float opacity;
    // 可读性压暗遮罩强度 [0.0, 1.0]。
    float scrim;
    // 预设编号 (0..=9)。
    uint preset_id;
    // 画面密度档位 (0=Simple, 1=Medium, 2=Dense, 3=UltraDense)。
    uint density_level;
    // 色调模式 (0=MutedAccent, 1=EditorialDual, 2=SwissMono)。
    uint color_tone;
    // 主题强调色（归一化 sRGB r, g, b）。
    float accent_r;
    float accent_g;
    float accent_b;
    // 状态位：bit0=is_dark, bit1=is_3d, bit2=rotate_3d, bit3=sync_accent, bit4=is_high_contrast。
    uint flags;
} pc;

const float PI = 3.14159265359;
const float TAU = 6.28318530718;

const uint FLAG_DARK = 1u << 0u;
const uint FLAG_3D = 1u << 1u;
const uint FLAG_ROTATE_3D = 1u << 2u;
const uint FLAG_SYNC_ACCENT = 1u << 3u;
const uint FLAG_HIGH_CONTRAST = 1u << 4u;

const uint TONE_MUTED_ACCENT = 0u;
const uint TONE_EDITORIAL_DUAL = 1u;
const uint TONE_SWISS_MONO = 2u;

vec3 srgb_to_linear(vec3 c) {
    vec3 lo = c / 12.92;
    vec3 hi = pow(max((c + 0.055) / 1.055, vec3(0.0)), vec3(2.4));
    return mix(lo, hi, step(vec3(0.04045), c));
}

float hash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

vec2 hash22(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

mat2 rot2(float a) {
    float c = cos(a);
    float s = sin(a);
    return mat2(c, -s, s, c);
}

float sd_segment(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float denom = max(dot(ba, ba), 1e-6);
    float h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h);
}

float density_factor(uint level) {
    if (level == 0u) return 0.55;
    if (level == 1u) return 0.78;
    if (level == 3u) return 1.38;
    return 1.0;
}

// ---------------------------------------------------------------------------
// 调色板解析（低饱和高级感：MutedAccent / EditorialDual / SwissMono）
// ---------------------------------------------------------------------------
struct Palette {
    vec3 base_start;
    vec3 base_end;
    vec3 primary;
    vec3 secondary;
    vec3 highlight;
    float ink_strength;
};

Palette resolve_palette(bool is_dark, bool is_hc, bool sync_accent, vec3 accent_srgb) {
    Palette pal;
    if (is_hc) {
        pal.base_start = vec3(0.0);
        pal.base_end = vec3(0.07);
        pal.primary = accent_srgb;
        pal.secondary = vec3(0.86);
        pal.highlight = vec3(1.0);
        pal.ink_strength = 0.85;
        return pal;
    }

    float sync = sync_accent ? 1.0 : 0.0;
    vec3 champagne = vec3(0.831, 0.714, 0.525);
    vec3 warm_ink = vec3(0.541, 0.431, 0.290);

    vec3 dark_a = vec3(0.071, 0.078, 0.102);
    vec3 dark_b = vec3(0.110, 0.125, 0.165);
    vec3 light_a = vec3(0.957, 0.965, 0.980);
    vec3 light_b = vec3(0.902, 0.922, 0.957);

    vec3 base_a = is_dark ? dark_a : light_a;
    vec3 base_b = is_dark ? dark_b : light_b;

    if (pc.color_tone == TONE_EDITORIAL_DUAL) {
        pal.base_start = mix(base_a, vec3(0.47, 0.49, 0.54), 0.06);
        pal.base_end = mix(base_b, vec3(0.56, 0.50, 0.43), 0.08);
        pal.primary = is_dark
            ? mix(vec3(0.604, 0.643, 0.714), accent_srgb, 0.18 * sync)
            : mix(vec3(0.361, 0.400, 0.463), accent_srgb, 0.16 * sync);
        pal.secondary = is_dark ? champagne : warm_ink;
        pal.highlight = is_dark ? mix(champagne, vec3(0.96), 0.25) : mix(warm_ink, vec3(0.15), 0.20);
        pal.ink_strength = is_dark ? 0.80 : 0.62;
    } else if (pc.color_tone == TONE_SWISS_MONO) {
        pal.base_start = is_dark ? vec3(0.063, 0.063, 0.071) : vec3(0.973, 0.973, 0.973);
        pal.base_end = is_dark ? vec3(0.133, 0.133, 0.149) : vec3(0.894, 0.894, 0.910);
        pal.primary = is_dark ? vec3(0.839, 0.839, 0.863) : vec3(0.220, 0.220, 0.243);
        pal.secondary = is_dark ? vec3(0.541, 0.541, 0.580) : vec3(0.478, 0.478, 0.510);
        pal.highlight = is_dark ? vec3(0.94) : vec3(0.12);
        pal.ink_strength = is_dark ? 0.76 : 0.60;
    } else {
        // MutedAccent（默认）。
        pal.base_start = mix(base_a, accent_srgb, 0.08 * sync);
        pal.base_end = mix(base_b, accent_srgb, 0.14 * sync);
        pal.primary = is_dark
            ? mix(vec3(0.533, 0.635, 0.800), accent_srgb, 0.48 * sync)
            : mix(vec3(0.267, 0.337, 0.447), accent_srgb, 0.45 * sync);
        pal.secondary = is_dark
            ? mix(vec3(0.424, 0.494, 0.620), accent_srgb, 0.32 * sync)
            : mix(vec3(0.439, 0.502, 0.596), accent_srgb, 0.30 * sync);
        pal.highlight = is_dark
            ? mix(pal.primary, vec3(0.92, 0.95, 1.0), 0.38)
            : mix(pal.primary, vec3(0.12, 0.18, 0.28), 0.22);
        pal.ink_strength = is_dark ? 0.82 : 0.65;
    }
    return pal;
}

// ---------------------------------------------------------------------------
// 1. vector_field（精密向量场：高密微针网格 + 双涡旋势场 + 2D/3D 透视与仅 3D 旋转）
// ---------------------------------------------------------------------------
vec3 render_vector_field(vec2 p, float aspect, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    vec2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = rot2(sin(t * 0.18) * 0.28 + t * 0.05) * sp;
        }
        float z_plane = 1.45 - sp.y * 0.55;
        if (z_plane < 0.35) {
            return vec3(0.0);
        }
        sp = vec2(sp.x / z_plane, (sp.y + 0.12) / z_plane);
        fade = smoothstep(0.35, 0.95, z_plane) * smoothstep(2.6, 1.15, z_plane);
    }

    float grid_freq = 16.0 * d_scale;
    vec2 uv = sp * grid_freq;
    vec2 cell_id = floor(uv);
    vec2 f = fract(uv) - 0.5;
    vec2 c_world = (cell_id + 0.5) / grid_freq;

    // 双涡旋势场方向与能量强度。
    vec2 v1 = vec2(sin(t * 0.27) * 0.42 * aspect, cos(t * 0.22) * 0.28);
    vec2 v2 = vec2(-cos(t * 0.19) * 0.38 * aspect, sin(t * 0.25) * 0.32);
    vec2 d1 = c_world - v1;
    vec2 d2 = c_world - v2;
    float e1 = exp(-dot(d1, d1) * 3.8);
    float e2 = exp(-dot(d2, d2) * 3.4);
    vec2 flow = vec2(-d1.y, d1.x) / (dot(d1, d1) + 0.06)
              - vec2(-d2.y, d2.x) / (dot(d2, d2) + 0.07)
              + 0.35 * vec2(sin(c_world.y * 3.5 + t * 0.4), cos(c_world.x * 3.1 - t * 0.3));
    float angle = atan(flow.y, flow.x);
    float energy = clamp(e1 * 0.75 + e2 * 0.70 + 0.25 * (0.5 + 0.5 * sin(length(flow) * 2.0 - t * 0.8)), 0.0, 1.0);

    vec2 dir = vec2(cos(angle), sin(angle));
    float needle_len = mix(0.20, 0.42, energy);
    float d_line = sd_segment(f, -dir * needle_len * 0.45, dir * needle_len * 0.55);
    float aa = max(fwidth(d_line), 0.012);
    float line_w = mix(0.022, 0.036, energy);
    float needle = 1.0 - smoothstep(line_w - aa, line_w + aa, d_line);

    // 针尖微亮点。
    float tip_d = length(f - dir * needle_len * 0.55);
    float tip = 1.0 - smoothstep(0.045 - aa, 0.045 + aa, tip_d);

    vec3 col = mix(pal.secondary, pal.primary, energy);
    float alpha = (needle * mix(0.28, 0.88, energy) + tip * energy * 0.45) * fade * pal.ink_strength;
    return col * alpha;
}

// ---------------------------------------------------------------------------
// 2. neural_topology（神经张量拓扑：3x3 邻域 Jittered 节点 + 解析线段 + 脉冲波）
// ---------------------------------------------------------------------------
vec2 neural_node(vec2 id, float t) {
    vec2 r = hash22(id);
    return id + 0.5 + 0.34 * sin(t * (0.35 + 0.25 * r.x) + TAU * r);
}

vec3 render_neural_topology(vec2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    vec2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = rot2(sin(t * 0.14) * 0.22) * sp;
        }
        float z_tilt = 1.35 - sp.y * 0.38;
        sp = vec2(sp.x / max(z_tilt, 0.45), sp.y / max(z_tilt, 0.45));
        fade = smoothstep(0.45, 0.95, z_tilt);
    }

    float scale = 5.2 * d_scale;
    vec2 uv = sp * scale;
    vec2 id = floor(uv);
    float aa = max(fwidth(uv.x), 0.015);

    vec2 center_node = neural_node(id, t);
    float min_node_d = 10.0;
    float edge_acc = 0.0;
    float pulse_acc = 0.0;

    // 3x3 邻域节点距离与拓扑连边。
    for (int j = -1; j <= 1; ++j) {
        for (int i = -1; i <= 1; ++i) {
            vec2 nid = id + vec2(float(i), float(j));
            vec2 npos = neural_node(nid, t);
            float nd = length(uv - npos);
            min_node_d = min(min_node_d, nd);

            if (i == 0 && j == 0) continue;
            float dist_pair = length(npos - center_node);
            if (dist_pair < 1.38) {
                float d_seg = sd_segment(uv, center_node, npos);
                float weight = smoothstep(1.38, 0.65, dist_pair);
                float edge = (1.0 - smoothstep(0.014 - aa, 0.014 + aa, d_seg)) * weight;
                edge_acc = max(edge_acc, edge * 0.55);

                // 沿边行进的推理脉冲波。
                float proj = clamp(dot(uv - center_node, npos - center_node) / max(dot(npos - center_node, npos - center_node), 1e-5), 0.0, 1.0);
                float wave_pos = fract(t * 0.28 + hash21(nid) * 1.7);
                float d_wave = (proj - wave_pos) * 7.5;
                float pulse = exp(-(d_wave * d_wave)) * edge;
                pulse_acc = max(pulse_acc, pulse);
            }
        }
    }

    float node_core = 1.0 - smoothstep(0.048 - aa, 0.048 + aa, min_node_d);
    float node_halo = exp(-min_node_d * 8.5) * 0.35;

    vec3 col = pal.secondary * edge_acc
             + pal.primary * (node_core * 0.85 + node_halo)
             + pal.highlight * pulse_acc * 0.95;
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 3. latent_manifold（潜空间点云：3D 球面/环形分层流形 + 赤道参考环 + 仅 3D 旋转）
// ---------------------------------------------------------------------------
vec3 render_latent_manifold(vec2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    float radius = 0.58;
    float d = length(p);
    float aa = max(fwidth(d), 0.003);

    vec3 acc = vec3(0.0);
    // 赤道与经纬参考环。
    float tilt = is_3d ? 0.52 : 1.0;
    float ring_rot = (is_3d && rot_3d) ? t * 0.14 : 0.0;
    vec2 rp = rot2(ring_rot) * p;
    float eq_r = length(vec2(rp.x, rp.y / max(tilt, 0.35)));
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
            float r_layer = radius * mix(0.68, 1.02, l / max(layers - 1.0, 1.0));
            if (d > r_layer * 1.06) continue;
            float z = sqrt(max(r_layer * r_layer - d * d, 0.0));
            vec3 sp = vec3(p.x, p.y, (l == 1.0) ? -z : z);

            if (is_3d) {
                float pitch = 0.48;
                float yaw = rot_3d ? (t * 0.16 + l * 0.4) : (0.35 + l * 0.25);
                sp.xz = rot2(yaw) * sp.xz;
                sp.yz = rot2(pitch) * sp.yz;
            }
            float lat = asin(clamp(sp.y / r_layer, -1.0, 1.0)) / PI + 0.5;
            float lon = (abs(sp.x) + abs(sp.z) > 1e-6) ? (atan(sp.z, sp.x) / TAU + 0.5) : 0.5;
            vec2 g = vec2(lon * n_lon, lat * n_lat);
            vec2 gid = floor(g);
            vec2 gf = fract(g) - 0.5;
            float rnd = hash21(gid + l * 13.7);
            vec2 jitter = (hash22(gid + 5.1) - 0.5) * 0.42;
            float pd = length(gf - jitter);
            float dot_r = mix(0.08, 0.16, rnd);
            float depth_w = mix(0.32, 0.95, 0.5 + 0.5 * (z / r_layer));
            float breathe = 0.72 + 0.28 * sin(t * 1.1 + rnd * TAU);
            float pt = (1.0 - smoothstep(dot_r - 0.06, dot_r + 0.06, pd)) * depth_w * breathe;
            vec3 dot_col = mix(pal.secondary, pal.primary, rnd * 0.75 + 0.25);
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
vec3 render_attention_matrix(vec2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    vec2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = rot2(sin(t * 0.12) * 0.16) * sp;
        }
        float z_tilt = 1.32 - sp.y * 0.34;
        sp = vec2(sp.x / max(z_tilt, 0.45), sp.y / max(z_tilt, 0.45));
        fade = smoothstep(0.42, 0.92, z_tilt);
    }

    float freq = 14.0 * d_scale;
    vec2 uv = sp * freq;
    vec2 id = floor(uv);
    vec2 f = fract(uv) - 0.5;
    float aa = max(fwidth(uv.x), 0.014);

    // 正交扫描注意力权重波。
    float scan_x = sin(id.x * 0.45 - t * 0.95) * 0.5 + 0.5;
    float scan_y = cos(id.y * 0.52 + t * 0.72) * 0.5 + 0.5;
    float pulse = pow(max(scan_x * scan_y, 1e-5), 2.2);
    float rnd = hash21(id);
    float weight = clamp(pulse * 0.85 + 0.18 * sin(t * 0.8 + rnd * TAU) * 0.5 + 0.18, 0.0, 1.0);

    // 精密微十字准星。
    float arm = mix(0.11, 0.24, weight);
    float thick = mix(0.016, 0.028, weight);
    float hx = (1.0 - smoothstep(thick - aa, thick + aa, abs(f.y)))
             * (1.0 - smoothstep(arm - aa, arm + aa, abs(f.x)));
    float hy = (1.0 - smoothstep(thick - aa, thick + aa, abs(f.x)))
             * (1.0 - smoothstep(arm - aa, arm + aa, abs(f.y)));
    float cross_m = max(hx, hy);

    // 激活单元格微柔光。
    float box = (1.0 - smoothstep(0.32 - aa, 0.32 + aa, max(abs(f.x), abs(f.y)))) * pulse * 0.18;

    vec3 col = mix(pal.secondary, pal.primary, weight) * cross_m * mix(0.24, 0.88, weight)
             + pal.highlight * box;
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 5. dot_matrix（点阵波场：3D 透视起伏微点阵）
// ---------------------------------------------------------------------------
vec3 render_dot_matrix(vec2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    vec2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = rot2(t * 0.04 + sin(t * 0.15) * 0.14) * sp;
        }
        float z_plane = 1.48 - sp.y * 0.62;
        if (z_plane < 0.32) return vec3(0.0);
        sp = vec2(sp.x / z_plane, (sp.y + 0.16) / z_plane);
        fade = smoothstep(0.32, 0.88, z_plane) * smoothstep(2.5, 1.15, z_plane);
    }

    float freq = 22.0 * d_scale;
    vec2 uv = sp * freq;
    vec2 id = floor(uv);
    vec2 f = fract(uv) - 0.5;
    vec2 w = (id + 0.5) / freq;

    // 叠加正弦波高度起伏。
    float h = 0.5 + 0.5 * sin(w.x * 5.2 + t * 0.85) * cos(w.y * 4.4 - t * 0.62);
    float ripple = 0.5 + 0.5 * sin(length(w) * 8.5 - t * 1.15);
    float wave = mix(h, ripple, 0.42);
    f.y -= (wave - 0.5) * (is_3d ? 0.36 : 0.08);

    float d = length(f);
    float aa = max(fwidth(d), 0.015);
    float dot_r = mix(0.055, 0.155, wave);
    float dot_m = 1.0 - smoothstep(dot_r - aa, dot_r + aa, d);

    vec3 col = mix(pal.secondary, pal.primary, wave) * dot_m * mix(0.24, 0.90, wave);
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 6. topo_contours（等高线波纹：fract(h * N) 解析抗锯齿等高线）
// ---------------------------------------------------------------------------
float topo_height(vec2 p, float t) {
    float h = sin(p.x * 2.8 + t * 0.24) * cos(p.y * 2.4 - t * 0.18) * 0.48;
    h += sin((p.x + p.y) * 2.1 - t * 0.15) * 0.28;
    h += cos(length(p - vec2(0.32 * sin(t * 0.2), 0.24 * cos(t * 0.17))) * 4.5 - t * 0.3) * 0.24;
    return h * 0.5 + 0.5;
}

vec3 render_topo_contours(vec2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    vec2 sp = p;
    float fade = 1.0;
    if (is_3d) {
        if (rot_3d) {
            sp = rot2(t * 0.05 + sin(t * 0.12) * 0.12) * sp;
        }
        float z_tilt = 1.38 - sp.y * 0.42;
        sp = vec2(sp.x / max(z_tilt, 0.42), sp.y / max(z_tilt, 0.42));
        fade = smoothstep(0.42, 0.92, z_tilt);
    }

    float h = topo_height(sp, t);
    float bands = 9.0 * d_scale;
    float v = h * bands;
    float dist_to_line = abs(fract(v - 0.5) - 0.5);
    float fw = max(fwidth(v), 0.008);
    float line = 1.0 - smoothstep(fw * 0.65, fw * 1.65, dist_to_line);

    // 主等高线（每 3 条加亮）。
    float major_v = h * (bands / 3.0);
    float major_d = abs(fract(major_v - 0.5) - 0.5);
    float major_fw = max(fwidth(major_v), 0.004);
    float major = 1.0 - smoothstep(major_fw * 0.75, major_fw * 1.85, major_d);

    vec3 col = pal.secondary * line * 0.42 + pal.primary * major * 0.72;
    // 极微地形明暗层次。
    col += pal.primary * smoothstep(0.55, 0.98, h) * 0.08;
    return col * fade * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 7. fluid_mesh（流体色域：多节点低饱和有机色域融合，纯 2D）
// ---------------------------------------------------------------------------
vec3 render_fluid_mesh(vec2 p, float t, float d_scale, Palette pal) {
    vec2 c1 = vec2(sin(t * 0.23) * 0.45, cos(t * 0.19) * 0.32);
    vec2 c2 = vec2(cos(t * 0.17) * 0.48, sin(t * 0.29) * 0.28);
    vec2 c3 = vec2(sin(t * 0.31 + 1.8) * 0.36, -cos(t * 0.21 + 0.7) * 0.34);
    vec2 c4 = vec2(-cos(t * 0.15 + 2.3) * 0.52, sin(t * 0.22 + 1.4) * 0.24);

    float falloff = mix(1.8, 2.8, clamp(d_scale - 0.4, 0.0, 1.0));
    float b1 = exp(-dot(p - c1, p - c1) * falloff);
    float b2 = exp(-dot(p - c2, p - c2) * falloff * 1.12);
    float b3 = exp(-dot(p - c3, p - c3) * falloff * 0.95);
    float b4 = exp(-dot(p - c4, p - c4) * falloff * 1.25);

    vec3 col = pal.primary * (b1 * 0.52 + b3 * 0.38)
             + pal.secondary * (b2 * 0.48 + b4 * 0.35)
             + pal.highlight * (b1 * b2 * 0.42);
    return col * 0.75 * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 8. silk_ribbons（丝绸波浪：多层半透明波带 + 细高光边，纯 2D）
// ---------------------------------------------------------------------------
vec3 render_silk_ribbons(vec2 p, float t, float d_scale, Palette pal) {
    vec3 acc = vec3(0.0);
    int layers = (pc.density_level == 0u) ? 4 : ((pc.density_level == 1u) ? 5 : ((pc.density_level == 3u) ? 9 : 7));
    for (int i = 0; i < 9; ++i) {
        if (i >= layers) break;
        float fi = float(i);
        float k = fi / max(float(layers - 1), 1.0);
        float base_y = mix(-0.36, 0.36, k);
        float wave = sin(p.x * (2.4 + 0.35 * fi) + t * (0.28 + 0.04 * fi) + fi * 1.1) * (0.11 + 0.025 * sin(fi))
                   + cos(p.x * (1.3 - 0.1 * fi) - t * 0.19 + fi * 0.7) * 0.05;
        float dist = p.y - (base_y + wave);
        float band = smoothstep(0.22, -0.02, abs(dist)) * 0.14;
        float aa = max(fwidth(dist), 0.0025);
        float edge = 1.0 - smoothstep(0.002, 0.002 + aa * 1.4, abs(dist));
        vec3 c = mix(pal.secondary, pal.primary, k);
        acc += c * band + mix(c, pal.highlight, 0.45) * edge * 0.55;
    }
    return acc * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 9. prism_facets（棱镜折射：斜向雾面玻璃切面与折射光带，纯 2D）
// ---------------------------------------------------------------------------
vec3 render_prism_facets(vec2 p, float t, float d_scale, Palette pal) {
    vec2 rp = rot2(0.46) * p;
    float bands = 6.0 * d_scale;
    float x = rp.x * bands + sin(rp.y * 1.8 + t * 0.22) * 0.25;
    float cell = fract(x);
    float facet_id = floor(x);
    float rnd = hash21(vec2(facet_id, 3.7));
    float sweep = 0.5 + 0.5 * sin(rp.x * 2.2 - rp.y * 0.9 + t * 0.42 + rnd * TAU);

    float aa = max(fwidth(x), 0.008);
    float edge = 1.0 - smoothstep(0.015, 0.015 + aa * 1.8, min(cell, 1.0 - cell));
    float sheen = smoothstep(0.0, 0.35, cell) * smoothstep(1.0, 0.45, cell) * (0.28 + 0.72 * sweep);
    float d_beam = (rp.x + rp.y * 0.35 - sin(t * 0.18) * 0.45) * 3.8;
    float beam = exp(-(d_beam * d_beam));

    vec3 col = mix(pal.secondary, pal.primary, rnd) * sheen * 0.30
             + pal.highlight * (edge * 0.42 + beam * 0.26);
    return col * pal.ink_strength;
}

// ---------------------------------------------------------------------------
// 10. ambient_drift（微尘景深：多层视差散景微粒，支持 2D/3D）
// ---------------------------------------------------------------------------
vec3 render_ambient_drift(vec2 p, float t, float d_scale, bool is_3d, bool rot_3d, Palette pal) {
    vec3 acc = vec3(0.0);
    int layers = is_3d ? 4 : 3;
    for (int l = 0; l < 4; ++l) {
        if (l >= layers) break;
        float fl = float(l);
        float scale = (3.8 + fl * 2.6) * d_scale;
        vec2 drift = vec2(t * (0.04 + fl * 0.025), -t * (0.025 + fl * 0.018));
        vec2 sp = p;
        if (is_3d && rot_3d) {
            sp = rot2(sin(t * 0.08 + fl) * 0.12) * sp;
        }
        vec2 uv = sp * scale + drift + vec2(fl * 4.3, fl * 2.7);
        vec2 id = floor(uv);
        vec2 f = fract(uv) - 0.5;
        vec2 r = hash22(id + fl * 19.1);
        vec2 pos = (r - 0.5) * 0.62 + 0.08 * sin(t * (0.5 + r.x) + r * TAU);
        float d = length(f - pos);
        float rad = mix(0.045, 0.12, 1.0 - fl / 3.5);
        float bokeh = smoothstep(rad + 0.08, rad * 0.35, d);
        float twinkle = 0.55 + 0.45 * sin(t * (0.9 + r.y * 1.4) + r.x * TAU);
        float layer_w = mix(0.32, 0.80, fl / 3.0);
        acc += mix(pal.secondary, pal.primary, r.x) * bokeh * twinkle * layer_w * 0.46;
    }
    return acc * pal.ink_strength;
}

void main() {
    float opacity = clamp(pc.opacity, 0.0, 1.0);
    if (opacity <= 0.001) {
        out_color = vec4(0.0);
        out_glyph_w = vec4(0.0);
        return;
    }

    bool is_dark = (pc.flags & FLAG_DARK) != 0u;
    bool is_3d = (pc.flags & FLAG_3D) != 0u;
    bool rot_3d = (pc.flags & FLAG_ROTATE_3D) != 0u;
    bool sync_accent = (pc.flags & FLAG_SYNC_ACCENT) != 0u;
    bool is_hc = (pc.flags & FLAG_HIGH_CONTRAST) != 0u;

    vec2 res = max(pc.resolution, vec2(1.0));
    float aspect = res.x / res.y;
    vec2 p = (v_uv - 0.5) * vec2(aspect, 1.0);

    vec3 accent_srgb = clamp(vec3(pc.accent_r, pc.accent_g, pc.accent_b), 0.0, 1.0);
    Palette pal = resolve_palette(is_dark, is_hc, sync_accent, accent_srgb);

    // 渐变基底。
    float grad_t = clamp(v_uv.x * 0.42 + v_uv.y * 0.58, 0.0, 1.0);
    vec3 base_srgb = mix(pal.base_start, pal.base_end, grad_t);

    float d_scale = density_factor(pc.density_level);
    float t = pc.phase;

    // 调度全部 10 款预设。
    vec3 fx_srgb = vec3(0.0);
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
    vec3 light_ink = fx_srgb / max(fx_luma, 1e-4);
    vec3 light_mixed = mix(
        base_srgb,
        clamp(light_ink * 0.62, 0.0, 1.0),
        clamp(fx_luma * 0.48, 0.0, 0.58)
    );
    vec3 final_srgb = is_dark
        ? clamp(base_srgb + fx_srgb * 0.72, 0.0, 1.0)
        : clamp(light_mixed, 0.0, 1.0);

    // 边缘微暗角（深色压暗收敛视觉中心，浅色极轻柔微晕）。
    float r_norm = length((v_uv - 0.5) * vec2(1.18, 1.12));
    float vig = smoothstep(0.35, 1.25, r_norm);
    final_srgb = is_dark
        ? final_srgb * (1.0 - vig * 0.26)
        : mix(final_srgb, pal.base_end, vig * 0.16);

    // 可读性压暗遮罩（主题适配 scrim）。
    float scrim = clamp(pc.scrim, 0.0, 1.0);
    if (scrim > 0.0) {
        vec3 scrim_target = is_dark ? vec3(0.04, 0.05, 0.07) : vec3(0.97, 0.98, 0.99);
        final_srgb = mix(final_srgb, scrim_target, scrim * 0.72);
    }

    // 线性预乘 Alpha 输出，确保与底层 DWM 材质及上层 UI 正确混合。
    vec3 final_linear = srgb_to_linear(clamp(final_srgb, 0.0, 1.0));
    out_color = vec4(final_linear * opacity, opacity);
    out_glyph_w = vec4(0.0);
}
