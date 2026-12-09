#version 450

layout(location = 0) in vec3 v_world_pos;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec4 v_color;
layout(location = 3) in vec2 v_uv;

layout(push_constant) uniform MeshPushConstants {
    mat4 view_proj;
    vec4 color;
    vec4 aabb_min_mode;
    vec4 aabb_max_param;
    vec4 eye_pos;
} pc;

layout(location = 0) out vec4 out_color;

vec3 safe_normalize(vec3 v, vec3 fallback) {
    float len = length(v);
    return (len > 1e-5) ? (v / len) : fallback;
}

void main() {
    int mode = int(pc.aabb_min_mode.w + 0.5);

    if (mode == 3 || mode == 6) {
        // 纯线框或 AABB 包围盒线框。
        out_color = pc.color;
        return;
    }

    if (mode == 4) {
        // 点云着色。
        out_color = v_color * pc.color;
        return;
    }

    if (mode == 5) {
        // 解析抗锯齿 3D 地面参考网格。
        vec2 coord = v_world_pos.xz;
        vec2 deriv = max(fwidth(coord), vec2(1e-4));
        vec2 grid1 = abs(fract(coord - 0.5) - 0.5) / deriv;
        float minor_line = 1.0 - min(min(grid1.x, grid1.y), 1.0);

        vec2 coord5 = coord * 0.2;
        vec2 deriv5 = max(fwidth(coord5), vec2(1e-4));
        vec2 grid5 = abs(fract(coord5 - 0.5) - 0.5) / deriv5;
        float major_line = 1.0 - min(min(grid5.x, grid5.y), 1.0);

        float axis_x = 1.0 - min(abs(coord.y) / deriv.y, 1.0);
        float axis_z = 1.0 - min(abs(coord.x) / deriv.x, 1.0);

        float extent = max(pc.aabb_max_param.w, 1.0);
        float fade = clamp(1.0 - length(coord) / extent, 0.0, 1.0);
        fade = fade * fade;

        vec3 col = mix(vec3(0.32, 0.35, 0.40), vec3(0.50, 0.54, 0.62), major_line);
        float alpha = max(minor_line * 0.30, major_line * 0.55);

        if (axis_x > 0.01) {
            col = mix(col, vec3(0.86, 0.28, 0.28), axis_x);
            alpha = max(alpha, axis_x * 0.85);
        }
        if (axis_z > 0.01) {
            col = mix(col, vec3(0.28, 0.52, 0.90), axis_z);
            alpha = max(alpha, axis_z * 0.85);
        }
        alpha *= fade;
        if (alpha <= 0.002) {
            discard;
        }
        out_color = vec4(col, alpha);
        return;
    }

    // 计算表面法线（模式 1 使用屏幕导数刻面法线，模式 0/2 使用插值法线）。
    vec3 n;
    if (mode == 1) {
        vec3 dx = dFdx(v_world_pos);
        vec3 dy = dFdy(v_world_pos);
        n = safe_normalize(cross(dx, dy), vec3(0.0, 1.0, 0.0));
    } else {
        n = safe_normalize(v_normal, vec3(0.0, 1.0, 0.0));
    }
    if (!gl_FrontFacing) {
        n = -n;
    }

    if (mode == 2) {
        // 法线可视化。
        out_color = vec4(n * 0.5 + 0.5, 1.0);
        return;
    }

    // 三点布光（主光 + 补光 + 轮廓光）与半球环境光。
    vec3 albedo = v_color.rgb * pc.color.rgb;
    float alpha = v_color.a * pc.color.a;

    vec3 l_key = normalize(vec3(0.55, 0.80, 0.45));
    vec3 l_fill = normalize(vec3(-0.70, 0.30, -0.35));
    vec3 l_rim = normalize(vec3(0.0, -0.45, -0.85));

    float diff_key = max(dot(n, l_key), 0.0);
    float diff_fill = max(dot(n, l_fill), 0.0);
    float diff_rim = max(dot(n, l_rim), 0.0);

    vec3 hemi = mix(vec3(0.16, 0.17, 0.20), vec3(0.28, 0.31, 0.36), n.y * 0.5 + 0.5);
    vec3 diffuse = hemi
        + vec3(1.00, 0.98, 0.94) * (0.85 * diff_key)
        + vec3(0.65, 0.78, 0.95) * (0.40 * diff_fill)
        + vec3(0.80, 0.85, 0.95) * (0.30 * diff_rim);

    vec3 view_dir = safe_normalize(pc.eye_pos.xyz - v_world_pos, vec3(0.0, 0.0, 1.0));
    vec3 half_vec = safe_normalize(l_key + view_dir, l_key);
    float spec = pow(max(dot(n, half_vec), 0.0), 32.0) * 0.18;

    out_color = vec4(albedo * diffuse + vec3(spec), alpha);
}
