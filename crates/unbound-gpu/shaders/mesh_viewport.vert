#version 450

layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec3 in_normal;
layout(location = 2) in vec4 in_color;
layout(location = 3) in vec2 in_uv;

layout(push_constant) uniform MeshPushConstants {
    mat4 view_proj;
    vec4 color;
    vec4 aabb_min_mode;
    vec4 aabb_max_param;
    vec4 eye_pos;
} pc;

layout(location = 0) out vec3 v_world_pos;
layout(location = 1) out vec3 v_normal;
layout(location = 2) out vec4 v_color;
layout(location = 3) out vec2 v_uv;

// 生成包围盒 12 条边（24 个顶点）的角点索引。
vec3 aabb_corner(uint idx, vec3 bmin, vec3 bmax) {
    uint edge = idx / 2u;
    uint end_bit = idx & 1u;
    uint c = 0u;
    if (edge == 0u) c = (end_bit == 0u) ? 0u : 1u;
    else if (edge == 1u) c = (end_bit == 0u) ? 2u : 3u;
    else if (edge == 2u) c = (end_bit == 0u) ? 4u : 5u;
    else if (edge == 3u) c = (end_bit == 0u) ? 6u : 7u;
    else if (edge == 4u) c = (end_bit == 0u) ? 0u : 2u;
    else if (edge == 5u) c = (end_bit == 0u) ? 1u : 3u;
    else if (edge == 6u) c = (end_bit == 0u) ? 4u : 6u;
    else if (edge == 7u) c = (end_bit == 0u) ? 5u : 7u;
    else if (edge == 8u) c = (end_bit == 0u) ? 0u : 4u;
    else if (edge == 9u) c = (end_bit == 0u) ? 1u : 5u;
    else if (edge == 10u) c = (end_bit == 0u) ? 2u : 6u;
    else c = (end_bit == 0u) ? 3u : 7u;

    return vec3(
        ((c & 1u) != 0u) ? bmax.x : bmin.x,
        ((c & 2u) != 0u) ? bmax.y : bmin.y,
        ((c & 4u) != 0u) ? bmax.z : bmin.z
    );
}

void main() {
    int mode = int(pc.aabb_min_mode.w + 0.5);
    vec3 world_pos = in_pos;
    vec3 normal = in_normal;
    vec4 color = in_color;
    vec2 uv = in_uv;

    if (mode == 5) {
        // 程序化地面参考网格四边形（Y = 0 平面，6 个顶点组成 2 个三角形）。
        float extent = max(pc.aabb_max_param.w, 1.0);
        const vec2 QUAD[6] = vec2[6](
            vec2(-1.0, -1.0),
            vec2( 1.0, -1.0),
            vec2( 1.0,  1.0),
            vec2(-1.0, -1.0),
            vec2( 1.0,  1.0),
            vec2(-1.0,  1.0)
        );
        vec2 q = QUAD[gl_VertexIndex % 6u] * extent;
        world_pos = vec3(q.x, 0.0, q.y);
        normal = vec3(0.0, 1.0, 0.0);
        color = vec4(1.0);
        uv = q;
    } else if (mode == 6) {
        // 程序化 AABB 包围盒 12 条边（24 个线段顶点）。
        world_pos = aabb_corner(uint(gl_VertexIndex) % 24u, pc.aabb_min_mode.xyz, pc.aabb_max_param.xyz);
        normal = vec3(0.0, 1.0, 0.0);
        color = pc.color;
        uv = vec2(0.0);
    }

    v_world_pos = world_pos;
    v_normal = normal;
    v_color = color;
    v_uv = uv;

    gl_Position = pc.view_proj * vec4(world_pos, 1.0);
    if (mode == 4) {
        gl_PointSize = 1.0;
    }
}
