#version 460
#extension GL_EXT_nonuniform_qualifier : require

layout(location = 0) in vec3 v_world_pos;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec4 v_color;
layout(location = 3) in vec2 v_uv;

layout(set = 0, binding = 0, std140) uniform MeshViewportUniform {
    mat4 view_proj;
    mat4 view_matrix;
    vec4 color;
    vec4 aabb_min_mode;
    vec4 aabb_max_param;
    vec4 eye_pos_dist;
    vec4 light_dir_intensity;
    vec4 light_color_rough;
    vec4 material_params;
    uvec4 flags;
    vec4 bg_top;
    vec4 bg_bottom;
} ubo;

layout(set = 1, binding = 1) uniform sampler2D u_atlas_rgba[560];

layout(location = 0) out vec4 out_color;

const float PI = 3.14159265359;

vec3 safe_normalize(vec3 v, vec3 fallback) {
    float len = length(v);
    return (len > 1e-5) ? (v / len) : fallback;
}

// Decodes sRGB-encoded RGB into linear light (IEC 61966-2-1 EOTF).
vec3 srgb_to_linear(vec3 c) {
    vec3 x = clamp(c, vec3(0.0), vec3(1.0));
    vec3 lo = x / 12.92;
    vec3 hi = pow((x + 0.055) / 1.055, vec3(2.4));
    return mix(lo, hi, step(vec3(0.04045), x));
}

// Encodes linear light into sRGB (IEC 61966-2-1 OETF) for SrgbEncodedUnorm8 output.
vec3 linear_to_srgb(vec3 c) {
    vec3 x = clamp(c, vec3(0.0), vec3(1.0));
    vec3 lo = x * 12.92;
    vec3 hi = 1.055 * pow(x, vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), x));
}

// ACES Filmic tone mapping curve (Narkowicz fit) compressing linear HDR radiance into [0, 1].
vec3 aces_filmic_tonemap(vec3 x) {
    vec3 v = max(x, vec3(0.0));
    const float a = 2.51;
    const float b = 0.03;
    const float c = 2.43;
    const float d = 0.59;
    const float e = 0.14;
    return clamp((v * (a * v + b)) / (v * (c * v + d) + e), vec3(0.0), vec3(1.0));
}

float grid_line_factor(vec2 coord, float step_size) {
    vec2 scaled = coord / max(step_size, 1e-5);
    vec2 deriv = max(fwidth(scaled), vec2(1e-4));
    vec2 g = abs(fract(scaled - 0.5) - 0.5) / deriv;
    return 1.0 - min(min(g.x, g.y), 1.0);
}

void main() {
    int mode = int(ubo.aabb_min_mode.w + 0.5);

    if (mode == 7) {
        // Vertical background gradient from top (v_uv.y == 0) to bottom (v_uv.y == 1).
        float t = clamp(v_uv.y, 0.0, 1.0);
        out_color = mix(ubo.bg_top, ubo.bg_bottom, t);
        return;
    }

    if (mode == 3) {
        // Wireframe line rendering with configurable opacity.
        float opacity = clamp(ubo.material_params.y, 0.0, 1.0);
        out_color = vec4(ubo.color.rgb, ubo.color.a * opacity);
        return;
    }

    if (mode == 6) {
        // AABB wireframe box.
        out_color = ubo.color;
        return;
    }

    if (mode == 4) {
        // Point cloud shading.
        out_color = v_color * ubo.color;
        return;
    }

    uint up_axis = ubo.flags.z;

    if (mode == 5) {
        // Adaptive 10x major/minor ground reference grid on Y=0 (YUp) or Z=0 (ZUp).
        vec2 coord = (up_axis == 1u) ? v_world_pos.xy : v_world_pos.xz;
        float cam_dist = max(ubo.eye_pos_dist.w, 0.01);
        float log_dist = log(max(cam_dist * 0.25, 1e-4)) / log(10.0);
        float level = floor(log_dist);
        float frac_level = fract(log_dist);

        float step0 = pow(10.0, level);
        float step1 = step0 * 10.0;
        float step2 = step1 * 10.0;

        float line0 = grid_line_factor(coord, step0);
        float line1 = grid_line_factor(coord, step1);
        float line2 = grid_line_factor(coord, step2);

        float minor_alpha = line0 * (1.0 - frac_level) * 0.28 + line1 * 0.34;
        float major_alpha = max(line1 * (1.0 - frac_level * 0.45) * 0.55, line2 * frac_level * 0.60);
        float alpha = max(minor_alpha, major_alpha);
        vec3 col = mix(vec3(0.32, 0.35, 0.40), vec3(0.52, 0.56, 0.64), clamp(major_alpha * 1.5, 0.0, 1.0));

        if (ubo.flags.w != 0u) {
            vec2 deriv_axis = max(fwidth(coord), vec2(1e-4));
            float axis_x = 1.0 - min(abs(coord.y) / deriv_axis.y, 1.0);
            float axis_second = 1.0 - min(abs(coord.x) / deriv_axis.x, 1.0);
            vec3 second_axis_col = (up_axis == 1u)
                ? vec3(0.28, 0.80, 0.40)  // +Y green in ZUp
                : vec3(0.28, 0.52, 0.90); // +Z blue in YUp

            if (axis_x > 0.01) {
                col = mix(col, vec3(0.86, 0.28, 0.28), axis_x);
                alpha = max(alpha, axis_x * 0.85);
            }
            if (axis_second > 0.01) {
                col = mix(col, second_axis_col, axis_second);
                alpha = max(alpha, axis_second * 0.85);
            }
        }

        float extent = max(ubo.aabb_max_param.w, 1.0);
        float fade = clamp(1.0 - length(coord) / extent, 0.0, 1.0);
        fade = fade * fade;
        alpha *= fade;
        if (alpha <= 0.002) {
            discard;
        }
        out_color = vec4(col, alpha);
        return;
    }

    // Surface normal: screen-space derivative flat normal for Faceted (mode 1), interpolated otherwise.
    vec3 fallback_up = (up_axis == 1u) ? vec3(0.0, 0.0, 1.0) : vec3(0.0, 1.0, 0.0);
    vec3 n;
    if (mode == 1) {
        vec3 dx = dFdx(v_world_pos);
        vec3 dy = dFdy(v_world_pos);
        n = safe_normalize(cross(dx, dy), fallback_up);
    } else {
        n = safe_normalize(v_normal, fallback_up);
    }
    if (!gl_FrontFacing) {
        n = -n;
    }

    if (mode == 2) {
        // World-space normal visualization.
        out_color = vec4(n * 0.5 + 0.5, 1.0);
        return;
    }

    uint tex_mode = ubo.flags.x;
    uint tex_slot = ubo.flags.y;

    float alpha_cutoff = ubo.material_params.z;

    // Single-slot MatCap mode: transform world normal to view space and sample sphere map.
    if (tex_mode == 2u && tex_slot < 560u) {
        float mc_alpha = v_color.a * ubo.color.a;
        if (alpha_cutoff > 0.0 && mc_alpha < alpha_cutoff) {
            discard;
        }
        vec3 view_n = safe_normalize(mat3(ubo.view_matrix) * n, vec3(0.0, 0.0, 1.0));
        vec2 matcap_uv = vec2(view_n.x * 0.5 + 0.5, 0.5 - view_n.y * 0.5);
        vec4 mc = texture(u_atlas_rgba[nonuniformEXT(tex_slot)], matcap_uv);
        out_color = vec4(mc.rgb * ubo.color.rgb, mc_alpha);
        return;
    }

    // Decode sRGB vertex/base colors into linear space before GGX lighting.
    vec3 albedo = srgb_to_linear(v_color.rgb) * srgb_to_linear(ubo.color.rgb);
    float alpha = v_color.a * ubo.color.a;

    // Single-slot Albedo mode: decode sampled sRGB texture and multiply in linear space.
    if (tex_mode == 1u && tex_slot < 560u) {
        vec4 tex_albedo = texture(u_atlas_rgba[nonuniformEXT(tex_slot)], v_uv);
        albedo *= srgb_to_linear(tex_albedo.rgb);
        alpha *= tex_albedo.a;
    }

    // Alpha mask cutoff discard (ubo.material_params.z > 0.0 enables Mask mode).
    if (alpha_cutoff > 0.0 && alpha < alpha_cutoff) {
        discard;
    }

    // Lightweight GGX direct lighting + hemisphere ambient.
    float roughness = clamp(ubo.light_color_rough.w, 0.04, 1.0);
    float metallic = clamp(ubo.material_params.x, 0.0, 1.0);

    vec3 l_key = safe_normalize(ubo.light_dir_intensity.xyz, vec3(0.55, 0.78, 0.55));
    float l_intensity = max(ubo.light_dir_intensity.w, 0.0);
    vec3 l_color = max(ubo.light_color_rough.rgb, vec3(0.0));

    vec3 v = safe_normalize(ubo.eye_pos_dist.xyz - v_world_pos, vec3(0.0, 0.0, 1.0));
    vec3 h = safe_normalize(l_key + v, l_key);

    float ndotl = max(dot(n, l_key), 0.0);
    float ndotv = max(dot(n, v), 1e-4);
    float ndoth = max(dot(n, h), 0.0);
    float vdoth = max(dot(v, h), 0.0);

    // Trowbridge-Reitz GGX normal distribution function.
    float a = roughness * roughness;
    float a2 = a * a;
    float denom_d = ndoth * ndoth * (a2 - 1.0) + 1.0;
    float d_ggx = a2 / max(PI * denom_d * denom_d, 1e-5);

    // Schlick-GGX geometry term.
    float k = roughness + 1.0;
    k = (k * k) * 0.125;
    float g_v = ndotv / (ndotv * (1.0 - k) + k);
    float g_l = ndotl / (ndotl * (1.0 - k) + k);
    float g_vis = g_v * g_l;

    // Fresnel-Schlick approximation.
    vec3 f0 = mix(vec3(0.04), albedo, metallic);
    vec3 f = f0 + (vec3(1.0) - f0) * pow(clamp(1.0 - vdoth, 0.0, 1.0), 5.0);

    vec3 specular = (d_ggx * g_vis * f) / max(4.0 * ndotv * ndotl, 1e-4);
    vec3 kd = (vec3(1.0) - f) * (1.0 - metallic);
    vec3 diffuse = kd * albedo / PI;
    vec3 direct = (diffuse + specular) * l_color * (l_intensity * 2.2) * ndotl;

    // Hemisphere ambient aligned with the active world up axis.
    float up_dot = (up_axis == 1u) ? n.z : n.y;
    vec3 sky_col = vec3(0.22, 0.25, 0.30);
    vec3 ground_col = vec3(0.09, 0.10, 0.12);
    vec3 hemi = mix(ground_col, sky_col, up_dot * 0.5 + 0.5);
    vec3 ambient_diff = hemi * albedo * (1.0 - metallic * 0.85);
    vec3 ambient_spec = hemi * f0 * (1.0 - roughness * 0.70) * 0.75;

    // Subtle opposite fill bounce to preserve silhouette readability on shadowed faces.
    vec3 fill_dir = safe_normalize(
        vec3(-l_key.x, max(l_key.y * 0.35, 0.2), -l_key.z),
        vec3(-0.6, 0.3, -0.5)
    );
    float fill_ndotl = max(dot(n, fill_dir), 0.0);
    vec3 fill = albedo * (1.0 - metallic * 0.7) * vec3(0.14, 0.17, 0.22) * fill_ndotl;

    // Tone-map linear HDR lighting and encode as sRGB to match SrgbEncodedUnorm8 contract.
    vec3 linear_color = direct + ambient_diff + ambient_spec + fill;
    vec3 mapped = aces_filmic_tonemap(linear_color);
    out_color = vec4(linear_to_srgb(mapped), alpha);
}
