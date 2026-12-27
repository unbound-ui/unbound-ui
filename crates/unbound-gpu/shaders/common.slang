// ---------------------------------------------------------------------------
// GPU 侧 Slang 共享模块（与 `unbound-gpu::data` 按字节严格镜像）。
//
// 未同步修改 Rust 侧前严禁调整字段顺序：绑定基于物理设备地址（BDA），
// 无反射机制可捕获布局不匹配。
//
//   Prim               64B  (align 64)
//   Transform          32B  (align 16)
//   ClipNode           80B  (align 16)
//   Payload            48B  (align 16)
//   InspectorParams    64B  (align 16)
//   CompareDiffParams  64B  (align 16)
//   ExplodedViewParams 128B (align 16)
//   PC (PushConstants) 128B
// ---------------------------------------------------------------------------

module common;

public static const float CHUNK_SIZE = 4096.0;
public static const uint TRANSFORM_ANIMATED_BIT = 0x80000000u;
public static const uint TRANSFORM_INDEX_MASK   = 0x7FFFFFFFu;
public static const uint CLIP_NONE              = 0xFFFFFFFFu;
public static const uint CLIP_FLAG_CORNER_EXEMPT = (1u << 0);
public static const uint CLIP_FLAG_SPATIAL_CLIP  = (1u << 1);

public static const uint SPATIAL_CLIP_MODE_NONE         = 0u;
public static const uint SPATIAL_CLIP_MODE_LINEAR_BAND  = 1u;
public static const uint SPATIAL_CLIP_MODE_RADIAL_WEDGE = 2u;

public static const uint SPATIAL_CLIP_FLAG_LOWER_OPEN      = (1u << 0);
public static const uint SPATIAL_CLIP_FLAG_UPPER_OPEN      = (1u << 1);
public static const uint SPATIAL_CLIP_FLAG_ANTI_ALIAS      = (1u << 2);
public static const uint SPATIAL_CLIP_FLAG_NORMALIZED_RECT = (1u << 3);

// 图元类型，与 Rust `PrimType` 一一对应。
public static const uint PRIM_ROUNDED_RECT    = 0u;
public static const uint PRIM_IMAGE           = 1u;
public static const uint PRIM_GLYPH           = 2u;
public static const uint PRIM_GLYPH_COLOR     = 3u;
public static const uint PRIM_CURVE           = 4u;
public static const uint PRIM_STROKE          = 5u;
public static const uint PRIM_SHADOW          = 6u;
public static const uint PRIM_LINE            = 7u;
public static const uint PRIM_PROCEDURAL_GRID = 8u;
public static const uint PRIM_TRIANGLE        = 9u;
public static const uint PRIM_ARC             = 10u;
public static const uint PRIM_CONCAVE_CORNER  = 11u;

// 图元标志位，镜像 Rust 侧的 `PrimFlags`（位于 `type_flags` 高 16 位）。
public static const uint SUB_ELEMENT_MASK        = 0x7u;
public static const uint FLAG_DARK_BG            = (1u << 3);
public static const uint FLAG_MSDF               = (1u << 4);
public static const uint FLAG_ELLIPSIS           = (1u << 5);
public static const uint FLAG_SUBPIXEL           = (1u << 6);
public static const uint FLAG_OPAQUE_SURFACE     = (1u << 7);
public static const uint FLAG_GRADIENT_LINEAR    = (1u << 8);
public static const uint FLAG_GRADIENT_RADIAL    = (1u << 9);
public static const uint FLAG_INNER_SHADOW       = (1u << 10);
public static const uint FLAG_NO_AA              = (1u << 11);
public static const uint FLAG_DIRECT_RGBA_FILL   = (1u << 12);
public static const uint FLAG_DIRECT_RGBA_BORDER = (1u << 13);
public static const uint FLAG_CHECKERBOARD       = (1u << 14);
public static const uint FLAG_CORNER_EXEMPT      = (1u << 15);
public static const uint FLAG_GRADIENT_ANY       = (FLAG_GRADIENT_LINEAR | FLAG_GRADIENT_RADIAL);
public static const uint GRADIENT_FLAG_DIRECT_RGBA = 1u;
public static const uint GRADIENT_FLAG_MIRRORED    = (1u << 1);

// 图像载荷标志位（镜像 Rust `unbound_gpu::data`）。
public static const uint IMAGE_CHANNEL_MASK            = 0x7u;
public static const uint IMAGE_FLAG_DISABLE_ALPHA      = (1u << 3);
public static const uint IMAGE_FILTER_SHIFT            = 4u;
public static const uint IMAGE_FILTER_MASK             = 0x7u;
public static const uint IMAGE_FLAG_HALO_UV            = (1u << 7);
public static const uint IMAGE_FLAG_ROTATE_CCW90       = (1u << 8);
public static const uint IMAGE_ADDRESS_MODE_SHIFT      = 9u;
public static const uint IMAGE_ADDRESS_MODE_MASK       = 0x3u;
public static const uint IMAGE_ADDRESS_CLAMP_TO_EDGE   = 0u;
public static const uint IMAGE_ADDRESS_REPEAT          = 1u;
public static const uint IMAGE_ADDRESS_MIRRORED_REPEAT = 2u;
public static const uint IMAGE_FLAG_LINEAR_INPUT       = (1u << 11);
public static const uint IMAGE_FLAG_INSPECTOR_PARAMS   = (1u << 12);
public static const uint IMAGE_FLAG_LINEAR_SOURCE      = (1u << 13);
public static const uint IMAGE_FLAG_SUBRECT_TILE       = (1u << 14);
public static const uint IMAGE_FLAG_EXTENDED_INSPECTOR = (1u << 15);
public static const uint IMAGE_FLAG_COMPARE_DIFF       = (1u << 16);
public static const uint IMAGE_FLAG_TRANSPARENT_BORDER = (1u << 17);

// 64B 双纹理视觉对比差值枚举与标志位（镜像 Rust `unbound_gpu::data` / `compare_diff`）。
public static const uint COMPARE_MODE_WIPE         = 0u;
public static const uint COMPARE_MODE_BLEND        = 1u;
public static const uint COMPARE_MODE_BLINK        = 2u;
public static const uint COMPARE_MODE_CHECKERBOARD = 3u;
public static const uint COMPARE_MODE_DIFF         = 4u;

public static const uint COMPARE_DIFF_OP_SIGNED    = 0u;
public static const uint COMPARE_DIFF_OP_ABS       = 1u;
public static const uint COMPARE_DIFF_OP_SQUARED   = 2u;
public static const uint COMPARE_DIFF_OP_REL_ABS   = 3u;
public static const uint COMPARE_DIFF_OP_TOLERANCE = 4u;

public static const uint COMPARE_COLORMAP_GRAYSCALE       = 0u;
public static const uint COMPARE_COLORMAP_POS_NEG         = 1u;
public static const uint COMPARE_COLORMAP_TURBO           = 2u;
public static const uint COMPARE_COLORMAP_FALSE_COLOR_LOG = 3u;

public static const uint COMPARE_FLAG_LINEAR_DIFF_SPACE     = (1u << 0);
public static const uint COMPARE_FLAG_SWAP_DIRECTION        = (1u << 1);
public static const uint COMPARE_FLAG_COLORBLIND_SAFE       = (1u << 2);
public static const uint COMPARE_FLAG_ALPHA_CHECKERBOARD    = (1u << 3);
public static const uint COMPARE_FLAG_VERTICAL_WIPE         = (1u << 4);
public static const uint COMPARE_FLAG_SECOND_LINEAR_SOURCE  = (1u << 5);
public static const uint COMPARE_FLAG_PRIMARY_LINEAR_SOURCE = (1u << 6);
public static const uint COMPARE_FLAG_SCREEN_SPACE_WIPE     = (1u << 7);
public static const uint COMPARE_FLAG_WIPE_CLIP_RECT        = (1u << 8);

public static const float COMPARE_REL_EPSILON         = 1.0e-4;
public static const float COMPARE_ALPHA_CHECKER_LIGHT = 0.78;
public static const float COMPARE_ALPHA_CHECKER_DARK  = 0.52;
public static const float COMPARE_ALPHA_CHECKER_CELL_PX = 8.0;

// 64B 扩展检视参数枚举与标志位（镜像 Rust `unbound_gpu::data`）。
public static const uint INSPECTOR_TONEMAP_LINEAR              = 0u;
public static const uint INSPECTOR_TONEMAP_ACES_FILMIC         = 1u;
public static const uint INSPECTOR_TONEMAP_AGX                 = 2u;
public static const uint INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL = 3u;
public static const uint INSPECTOR_TONEMAP_REINHARD_EXTENDED   = 4u;

public static const uint INSPECTOR_CHANNEL_RGBA  = 0u;
public static const uint INSPECTOR_CHANNEL_RGB   = 1u;
public static const uint INSPECTOR_CHANNEL_RED   = 2u;
public static const uint INSPECTOR_CHANNEL_GREEN = 3u;
public static const uint INSPECTOR_CHANNEL_BLUE  = 4u;
public static const uint INSPECTOR_CHANNEL_ALPHA = 5u;
public static const uint INSPECTOR_CHANNEL_LUMA  = 6u;

public static const uint INSPECTOR_ALPHA_STRAIGHT      = 0u;
public static const uint INSPECTOR_ALPHA_PREMULTIPLIED = 1u;
public static const uint INSPECTOR_ALPHA_OPAQUE        = 2u;

public static const uint INSPECTOR_NORMAL_NONE           = 0u;
public static const uint INSPECTOR_NORMAL_RG_RECONSTRUCT = 1u;
public static const uint INSPECTOR_NORMAL_DXT5NM         = 2u;

public static const uint INSPECTOR_FLAG_SRGB_OUTPUT       = (1u << 0);
public static const uint INSPECTOR_FLAG_SOURCE_SRGB       = (1u << 1);
public static const uint INSPECTOR_FLAG_RANGE_ENABLED     = (1u << 2);
public static const uint INSPECTOR_FLAG_SNORM_REMAP       = (1u << 3);
public static const uint INSPECTOR_FLAG_FLIP_NORMAL_GREEN = (1u << 4);
public static const uint INSPECTOR_FLAG_DIAG_ENABLED      = (1u << 5);
public static const uint INSPECTOR_FLAG_DIAG_NAN          = (1u << 6);
public static const uint INSPECTOR_FLAG_DIAG_INF          = (1u << 7);
public static const uint INSPECTOR_FLAG_DIAG_NEGATIVE     = (1u << 8);
public static const uint INSPECTOR_FLAG_DIAG_OVEREXPOSED  = (1u << 9);

public static const uint IMAGE_FILTER_BILINEAR  = 0u;
public static const uint IMAGE_FILTER_NEAREST   = 1u;
public static const uint IMAGE_FILTER_TRILINEAR = 2u;
public static const uint IMAGE_FILTER_BICUBIC   = 3u;
public static const uint IMAGE_FILTER_MITCHELL  = 4u;
public static const uint IMAGE_FILTER_LANCZOS2  = 5u;
public static const uint IMAGE_FILTER_LANCZOS3  = 6u;

// `SubElement::InnerShadow`，位于标志字的低 3 位。
public static const uint SUB_INNER_SHADOW = 3u;

// 主题 LUT 槽位 0 恒为全透明，槽位 1 存放阴影颜色。
public static const uint TOKEN_NONE   = 0u;
public static const uint SHADOW_TOKEN = 1u;

// 爆炸视图 3D 标志位。
public static const uint EXPLODED_FLAG_HIDE_SHADOWS   = (1u << 0);
public static const uint EXPLODED_FLAG_BACK_FACE_VIEW = (1u << 1);
public static const uint EXPLODED_NODE_FLAG_HIDDEN    = (1u << 0);

// ---------------------------------------------------------------------------
// 核心数据结构（按字节镜像 Rust `unbound-gpu::data`）
// ---------------------------------------------------------------------------

// 64B 图元描述结构。
public struct Prim {
    public int2   chunk_id;          //  0
    public float2 local_pos;         //  8
    public float2 size;              // 16
    public uint2  radii_packed;      // 24 (4 × f16)
    public uint   border_and_shadow; // 32（低半字 u16 边框 | 高半字 u16 阴影）
    public uint   transform_idx;     // 36
    public uint   clip_idx;          // 40
    public uint   fill;              // 44
    public uint   border_or_tex;     // 48
    public uint   type_flags;        // 52
    public uint   z_opacity;         // 56
    public uint   extra_payload_idx; // 60
};

// 32B 二维仿射变换结构。
public struct Transform {
    public float4 linear;      // 2×2 列主序：(col0.x, col0.y, col1.x, col1.y)
    public float2 translation;
    public float  scale_hint;
    public uint   flags;
};

// 80B 裁剪节点结构（与 Rust `GpuClipNode` 严格同布局）。
public struct ClipNode {
    public float4 aabb;      // chunk 局部坐标 (min_x, min_y, max_x, max_y)
    public float4 rounded0;  // (center_x, center_y, half_w, half_h)
    public float4 rounded1;
    public uint2  radii0;    // 4 × f16
    public uint2  radii1;
    public float2 corner_n;  // 槽位 0 与槽位 1 的超椭圆指数（默认 2.0）
    public uint2  _pad;      // 16 字节对齐填充
};

// 48B 扩展载荷结构。
public struct Payload {
    public float2 p0;
    public float2 p1;
    public float2 p2;
    public float  line_width;
    public uint   extra;
    public uint   flags;
    public uint   pad0;
    public uint   pad1;
    public uint   pad2;
};

// 64B 扩展检视参数块（与 Rust `GpuInspectorParams` 严格同布局）。
public struct InspectorParams {
    public uint  tone_map_op;            //  0
    public uint  channel_mode;           //  4
    public uint  alpha_mode;             //  8
    public uint  normal_mode;            // 12
    public float exposure_ev;            // 16
    public float gamma;                  // 20
    public float reinhard_white_point;   // 24
    public float mip_level;              // 28
    public float range_min;              // 32
    public float range_max;              // 36
    public float overexposure_threshold; // 40
    public uint  flags;                  // 44
    public uint4 reserved;               // 48..64
};

// 64B 双纹理视觉对比差值参数块（与 Rust `GpuCompareDiffParams` 严格同布局）。
public struct CompareDiffParams {
    public uint   second_texture_slot; //  0
    public uint   mode;                //  4
    public uint   diff_op;             //  8
    public uint   color_map;           // 12
    public float2 second_uv0;          // 16
    public float2 second_uv1;          // 24
    public float2 align_offset_uv;     // 32
    public float  gain;                // 40
    public float  split_or_alpha;      // 44
    public float  threshold;           // 48
    public float  checker_size;        // 52
    public uint   channel_mode;        // 56
    public uint   flags;               // 60
};

public struct SpatialClipParams {
    public uint   mode;
    public uint   flags;
    public float  feather_px;
    public uint   _pad0;
    public float2 rect_origin;
    public float2 rect_size;
    public float2 origin_or_center;
    public float2 dir_or_bounds;
    public float2 band_range;
    public uint2  _reserved;
};

// 128B 爆炸视图 3D 参数块（与 Rust `unbound_gpu::exploded` 严格同布局）。
public struct ExplodedViewParams {
    public float4x4 view_proj;         //   0..64  (align 16, Reverse-Z)
    public float3   cam_pos;           //  64..76  (align 16)
    public float    z_spacing;         //  76..80
    public float    dist_quant_scale;  //  80..84
    public uint     flags;             //  84..88
    public uint     visible_layer_min; //  88..92
    public uint     visible_layer_max; //  92..96
    public uint64_t layer_table_bda;   //  96..104 (align 8)
    public uint     layer_table_len;   // 104..108
    public uint     prim_base_index;   // 108..112
    public uint4    _reserved;         // 112..128
};

// 128B 帧内共用 Push Constant 块。
// 前 72 字节为标准 `FramePushConstants`，尾部为计算阶段暂存字段。
public struct PC {
    public uint64_t primitives_bda;   //   0
    public uint64_t transforms_bda;   //   8
    public uint64_t clips_bda;        //  16
    public uint64_t theme_lut_bda;    //  24
    public uint64_t payloads_bda;     //  32
    public int2     camera_chunk;     //  40
    public float2   camera_local;     //  48
    public float2   viewport_size;    //  56
    public float    camera_zoom;      //  64
    public float    dpi_scale;        //  68
    public uint     prim_count;       //  72
    public uint     digit;            //  76
    public uint     block_count;      //  80
    public uint     aux;              //  84
    public uint64_t scratch_bda;      //  88
    public uint64_t scratch_bda2;     //  96
    public uint64_t scratch_bda3;     // 104
    public uint64_t scratch_bda4;     // 112
    public uint64_t scratch_bda5;     // 120
};

// ---------------------------------------------------------------------------
// BDA 物理设备指针类型与访问辅助函数
// ---------------------------------------------------------------------------

public typealias PrimPtr               = Ptr<Prim, Access.Read, AddressSpace.Device>;
public typealias TransformPtr          = Ptr<Transform, Access.Read, AddressSpace.Device>;
public typealias ClipPtr               = Ptr<ClipNode, Access.Read, AddressSpace.Device>;
public typealias PayloadPtr            = Ptr<Payload, Access.Read, AddressSpace.Device>;
public typealias LutPtr                = Ptr<uint2, Access.Read, AddressSpace.Device>;
public typealias InspectorParamsPtr    = Ptr<InspectorParams, Access.Read, AddressSpace.Device>;
public typealias CompareDiffParamsPtr  = Ptr<CompareDiffParams, Access.Read, AddressSpace.Device>;
public typealias SpatialClipParamsPtr  = Ptr<SpatialClipParams, Access.Read, AddressSpace.Device>;
public typealias ExplodedViewParamsPtr = Ptr<ExplodedViewParams, Access.Read, AddressSpace.Device>;
public typealias ExplodedLayerPtr      = Ptr<uint, Access.Read, AddressSpace.Device>;
public typealias U32DevicePtr          = Ptr<uint, Access.ReadWrite, AddressSpace.Device>;
public typealias U64DevicePtr          = Ptr<uint64_t, Access.ReadWrite, AddressSpace.Device>;

public Prim load_prim(uint64_t bda, uint idx) {
    return PrimPtr(bda)[idx];
}

public Transform load_transform(uint64_t bda, uint idx) {
    return TransformPtr(bda)[idx];
}

public ClipNode load_clip(uint64_t bda, uint idx) {
    return ClipPtr(bda)[idx];
}

public Payload load_payload(uint64_t bda, uint idx) {
    return PayloadPtr(bda)[idx];
}

public InspectorParams load_inspector_params(uint64_t bda, uint idx) {
    return InspectorParamsPtr(bda)[idx];
}

public CompareDiffParams load_compare_diff_params(uint64_t bda, uint idx) {
    return CompareDiffParamsPtr(bda)[idx];
}

public SpatialClipParams load_spatial_clip_params(uint64_t bda, uint idx) {
    return SpatialClipParamsPtr(bda)[idx];
}

public ExplodedViewParams load_exploded_params(uint64_t bda) {
    return ExplodedViewParamsPtr(bda)[0];
}

public uint load_exploded_layer(uint64_t bda, uint idx) {
    return ExplodedLayerPtr(bda)[idx];
}

// ---------------------------------------------------------------------------
// 解包辅助函数
// ---------------------------------------------------------------------------

public float2 unpack_half2x16(uint v) {
    return float2(f16tof32(v & 0xFFFFu), f16tof32(v >> 16));
}

public float4 unpack_unorm4x8(uint packed) {
    return float4(
        float(packed & 0xFFu),
        float((packed >> 8) & 0xFFu),
        float((packed >> 16) & 0xFFu),
        float((packed >> 24) & 0xFFu)
    ) * (1.0 / 255.0);
}

public float4 unpack_radii(uint2 packed) {
    return float4(unpack_half2x16(packed.x), unpack_half2x16(packed.y));
}

// `border_and_shadow` 低半字为边框宽度，高半字为阴影模糊半径。
public float unpack_border(uint v) {
    return unpack_half2x16(v).x;
}

public float unpack_shadow(uint v) {
    return unpack_half2x16(v).y;
}

public float unpack_opacity(uint z_opacity) {
    return float(z_opacity & 0xFFFFu) / 65535.0;
}

// 从 `type_flags` bits 8..=9 解包 2-bit 混合模式（与 Rust `BlendMode` 严格镜像）。
public uint unpack_blend_mode(uint type_flags) {
    return (type_flags >> 8) & 0x03u;
}

// 将 6-bit 超椭圆圆角码值解码为指数 `n`（与 Rust `unbound_math::corner::decode_corner_n_u6` 严格一致）。
public float decode_corner_n_u6(uint code) {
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
public float unpack_corner_n(uint type_flags) {
    return decode_corner_n_u6((type_flags >> 10) & 0x3Fu);
}

// sRGB 编码的 8 位纹素 → 线性光。
public float3 srgb_to_linear(float3 c) {
    float3 lo = c / 12.92;
    float3 hi = pow(max((c + 0.055) / 1.055, float3(0.0)), float3(2.4));
    return lerp(lo, hi, step(float3(0.04045), c));
}

// 线性光 → 标准 IEC 61966-2-1 sRGB（自动钳制至 [0, 1]）。
public float3 linear_to_srgb(float3 c) {
    float3 x = clamp(c, float3(0.0), float3(1.0));
    float3 lo = x * 12.92;
    float3 hi = 1.055 * pow(x, float3(1.0 / 2.4)) - 0.055;
    return lerp(lo, hi, step(float3(0.0031308), x));
}

// 将小端打包的 sRGB RGBA8 解码为线性 RGBA。
public float4 unpack_srgb_rgba8(uint packed) {
    float4 c = unpack_unorm4x8(packed);
    return float4(srgb_to_linear(c.rgb), c.a);
}

// 双主题 LUT 查询：当 `use_opaque` 为真且 `scratch_bda2` 非零时读取不透明副 LUT，
// 否则回退主 `theme_lut_bda`。
public float4 theme_color_for(uint64_t theme_lut_bda, uint64_t scratch_bda2, uint token, bool use_opaque) {
    uint64_t bda = (use_opaque && scratch_bda2 != 0ull)
        ? scratch_bda2
        : theme_lut_bda;
    uint2 e = LutPtr(bda)[token];
    return float4(unpack_half2x16(e.x), unpack_half2x16(e.y));
}

public float4 theme_color_for(PC pc, uint token, bool use_opaque) {
    return theme_color_for(pc.theme_lut_bda, pc.scratch_bda2, token, use_opaque);
}

public float4 theme_color(PC pc, uint token) {
    return theme_color_for(pc, token, false);
}

// 统一解析颜色字：支持直接 RGBA8 或双主题 LUT 令牌。
public float4 resolve_color_for(PC pc, uint token_or_rgba, bool is_direct, bool use_opaque) {
    return is_direct ? unpack_srgb_rgba8(token_or_rgba) : theme_color_for(pc, token_or_rgba, use_opaque);
}

public float4 resolve_color(PC pc, uint token_or_rgba, bool is_direct) {
    return resolve_color_for(pc, token_or_rgba, is_direct, false);
}

// 渐变色标在线性预乘 Alpha 空间混合并在 `a > 1e-6` 时解预乘返回 straight RGBA。
public float4 gradient_color_for(PC pc, Payload pl, float t, bool use_opaque) {
    float4 c0;
    float4 c1;
    if ((pl.flags & GRADIENT_FLAG_DIRECT_RGBA) != 0u) {
        c0 = unpack_srgb_rgba8(pl.extra);
        c1 = unpack_srgb_rgba8(pl.pad0);
    } else {
        uint packed = asuint(pl.p2.x);
        c0 = theme_color_for(pc, packed & 0xFFFFu, use_opaque);
        c1 = theme_color_for(pc, packed >> 16, use_opaque);
    }
    float u = clamp(t, 0.0, 1.0);
    float4 p0 = float4(c0.rgb * c0.a, c0.a);
    float4 p1 = float4(c1.rgb * c1.a, c1.a);
    float4 pm = lerp(p0, p1, u);
    return float4(pm.a > 1e-6 ? (pm.rgb / pm.a) : float3(0.0), pm.a);
}

public float4 gradient_color(PC pc, Payload pl, float t) {
    return gradient_color_for(pc, pl, t, false);
}

// 零均值、幅值为 1 LSB 的有序抖动噪声。
public float gradient_dither(float2 frag_coord) {
    float n = frac(sin(dot(frag_coord, float2(12.9898, 78.233))) * 43758.5453);
    return (n - 0.5) * (1.0 / 255.0);
}

// ---------------------------------------------------------------------------
// 空间转换与 2×2 线性变换辅助
// ---------------------------------------------------------------------------

public float2 rel_to_screen(float2 rel, float scale, float2 half_vp) {
    return rel * scale + half_vp;
}

public float2 screen_to_rel(float2 screen, float scale, float2 half_vp) {
    return (screen - half_vp) / scale;
}

// 将列主序 `Transform.linear`（col0 = (x, y), col1 = (z, w)）作用于二维列向量 `v`，
// 与 GLSL `mat2(lin.x, lin.y, lin.z, lin.w) * v` 严格一致。
public float2 apply_linear2x2(float4 lin, float2 v) {
    return float2(lin.x * v.x + lin.z * v.y, lin.y * v.x + lin.w * v.y);
}

// 将列主序 `Transform.linear` 转为行构造的 `float2x2`（使 `mul(m, v)` 等于列主序矩阵乘列向量）。
public float2x2 linear_to_mat2(float4 lin) {
    return float2x2(lin.x, lin.z, lin.y, lin.w);
}

// 2×2 矩阵求逆（按行索引 `m[row][col]`，奇异矩阵回退单位矩阵）。
public float2x2 inverse2x2(float2x2 m) {
    float det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if (abs(det) < 1e-12) {
        return float2x2(1.0, 0.0, 0.0, 1.0);
    }
    float inv = 1.0 / det;
    return float2x2(m[1][1] * inv, -m[0][1] * inv, -m[1][0] * inv, m[0][0] * inv);
}

// ---------------------------------------------------------------------------
// 有向距离场（SDF）
// ---------------------------------------------------------------------------

// 具有四个独立圆角半径的圆角矩形 SDF，位于以矩形中心为原点的局部空间。
public float sd_rounded_box(float2 p, float2 half_size, float4 radii) {
    float r = (p.x > 0.0)
        ? ((p.y > 0.0) ? radii.z : radii.y)   // 右下 / 右上
        : ((p.y > 0.0) ? radii.w : radii.x);  // 左下 / 左上
    r = min(r, min(half_size.x, half_size.y));
    float2 q = abs(p) - half_size + float2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, float2(0.0))) - r;
}

// 具有四个独立圆角半径与超椭圆指数 `n` 的圆角矩形 SDF，与 Rust `unbound_math::sd_superellipse_box` 严格一致。
public float sd_superellipse_box(float2 p, float2 half_size, float4 radii, float n) {
    float r = (p.x > 0.0)
        ? ((p.y > 0.0) ? radii.z : radii.y)   // 右下 / 右上
        : ((p.y > 0.0) ? radii.w : radii.x);  // 左下 / 左上
    r = clamp(r, 0.0, max(min(half_size.x, half_size.y), 0.0));
    float2 q = abs(p) - half_size + float2(r);
    if (r <= 1e-4 || n <= 0.0 || abs(n - 2.0) < 1e-3) {
        return min(max(q.x, q.y), 0.0) + length(max(q, float2(0.0))) - r;
    }
    if (q.x > 0.0 && q.y > 0.0) {
        float nc = clamp(n, 1.0, 10.0);
        float2 u = q / r;
        float m = max(u.x, u.y);
        if (m <= 1e-6) {
            return -r;
        }
        float2 t = u / m;
        float sum_t = pow(max(t.x, 0.0), nc) + pow(max(t.y, 0.0), nc);
        float norm_t = pow(max(sum_t, 1e-12), 1.0 / nc);
        float l = m * norm_t;
        float2 grad = (nc <= 1.0001)
            ? float2(1.0)
            : pow(max(t / max(norm_t, 1e-6), float2(1e-6)), float2(nc - 1.0));
        float g = length(grad);
        return r * (l - 1.0) / max(g, 1e-4);
    }
    return min(max(q.x, q.y), 0.0) + length(max(q, float2(0.0))) - r;
}

public float coverage_from_sd(float sd, float aa_width) {
    return clamp(0.5 - sd / max(aa_width, 1e-6), 0.0, 1.0);
}

// Abramowitz & Stegun 7.1.26 近似——最大误差 1.5e-7，无需纹理查表，无分支。
public float erf_approx(float x) {
    float s = sign(x);
    float a = abs(x);
    float t = 1.0 / (1.0 + 0.3275911 * a);
    float y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t
                      - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
    return s * y;
}

// 解析高斯模糊矩形覆盖率。
public float box_shadow_alpha(float sd, float sigma) {
    if (sigma <= 0.0) {
        return sd < 0.0 ? 1.0 : 0.0;
    }
    return 0.5 - 0.5 * erf_approx(sd / (sigma * 1.41421356));
}

// ---------------------------------------------------------------------------
// 二次 Bézier 曲线与解析圆弧 SDF
// ---------------------------------------------------------------------------

public float dot2(float2 v) {
    return dot(v, v);
}

// 点 `p` 到线段 `a..b` 的距离。
public float sd_segment(float2 p, float2 a, float2 b) {
    float2 pa = p - a;
    float2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-12), 0.0, 1.0);
    return length(pa - ba * h);
}

public float sd_quadratic_bezier(float2 pos, float2 p0, float2 p1, float2 p2) {
    float2 a = p1 - p0;
    float2 b = p0 - 2.0 * p1 + p2;
    float2 c = a * 2.0;
    float2 d = p0 - pos;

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
        h = sqrt(h);
        float2 x = (float2(h, -h) - q) * 0.5;
        float2 uv = sign(x) * pow(abs(x), float2(1.0 / 3.0));
        float t = clamp(uv.x + uv.y - kx, 0.0, 1.0);
        res = dot2(d + (c + b * t) * t);
    } else {
        float z = sqrt(-p);
        float v = acos(clamp(q / (p * z * 2.0), -1.0, 1.0)) / 3.0;
        float m = cos(v);
        float n = sin(v) * 1.732050808;
        float3 t = clamp(float3(m + m, -n - m, n - m) * z - kx, 0.0, 1.0);
        res = min(
            dot2(d + (c + b * t.x) * t.x),
            min(dot2(d + (c + b * t.y) * t.y), dot2(d + (c + b * t.z) * t.z)));
    }
    return sqrt(res);
}

// 解析圆弧有向距离（到圆弧中心线的无符号距离，带圆头端帽）。
public float sd_arc(float2 pos, float2 center, float radius, float mid_angle, float half_aperture) {
    float2 p = pos - center;
    if (half_aperture >= 3.1414) {
        return abs(length(p) - radius);
    }
    float c = cos(mid_angle);
    float s = sin(mid_angle);
    float2 q = float2(abs(-p.x * s + p.y * c), p.x * c + p.y * s);
    float2 sc = float2(sin(half_aperture), cos(half_aperture));
    return (sc.y * q.x > sc.x * q.y)
        ? length(q - sc * radius)
        : abs(length(q) - radius);
}
