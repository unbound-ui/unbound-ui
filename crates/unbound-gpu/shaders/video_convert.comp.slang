// ---------------------------------------------------------------------------
// 视频帧多平面 YUV / HDR 至 RGBA8（sRGB 编码）计算着色器（Slang 迁移版）。
//
// 支持格式：
//   * 0 = NV12（平面 0 为 R8_UNORM Y，平面 1 为 R8G8_UNORM 交织 CbCr）
//   * 1 = P010（平面 0 为 R16_UNORM 高位对齐 10-bit Y，平面 1 为 R16G16_UNORM 交织 CbCr）
//   * 2 = I420（平面 0 为 R8_UNORM Y，平面 1 为 R8_UNORM Cb，平面 2 为 R8_UNORM Cr）
//
// 输出约定：
//   写入 R8G8B8A8_UNORM 目标外部纹理槽位时输出 sRGB 编码值，与 `uber.frag`
//   中 `PRIM_IMAGE` 分支的单次 `srgb_to_linear` 形成闭环，避免二次伽马偏移。
// ---------------------------------------------------------------------------

import common;

[[vk::binding(0, 0)]]
Sampler2D u_plane0;

[[vk::binding(1, 0)]]
Sampler2D u_plane1;

[[vk::binding(2, 0)]]
Sampler2D u_plane2;

[[vk::binding(3, 0)]]
[[vk::image_format("rgba8")]]
WTexture2D<float4> u_dst_rgba;

struct VideoConvertPush {
    uint width;
    uint height;
    uint format;
    uint color_matrix;
    uint color_range;
    uint transfer_fn;
    float hdr_peak_nits;
    uint _pad;
};

[[vk::push_constant]]
ConstantBuffer<VideoConvertPush, Std430DataLayout> pc;

static const uint FMT_NV12 = 0u;
static const uint FMT_P010 = 1u;
static const uint FMT_I420 = 2u;

static const uint MATRIX_BT601  = 0u;
static const uint MATRIX_BT709  = 1u;
static const uint MATRIX_BT2020 = 2u;

static const uint RANGE_LIMITED = 0u;
static const uint RANGE_FULL    = 1u;

static const uint TRANSFER_SDR = 0u;
static const uint TRANSFER_PQ  = 1u;
static const uint TRANSFER_HLG = 2u;

// SDR 参考白亮度（ITU-R BT.2408 基准 203 nits）。
static const float SDR_REFERENCE_WHITE_NITS = 203.0;

// SMPTE ST 2084（PQ）EOTF：将归一化非线性信号解码为绝对线性亮度比（1.0 = 10000 nits）。
float3 pq_eotf(float3 e) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = 2523.0 / 32.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = 2413.0 / 128.0;
    const float c3 = 2392.0 / 128.0;

    float3 p = pow(max(e, float3(0.0)), float3(1.0 / m2));
    float3 num = max(p - float3(c1), float3(0.0));
    float3 den = max(float3(c2) - c3 * p, float3(1e-6));
    return pow(num / den, float3(1.0 / m1));
}

// ARIB STD-B67 / ITU-R BT.2100（HLG）单通道逆 OETF：将归一化信号解码为场景线性光 [0, 1]。
float hlg_oetf_inv_ch(float e) {
    const float a = 0.17883277;
    const float b = 0.28466892;
    const float c = 0.55991073;
    if (e <= 0.5) {
        return (e * e) / 3.0;
    }
    return (exp((e - c) / a) + b) / 12.0;
}

float3 hlg_eotf_relative(float3 e, float peak_nits) {
    float3 scene = float3(
        hlg_oetf_inv_ch(e.r),
        hlg_oetf_inv_ch(e.g),
        hlg_oetf_inv_ch(e.b)
    );
    // HLG OOTF（参考峰值 1000 nits 时系统伽马为 1.2）。
    float ys = dot(scene, float3(0.2627, 0.6780, 0.0593));
    float ootf_scale = pow(max(ys, 1e-6), 0.2);
    return scene * ootf_scale * (peak_nits / SDR_REFERENCE_WHITE_NITS);
}

// ITU-R BT.2020 线性色域至 BT.709 线性色域映射矩阵。
float3 bt2020_to_bt709(float3 rgb2020) {
    float3 rgb709 = float3(
         1.6604910 * rgb2020.r - 0.5876411 * rgb2020.g - 0.0728499 * rgb2020.b,
        -0.1245505 * rgb2020.r + 1.1328999 * rgb2020.g - 0.0083494 * rgb2020.b,
        -0.0181508 * rgb2020.r - 0.1005789 * rgb2020.g + 1.1187297 * rgb2020.b
    );
    return max(rgb709, float3(0.0));
}

// 扩展 Reinhard 亮度色调压缩：将高动态线性光平滑压缩至 SDR [0, 1] 区间。
float3 reinhard_extended_tonemap(float3 linear_rgb, float white_point) {
    float luma = dot(linear_rgb, float3(0.2126, 0.7152, 0.0722));
    if (luma <= 1e-6) {
        return float3(0.0);
    }
    float wp = max(white_point, 1.0);
    float w2 = wp * wp;
    float mapped_luma = (luma * (1.0 + luma / w2)) / (1.0 + luma);
    return clamp(linear_rgb * (mapped_luma / luma), float3(0.0), float3(1.0));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    int2 p = int2(tid.xy);
    if (p.x >= int(pc.width) || p.y >= int(pc.height)) {
        return;
    }

    float2 luma_size = float2(float(max(int(pc.width), 1)), float(max(int(pc.height), 1)));
    float2 uv = (float2(p) + 0.5) / luma_size;

    // 亮度平面使用 Load 精确读取 `[0, pc.width) x [0, pc.height)`，防止硬件对齐填充与线性插值渗色。
    uint yw, yh;
    u_plane0.GetDimensions(yw, yh);
    int2 y_dim = max(int2(int(yw), int(yh)), int2(1));
    int2 y_coord = clamp(p, int2(0), y_dim - int2(1));
    float y_raw = u_plane0.Load(int3(y_coord, 0)).r;

    // 色度平面按维度钳制到有效视频区域的 `[0.5, valid_chroma_dim - 0.5]` 中心范围内。
    float2 cbcr_raw;
    if (pc.format == FMT_I420) {
        uint c1w, c1h, c2w, c2h;
        u_plane1.GetDimensions(c1w, c1h);
        u_plane2.GetDimensions(c2w, c2h);
        float2 c1_dim = float2(max(int2(int(c1w), int(c1h)), int2(1)));
        float2 c2_dim = float2(max(int2(int(c2w), int(c2h)), int2(1)));
        float2 valid_c1 = clamp(ceil(luma_size * 0.5), float2(1.0), c1_dim);
        float2 valid_c2 = clamp(ceil(luma_size * 0.5), float2(1.0), c2_dim);
        float2 uv_c1 = clamp(uv * valid_c1, float2(0.5), max(valid_c1 - 0.5, float2(0.5))) / c1_dim;
        float2 uv_c2 = clamp(uv * valid_c2, float2(0.5), max(valid_c2 - 0.5, float2(0.5))) / c2_dim;
        cbcr_raw = float2(
            u_plane1.SampleLevel(uv_c1, 0.0).r,
            u_plane2.SampleLevel(uv_c2, 0.0).r
        );
    } else {
        uint c1w, c1h;
        u_plane1.GetDimensions(c1w, c1h);
        float2 c1_dim = float2(max(int2(int(c1w), int(c1h)), int2(1)));
        float2 valid_c1 = clamp(ceil(luma_size * 0.5), float2(1.0), c1_dim);
        float2 uv_c1 = clamp(uv * valid_c1, float2(0.5), max(valid_c1 - 0.5, float2(0.5))) / c1_dim;
        cbcr_raw = u_plane1.SampleLevel(uv_c1, 0.0).rg;
    }

    // 量化范围解包：P010 为 R16_UNORM 高位对齐 10-bit，NV12/I420 为 8-bit UNORM。
    float y;
    float u;
    float v;
    if (pc.format == FMT_P010) {
        float y10 = round(y_raw * 65535.0) / 64.0;
        float u10 = round(cbcr_raw.x * 65535.0) / 64.0;
        float v10 = round(cbcr_raw.y * 65535.0) / 64.0;
        if (pc.color_range == RANGE_LIMITED) {
            // Limited 10-bit：Y 位于 [64..940]/1023，CbCr 位于 [64..960]/1023。
            y = clamp((y10 - 64.0) / 876.0, 0.0, 1.0);
            u = clamp((u10 - 512.0) / 896.0, -0.5, 0.5);
            v = clamp((v10 - 512.0) / 896.0, -0.5, 0.5);
        } else {
            // Full 10-bit：[0..1023]/1023。
            y = clamp(y10 / 1023.0, 0.0, 1.0);
            u = clamp((u10 - 512.0) / 1023.0, -0.5, 0.5);
            v = clamp((v10 - 512.0) / 1023.0, -0.5, 0.5);
        }
    } else {
        if (pc.color_range == RANGE_LIMITED) {
            // Limited 8-bit：Y 位于 [16..235]/255，CbCr 位于 [16..240]/255。
            y = clamp((y_raw - (16.0 / 255.0)) * (255.0 / 219.0), 0.0, 1.0);
            u = clamp((cbcr_raw.x - (128.0 / 255.0)) * (255.0 / 224.0), -0.5, 0.5);
            v = clamp((cbcr_raw.y - (128.0 / 255.0)) * (255.0 / 224.0), -0.5, 0.5);
        } else {
            // Full 8-bit：[0..255]/255。
            y = clamp(y_raw, 0.0, 1.0);
            u = clamp(cbcr_raw.x - (128.0 / 255.0), -0.5, 0.5);
            v = clamp(cbcr_raw.y - (128.0 / 255.0), -0.5, 0.5);
        }
    }

    // YCbCr 至非线性 R'G'B' 色彩矩阵转换。
    float3 rgb;
    if (pc.color_matrix == MATRIX_BT601) {
        rgb = float3(
            y + 1.4020 * v,
            y - 0.344136286 * u - 0.714136286 * v,
            y + 1.7720 * u
        );
    } else if (pc.color_matrix == MATRIX_BT2020) {
        rgb = float3(
            y + 1.4746 * v,
            y - 0.164553127 * u - 0.571353127 * v,
            y + 1.8814 * u
        );
    } else {
        // 默认 BT.709。
        rgb = float3(
            y + 1.5748 * v,
            y - 0.187324273 * u - 0.468124273 * v,
            y + 1.8556 * u
        );
    }
    rgb = clamp(rgb, float3(0.0), float3(1.0));

    // HDR（PQ / HLG）路径：EOTF 线性化 → BT.2020 至 BT.709 色域映射 → Reinhard 压缩 → sRGB 编码。
    // SDR 路径：信号已为显示参考伽马编码，直接写入目标纹理，由 uber.frag 执行单次 srgb_to_linear。
    if (pc.transfer_fn == TRANSFER_PQ || pc.transfer_fn == TRANSFER_HLG) {
        float peak_nits = pc.hdr_peak_nits > 0.0 ? max(pc.hdr_peak_nits, SDR_REFERENCE_WHITE_NITS) : 1000.0;
        float white_point = peak_nits / SDR_REFERENCE_WHITE_NITS;
        float3 linear_rgb;
        if (pc.transfer_fn == TRANSFER_PQ) {
            linear_rgb = pq_eotf(rgb) * (10000.0 / SDR_REFERENCE_WHITE_NITS);
        } else {
            linear_rgb = hlg_eotf_relative(rgb, peak_nits);
        }
        float3 rgb709 = bt2020_to_bt709(linear_rgb);
        float3 sdr_linear = reinhard_extended_tonemap(rgb709, white_point);
        rgb = linear_to_srgb(sdr_linear);
    }

    u_dst_rgba.Store(p, float4(rgb, 1.0));
}
