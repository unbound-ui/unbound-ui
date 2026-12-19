#ifndef UNBOUND_COMMON_GLSL
#define UNBOUND_COMMON_GLSL

// ---------------------------------------------------------------------------
// GPU 侧共享声明。
//
// 以下结构体与 `unbound-gpu::data` 按字节严格镜像。未同步修改 Rust 侧前严禁
// 调整字段顺序：绑定基于物理设备地址（BDA），无反射机制可捕获布局不匹配。
//
//   Prim          64B  (align 64)
//   Transform     32B  (align 16)
//   ClipNode      80B  (align 16)
//   Payload       48B  (align 16)
//   PushConstants 72B
// ---------------------------------------------------------------------------

#extension GL_EXT_buffer_reference : require
#extension GL_EXT_shader_explicit_arithmetic_types_int64 : require
#extension GL_EXT_nonuniform_qualifier : require

#define CHUNK_SIZE 4096.0
#define TRANSFORM_ANIMATED_BIT 0x80000000u
#define TRANSFORM_INDEX_MASK   0x7FFFFFFFu
#define CLIP_NONE              0xFFFFFFFFu

// 图元类型，与 `PrimType` 一一对应。
#define PRIM_ROUNDED_RECT 0u
#define PRIM_IMAGE        1u
#define PRIM_GLYPH        2u
#define PRIM_GLYPH_COLOR  3u
#define PRIM_CURVE        4u
#define PRIM_STROKE       5u
#define PRIM_SHADOW       6u
#define PRIM_LINE            7u
#define PRIM_PROCEDURAL_GRID 8u
#define PRIM_TRIANGLE        9u
#define PRIM_ARC             10u
#define PRIM_CONCAVE_CORNER  11u

// 图元标志位，镜像 Rust 侧的 `PrimFlags`。它们位于 `type_flags` 的高 16 位，
// 使顶点和片元阶段无需第二套解包约定即可直接读取。
#define SUB_ELEMENT_MASK 0x7u
#define FLAG_DARK_BG      (1u << 3)
#define FLAG_MSDF         (1u << 4)
#define FLAG_ELLIPSIS     (1u << 5)
#define FLAG_SUBPIXEL     (1u << 6)
#define FLAG_OPAQUE_SURFACE (1u << 7)
// 第 8..10 位为 P3.2 图形标记；跳过 5 和 6 是因为这两位已被上方文本运行标记占用。
#define FLAG_GRADIENT_LINEAR (1u << 8)
#define FLAG_GRADIENT_RADIAL (1u << 9)
#define FLAG_INNER_SHADOW    (1u << 10)
#define FLAG_NO_AA              (1u << 11)
#define FLAG_DIRECT_RGBA_FILL   (1u << 12)
#define FLAG_DIRECT_RGBA_BORDER (1u << 13)
#define FLAG_CHECKERBOARD       (1u << 14)
#define FLAG_CORNER_EXEMPT      (1u << 15)
#define FLAG_GRADIENT_ANY       (FLAG_GRADIENT_LINEAR | FLAG_GRADIENT_RADIAL)
#define GRADIENT_FLAG_DIRECT_RGBA 1u
#define GRADIENT_FLAG_MIRRORED    (1u << 1)

// 图像载荷标志位（镜像 Rust `unbound_gpu::data`）：
//   bits 0..=2 : ImageChannelMask (0=Rgba, 1=Red, 2=Green, 3=Blue, 4=Alpha, 5=Luma)
//   bit  3     : IMAGE_FLAG_DISABLE_ALPHA
//   bits 4..=6 : ExternalTextureFilter (0=Bilinear, 1=Nearest, 2=Trilinear,
//                                       3=Bicubic, 4=Mitchell, 5=Lanczos2, 6=Lanczos3)
//   bit  7     : IMAGE_FLAG_HALO_UV
//   bit  8     : IMAGE_FLAG_ROTATE_CCW90
//   bits 9..=10: TextureAddressMode (0=ClampToEdge, 1=Repeat, 2=MirroredRepeat)
//   bit  11    : IMAGE_FLAG_LINEAR_INPUT (跳过 srgb_to_linear，直通线性 HDR / R32F 纹素)
//   bit  12    : IMAGE_FLAG_INSPECTOR_PARAMS (启用 p2/line_width/extra/pad0 检视器参数与显式 Mip)
//   bit  13    : IMAGE_FLAG_LINEAR_SOURCE (跳过 srgb_to_linear 软件解码)
//   bit  14    : IMAGE_FLAG_SUBRECT_TILE (启用单四边图集子区连续平铺，p2=tile_uv0、line_width/extra=tile_uv1)
#define IMAGE_CHANNEL_MASK            0x7u
#define IMAGE_FLAG_DISABLE_ALPHA      (1u << 3)
#define IMAGE_FILTER_SHIFT            4u
#define IMAGE_FILTER_MASK             0x7u
#define IMAGE_FLAG_HALO_UV            (1u << 7)
#define IMAGE_FLAG_ROTATE_CCW90       (1u << 8)
#define IMAGE_ADDRESS_MODE_SHIFT      9u
#define IMAGE_FLAG_LINEAR_SOURCE      (1u << 13)
#define IMAGE_ADDRESS_MODE_MASK       0x3u
#define IMAGE_ADDRESS_CLAMP_TO_EDGE   0u
#define IMAGE_ADDRESS_REPEAT          1u
#define IMAGE_ADDRESS_MIRRORED_REPEAT 2u
#define IMAGE_FLAG_LINEAR_INPUT       (1u << 11)
#define IMAGE_FLAG_INSPECTOR_PARAMS   (1u << 12)
#define IMAGE_FLAG_SUBRECT_TILE       (1u << 14)
#define IMAGE_FLAG_EXTENDED_INSPECTOR (1u << 15)
#define IMAGE_FLAG_COMPARE_DIFF       (1u << 16)

// 64B 双纹理视觉对比差值枚举与标志位（镜像 Rust `unbound_gpu::data` / `compare_diff`）。
#define COMPARE_MODE_WIPE         0u
#define COMPARE_MODE_BLEND        1u
#define COMPARE_MODE_BLINK        2u
#define COMPARE_MODE_CHECKERBOARD 3u
#define COMPARE_MODE_DIFF         4u

#define COMPARE_DIFF_OP_SIGNED    0u
#define COMPARE_DIFF_OP_ABS       1u
#define COMPARE_DIFF_OP_SQUARED   2u
#define COMPARE_DIFF_OP_REL_ABS   3u
#define COMPARE_DIFF_OP_TOLERANCE 4u

#define COMPARE_COLORMAP_GRAYSCALE       0u
#define COMPARE_COLORMAP_POS_NEG         1u
#define COMPARE_COLORMAP_TURBO           2u
#define COMPARE_COLORMAP_FALSE_COLOR_LOG 3u

#define COMPARE_FLAG_LINEAR_DIFF_SPACE    (1u << 0)
#define COMPARE_FLAG_SWAP_DIRECTION       (1u << 1)
#define COMPARE_FLAG_COLORBLIND_SAFE      (1u << 2)
#define COMPARE_FLAG_ALPHA_CHECKERBOARD   (1u << 3)
#define COMPARE_FLAG_VERTICAL_WIPE        (1u << 4)
#define COMPARE_FLAG_SECOND_LINEAR_SOURCE (1u << 5)
#define COMPARE_FLAG_PRIMARY_LINEAR_SOURCE (1u << 6)
#define COMPARE_FLAG_SCREEN_SPACE_WIPE    (1u << 7)

#define COMPARE_REL_EPSILON         1.0e-4
#define COMPARE_ALPHA_CHECKER_LIGHT 0.78
#define COMPARE_ALPHA_CHECKER_DARK  0.52
#define COMPARE_ALPHA_CHECKER_CELL_PX 8.0

// 64B 扩展检视参数枚举与标志位（镜像 Rust `unbound_gpu::data`）。
#define INSPECTOR_TONEMAP_LINEAR              0u
#define INSPECTOR_TONEMAP_ACES_FILMIC         1u
#define INSPECTOR_TONEMAP_AGX                 2u
#define INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL 3u
#define INSPECTOR_TONEMAP_REINHARD_EXTENDED   4u

#define INSPECTOR_CHANNEL_RGBA  0u
#define INSPECTOR_CHANNEL_RGB   1u
#define INSPECTOR_CHANNEL_RED   2u
#define INSPECTOR_CHANNEL_GREEN 3u
#define INSPECTOR_CHANNEL_BLUE  4u
#define INSPECTOR_CHANNEL_ALPHA 5u
#define INSPECTOR_CHANNEL_LUMA  6u

#define INSPECTOR_ALPHA_STRAIGHT      0u
#define INSPECTOR_ALPHA_PREMULTIPLIED 1u
#define INSPECTOR_ALPHA_OPAQUE        2u

#define INSPECTOR_NORMAL_NONE           0u
#define INSPECTOR_NORMAL_RG_RECONSTRUCT 1u
#define INSPECTOR_NORMAL_DXT5NM         2u

#define INSPECTOR_FLAG_SRGB_OUTPUT       (1u << 0)
#define INSPECTOR_FLAG_SOURCE_SRGB       (1u << 1)
#define INSPECTOR_FLAG_RANGE_ENABLED     (1u << 2)
#define INSPECTOR_FLAG_SNORM_REMAP       (1u << 3)
#define INSPECTOR_FLAG_FLIP_NORMAL_GREEN (1u << 4)
#define INSPECTOR_FLAG_DIAG_ENABLED      (1u << 5)
#define INSPECTOR_FLAG_DIAG_NAN          (1u << 6)
#define INSPECTOR_FLAG_DIAG_INF          (1u << 7)
#define INSPECTOR_FLAG_DIAG_NEGATIVE     (1u << 8)
#define INSPECTOR_FLAG_DIAG_OVEREXPOSED  (1u << 9)

#define IMAGE_FILTER_BILINEAR    0u
#define IMAGE_FILTER_NEAREST     1u
#define IMAGE_FILTER_TRILINEAR   2u
#define IMAGE_FILTER_BICUBIC     3u
#define IMAGE_FILTER_MITCHELL    4u
#define IMAGE_FILTER_LANCZOS2    5u
#define IMAGE_FILTER_LANCZOS3    6u

// `SubElement::InnerShadow`，位于标志字的低 3 位。
#define SUB_INNER_SHADOW 3u

// 主题 LUT 槽位 0 恒为全透明，使“无颜色”零开销。
#define TOKEN_NONE 0u

// 主题 LUT 槽位 1 存放阴影颜色。阴影属于主题级概念（所有图元共享），
// 因此存放在固定槽位而非逐图元字段中；该槽位索引是引擎与 LUT 填充方之间的契约。
#define SHADOW_TOKEN 1u

struct Prim {
    ivec2 chunk_id;          //  0
    vec2  local_pos;         //  8
    vec2  size;              // 16
    uvec2 radii_packed;      // 24 (4 × f16)
    uint  border_and_shadow; // 32（低半字 u16 边框 | 高半字 u16 阴影）
    uint  transform_idx;     // 36
    uint  clip_idx;          // 40
    uint  fill;              // 44
    uint  border_or_tex;     // 48
    uint  type_flags;        // 52
    uint  z_opacity;         // 56
    uint  extra_payload_idx; // 60
};

struct Transform {
    vec4  linear;      // 2×2 列主序
    vec2  translation;
    float scale_hint;
    uint  flags;
};

// 先放三个 `vec4` 再放 `uvec2` 与 `corner_n`，确保 std430 与 Rust `repr(C)` 镜像
// （`GpuClipNode`，80B）按字节严格一致；`data.rs` 中通过单元测试锁定了全部偏移量与成员顺序。
struct ClipNode {
    vec4  aabb;      // chunk 局部坐标 (min_x, min_y, max_x, max_y)
    vec4  rounded0;  // (center_x, center_y, half_w, half_h)
    vec4  rounded1;
    uvec2 radii0;    // 4 × f16
    uvec2 radii1;
    vec2  corner_n;  // 槽位 0 与槽位 1 的超椭圆指数（默认 2.0）
    uvec2 _pad;      // 16 字节对齐填充
};

struct Payload {
    vec2  p0;
    vec2  p1;
    vec2  p2;
    float line_width;
    uint  extra;
    uint  flags;
    uint  pad0;
    uint  pad1;
    uint  pad2;
};

layout(buffer_reference, std430, buffer_reference_align = 64) buffer PrimBuf {
    Prim p[];
};
layout(buffer_reference, std430, buffer_reference_align = 16) buffer TransformBuf {
    Transform t[];
};
layout(buffer_reference, std430, buffer_reference_align = 16) buffer ClipBuf {
    ClipNode c[];
};
layout(buffer_reference, std430, buffer_reference_align = 16) buffer PayloadBuf {
    Payload p[];
};
// 主题 LUT：每个令牌占一个 RGBA16F 条目，以两个 uvec2 半部存储。
layout(buffer_reference, std430, buffer_reference_align = 8) buffer LutBuf {
    uvec2 e[];
};

// 64B 扩展检视参数块（与 Rust `GpuInspectorParams` 严格同布局）。
struct InspectorParams {
    uint  tone_map_op;            //  0
    uint  channel_mode;           //  4
    uint  alpha_mode;             //  8
    uint  normal_mode;            // 12
    float exposure_ev;            // 16
    float gamma;                  // 20
    float reinhard_white_point;   // 24
    float mip_level;              // 28
    float range_min;              // 32
    float range_max;              // 36
    float overexposure_threshold; // 40
    uint  flags;                  // 44
    uvec4 reserved;               // 48..64
};

layout(buffer_reference, std430, buffer_reference_align = 16) readonly buffer InspectorParamsBuf {
    InspectorParams items[];
};

// 64B 双纹理视觉对比差值参数块（与 Rust `GpuCompareDiffParams` 严格同布局）。
struct CompareDiffParams {
    uint  second_texture_slot; //  0
    uint  mode;                //  4
    uint  diff_op;             //  8
    uint  color_map;           // 12
    vec2  second_uv0;          // 16
    vec2  second_uv1;          // 24
    vec2  align_offset_uv;     // 32
    float gain;                // 40
    float split_or_alpha;      // 44
    float threshold;           // 48
    float checker_size;        // 52
    uint  channel_mode;        // 56
    uint  flags;               // 60
};

layout(buffer_reference, std430, buffer_reference_align = 16) readonly buffer CompareDiffParamsBuf {
    CompareDiffParams items[];
};

// 帧内所有管线共用的 Push Constant 块。
//
// 前 72 字节为标准的 `FramePushConstants`；尾部为计算阶段暂存字段
// （位索引、计数、辅助缓冲区地址）。图形管线推送全部 128 字节并将尾部清零，
// 从而使单个 `VkPipelineLayout` 可同时服务于 uber 着色器和所有计算阶段。
layout(push_constant) uniform PC {
    uint64_t primitives_bda;   //   0
    uint64_t transforms_bda;   //   8
    uint64_t clips_bda;        //  16
    uint64_t theme_lut_bda;    //  24
    uint64_t payloads_bda;     //  32
    ivec2    camera_chunk;     //  40
    vec2     camera_local;     //  48
    vec2     viewport_size;    //  56
    float    camera_zoom;      //  64
    float    dpi_scale;        //  68
    uint     prim_count;       //  72
    uint     digit;            //  76
    uint     block_count;      //  80
    uint     aux;              //  84
    uint64_t scratch_bda;      //  88
    uint64_t scratch_bda2;     //  96
    uint64_t scratch_bda3;     // 104
    uint64_t scratch_bda4;     // 112
    uint64_t scratch_bda5;     // 120
} pc;

// `prim_count` 等字段仅对计算阶段有意义；图形阶段在此处接收零值。

// ---------------------------------------------------------------------------
// 解包辅助函数
// ---------------------------------------------------------------------------

vec4 unpack_radii(uvec2 packed) {
    return vec4(unpackHalf2x16(packed.x), unpackHalf2x16(packed.y));
}

// `border_and_shadow` 将边框宽度打包在低半字、阴影模糊半径打包在高半字，
// 与 Rust 结构体布局一致（偏移 32 为 `border_width: u16`，偏移 34 为 `shadow_blur: u16`）。
//
// `unpackHalf2x16` 在 `.x` 中返回最低 16 位、在 `.y` 中返回最高 16 位
// （符合 GLSL 4.x / SPIR-V `GLSL.std.450` UnpackHalf2x16 规范），两者直接对应。
float unpack_border(uint v) {
    return unpackHalf2x16(v).x;
}

float unpack_shadow(uint v) {
    return unpackHalf2x16(v).y;
}

float unpack_opacity(uint z_opacity) {
    return float(z_opacity & 0xFFFFu) / 65535.0;
}

// 从 `type_flags` bits 8..=9 解包 2-bit 混合模式（与 Rust `BlendMode` 严格镜像）。
uint unpack_blend_mode(uint type_flags) {
    return (type_flags >> 8) & 0x03u;
}

// 将 6-bit 超椭圆圆角码值解码为指数 `n`（与 Rust `unbound_math::corner::decode_corner_n_u6` 严格一致）。
float decode_corner_n_u6(uint code) {
    uint c = code & 0x3Fu;
    if (c == 0u) {
        return 2.0;
    }
    if (c == 1u) {
        return 1.0;
    }
    if (c == 2u) {
        return 3.0;
    }
    if (c == 3u) {
        return 4.5;
    }
    return clamp(exp2(float(c - 4u) / 59.0 * 3.32192809), 1.0, 10.0);
}

// 从 `type_flags` bits 10..=15 解包超椭圆指数 `n`。
float unpack_corner_n(uint type_flags) {
    return decode_corner_n_u6((type_flags >> 10) & 0x3Fu);
}

// 双主题 LUT 查询：当 `use_opaque` 为真且 `pc.scratch_bda2` 非零时读取不透明副 LUT，
// 否则回退主 `pc.theme_lut_bda`（不透明窗口与非预乘平台 `scratch_bda2 == 0` 零开销回退）。
vec4 theme_color_for(uint token, bool use_opaque) {
    uint64_t bda = (use_opaque && pc.scratch_bda2 != uint64_t(0))
        ? pc.scratch_bda2
        : pc.theme_lut_bda;
    LutBuf lut = LutBuf(bda);
    uvec2 e = lut.e[token];
    return vec4(unpackHalf2x16(e.x), unpackHalf2x16(e.y));
}

vec4 theme_color(uint token) {
    return theme_color_for(token, false);
}

// 将小端打包的 sRGB RGBA8 解码为线性 RGBA。
vec4 unpack_srgb_rgba8(uint packed) {
    vec4 c = unpackUnorm4x8(packed);
    vec3 lo = c.rgb / 12.92;
    vec3 hi = pow((c.rgb + 0.055) / 1.055, vec3(2.4));
    return vec4(mix(lo, hi, step(vec3(0.04045), c.rgb)), c.a);
}

// 统一解析颜色字：支持直接 RGBA8 或双主题 LUT 令牌。
vec4 resolve_color_for(uint token_or_rgba, bool is_direct, bool use_opaque) {
    return is_direct ? unpack_srgb_rgba8(token_or_rgba) : theme_color_for(token_or_rgba, use_opaque);
}

vec4 resolve_color(uint token_or_rgba, bool is_direct) {
    return resolve_color_for(token_or_rgba, is_direct, false);
}

// 渐变色标：默认从 `Payload::p2.x` 读取双 16 位主题令牌；若置位 `GRADIENT_FLAG_DIRECT_RGBA`
// 则从 `Payload::extra` 与 `Payload::pad0` 读取直接 sRGB RGBA8 双色。
// 在线性预乘 Alpha 空间混合并在 `a > 1e-6` 时解预乘返回 straight RGBA，
// 避免两端透明度悬殊时在混合管线中出现亮暗倒挂与双白峰污染。
vec4 gradient_color_for(Payload pl, float t, bool use_opaque) {
    vec4 c0;
    vec4 c1;
    if ((pl.flags & GRADIENT_FLAG_DIRECT_RGBA) != 0u) {
        c0 = unpack_srgb_rgba8(pl.extra);
        c1 = unpack_srgb_rgba8(pl.pad0);
    } else {
        uint packed = floatBitsToUint(pl.p2.x);
        c0 = theme_color_for(packed & 0xFFFFu, use_opaque);
        c1 = theme_color_for(packed >> 16, use_opaque);
    }
    float u = clamp(t, 0.0, 1.0);
    vec4 p0 = vec4(c0.rgb * c0.a, c0.a);
    vec4 p1 = vec4(c1.rgb * c1.a, c1.a);
    vec4 pm = mix(p0, p1, u);
    return vec4(pm.a > 1e-6 ? (pm.rgb / pm.a) : vec3(0.0), pm.a);
}

vec4 gradient_color(Payload pl, float t) {
    return gradient_color_for(pl, t, false);
}

// 零均值、幅值为 1 LSB 的有序抖动噪声。在线性交换链上，若无此抖动，长渐变会出现马赫带。
float gradient_dither(vec2 frag_coord) {
    float n = fract(sin(dot(frag_coord, vec2(12.9898, 78.233))) * 43758.5453);
    return (n - 0.5) * (1.0 / 255.0);
}

// ---------------------------------------------------------------------------
// 空间转换。`scale` 将画布缩放与 DPI 合并，因为两者均为均匀正缩放：
// (cam_zoom * dpi) 即画布所需的每单位像素因子，且 UI 图元的 cam_zoom == 1。
// ---------------------------------------------------------------------------

vec2 rel_to_screen(vec2 rel, float scale, vec2 half_vp) {
    return rel * scale + half_vp;
}

vec2 screen_to_rel(vec2 screen, float scale, vec2 half_vp) {
    return (screen - half_vp) / scale;
}

mat2 inverse2x2(mat2 m) {
    float det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    // 奇异矩阵不可求逆；回退为单位矩阵，使图元仍能光栅化（仅不旋转）而不至于消失。
    if (abs(det) < 1e-12) {
        return mat2(1.0);
    }
    float inv = 1.0 / det;
    return mat2(m[1][1] * inv, -m[0][1] * inv, -m[1][0] * inv, m[0][0] * inv);
}

// ---------------------------------------------------------------------------
// 有向距离场（SDF）
// ---------------------------------------------------------------------------

// 具有四个独立圆角半径的圆角矩形 SDF，位于以矩形中心为原点的局部空间。
float sd_rounded_box(vec2 p, vec2 half_size, vec4 radii) {
    // 选取 `p` 所在象限对应的圆角半径。
    float r = (p.x > 0.0)
        ? ((p.y > 0.0) ? radii.z : radii.y)   // 右下 / 右上
        : ((p.y > 0.0) ? radii.w : radii.x);  // 左下 / 左上
    // 钳制半径，防止对角圆角重叠导致 SDF 内外翻转。
    r = min(r, min(half_size.x, half_size.y));
    vec2 q = abs(p) - half_size + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

// 具有四个独立圆角半径与超椭圆指数 `n` 的圆角矩形 SDF，与 Rust `unbound_math::sd_superellipse_box` 严格一致。
float sd_superellipse_box(vec2 p, vec2 half_size, vec4 radii, float n) {
    // 选取 `p` 所在象限对应的圆角半径。
    float r = (p.x > 0.0)
        ? ((p.y > 0.0) ? radii.z : radii.y)   // 右下 / 右上
        : ((p.y > 0.0) ? radii.w : radii.x);  // 左下 / 左上
    // 钳制半径，防止对角圆角重叠导致 SDF 内外翻转。
    r = clamp(r, 0.0, max(min(half_size.x, half_size.y), 0.0));
    vec2 q = abs(p) - half_size + vec2(r);
    // 退化为直角或标准 L2 圆弧（n == 2）时走零开销 `length()` 快速路径。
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
        // `t` 最大分量为 1，按 `m` 归一化后求幂可避免大 `n` 下溢出。
        float sum_t = pow(max(t.x, 0.0), nc) + pow(max(t.y, 0.0), nc);
        float norm_t = pow(max(sum_t, 1e-12), 1.0 / nc);
        float l = m * norm_t;
        // 解析梯度模长归一化：`nc == 1.0`（Bevel）时梯度恒为 `(1, 1)`，避免 `pow(0, 0)` 未定义行为。
        vec2 grad = (nc <= 1.0001)
            ? vec2(1.0)
            : pow(max(t / max(norm_t, 1e-6), vec2(1e-6)), vec2(nc - 1.0));
        float g = length(grad);
        return r * (l - 1.0) / max(g, 1e-4);
    }
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

float coverage_from_sd(float sd, float aa_width) {
    // 内部为 1、外部为 0，过渡带为 1 像素宽的线性斜坡。`aa_width` 为 SDF
    // 沿屏幕空间的导数，因此无论缩放比例如何，边缘抗锯齿宽度恒为 1 像素。
    return clamp(0.5 - sd / max(aa_width, 1e-6), 0.0, 1.0);
}

// Abramowitz & Stegun 7.1.26 近似——最大误差 1.5e-7，无需纹理查表，无分支。
float erf_approx(float x) {
    float s = sign(x);
    float a = abs(x);
    float t = 1.0 / (1.0 + 0.3275911 * a);
    float y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t
                      - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
    return s * y;
}

// 解析高斯模糊矩形覆盖率：半平面与高斯核的卷积即为 erf，距离超过约 3σ 时误差 < 0.3%。
float box_shadow_alpha(float sd, float sigma) {
    if (sigma <= 0.0) {
        return sd < 0.0 ? 1.0 : 0.0;
    }
    return 0.5 - 0.5 * erf_approx(sd / (sigma * 1.41421356));
}

// ---------------------------------------------------------------------------
// 二次 Bézier 曲线：数值稳定的最近点距离（Cardano 求根法）。
// `p0`、`p1`、`p2` 为控制多边形顶点；函数返回 `p` 到曲线本身的距离，而非到控制多边形的距离。
// ---------------------------------------------------------------------------

float dot2(vec2 v) {
    return dot(v, v);
}

/// 点 `p` 到线段 `a..b` 的距离。
float sd_segment(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-12), 0.0, 1.0);
    return length(pa - ba * h);
}

float sd_quadratic_bezier(vec2 pos, vec2 p0, vec2 p1, vec2 p2) {
    vec2 a = p1 - p0;
    vec2 b = p0 - 2.0 * p1 + p2;
    vec2 c = a * 2.0;
    vec2 d = p0 - pos;

    // 当控制多边形共线（即实际退化为直线的“曲线”）时，`b` 趋近于零，下方 Cardano 求解
    // 会除以被钳制在 1e-12 的 `|b|²`。这会导致根爆炸至 ±1e12 并被钳制到 `t = 1`，
    // 距离退化为到端点的距离——整条描边消失，只剩一个点。直描边（如窗口关闭图标、平直带）
    // 会走此路径，因此回退到精确线段距离。
    if (dot(b, b) < 1e-8) {
        return sd_segment(pos, p0, p2);
    }

    float kk = 1.0 / max(dot(b, b), 1e-12);
    float kx = kk * dot(a, b);
    float ky = kk * (2.0 * dot(a, a) + dot(d, b)) / 3.0;
    float kz = kk * dot(d, a);

    float res;
    float p = ky - kx * kx;
    float p3 = p * p * p;
    float q = kx * (2.0 * kx * kx - 3.0 * ky) + kz;
    float h = q * q + 4.0 * p3;

    if (h >= 0.0) {
        // 单个实根。
        h = sqrt(h);
        vec2 x = (vec2(h, -h) - q) * 0.5;
        vec2 uv = sign(x) * pow(abs(x), vec2(1.0 / 3.0));
        float t = clamp(uv.x + uv.y - kx, 0.0, 1.0);
        res = dot2(d + (c + b * t) * t);
    } else {
        // 三个实根：采用三角函数形式以保持数值稳定。
        float z = sqrt(-p);
        float v = acos(clamp(q / (p * z * 2.0), -1.0, 1.0)) / 3.0;
        float m = cos(v);
        float n = sin(v) * 1.732050808;
        vec3 t = clamp(vec3(m + m, -n - m, n - m) * z - kx, 0.0, 1.0);
        res = min(
            dot2(d + (c + b * t.x) * t.x),
            min(dot2(d + (c + b * t.y) * t.y), dot2(d + (c + b * t.z) * t.z)));
    }
    return sqrt(res);
}

// 解析圆弧有向距离（到圆弧中心线的无符号距离，带圆头端帽）。
float sd_arc(vec2 pos, vec2 center, float radius, float mid_angle, float half_aperture) {
    vec2 p = pos - center;
    if (half_aperture >= 3.1414) {
        return abs(length(p) - radius);
    }
    float c = cos(mid_angle);
    float s = sin(mid_angle);
    vec2 q = vec2(abs(-p.x * s + p.y * c), p.x * c + p.y * s);
    vec2 sc = vec2(sin(half_aperture), cos(half_aperture));
    return (sc.y * q.x > sc.x * q.y)
        ? length(q - sc * radius)
        : abs(length(q) - radius);
}

// sRGB 编码的 8 位纹素 → 线性光。
//
// 主题令牌在 LUT 中已是线性值，而图集里的位图（PNG/JPEG 解码结果）仍是 sRGB 编码；
// 若直接在线性空间参与混合，深色图片会被整体提亮一档（发灰、发白）。
vec3 srgb_to_linear(vec3 c) {
    vec3 lo = c / 12.92;
    vec3 hi = pow((c + 0.055) / 1.055, vec3(2.4));
    return mix(lo, hi, step(vec3(0.04045), c));
}

// 线性光 → 标准 IEC 61966-2-1 sRGB（自动钳制至 [0, 1]）。
vec3 linear_to_srgb(vec3 c) {
    vec3 x = clamp(c, vec3(0.0), vec3(1.0));
    vec3 lo = x * 12.92;
    vec3 hi = 1.055 * pow(x, vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), x));
}

// ---------------------------------------------------------------------------
// 爆炸视图 3D 参数块与紧凑层级侧表（与 Rust `unbound_gpu::exploded` 严格同布局）。
// ---------------------------------------------------------------------------
#define EXPLODED_FLAG_HIDE_SHADOWS   (1u << 0)
#define EXPLODED_FLAG_BACK_FACE_VIEW (1u << 1)
#define EXPLODED_NODE_FLAG_HIDDEN    (1u << 0)

struct ExplodedViewParams {
    mat4     view_proj;          //   0..64  (align 16, Reverse-Z)
    vec3     cam_pos;            //  64..76  (align 16)
    float    z_spacing;          //  76..80
    float    dist_quant_scale;   //  80..84
    uint     flags;              //  84..88
    uint     visible_layer_min;  //  88..92
    uint     visible_layer_max;  //  92..96
    uint64_t layer_table_bda;    //  96..104 (align 8)
    uint     layer_table_len;    // 104..108
    uint     prim_base_index;    // 108..112
    uvec4    _reserved;          // 112..128
};

layout(buffer_reference, std430, buffer_reference_align = 16) readonly buffer ExplodedViewParamsBuf {
    ExplodedViewParams params;
};

layout(buffer_reference, std430, buffer_reference_align = 4) readonly buffer ExplodedLayerBuf {
    uint layers[];
};

#endif // UNBOUND_COMMON_GLSL
