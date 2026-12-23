// ---------------------------------------------------------------------------
// 统一轻量化外部纹理至固定格瓦片图集（TileAtlas）GPU-to-GPU 采样写入着色器（Slang 迁移版）。
//
// 一次 Compute Dispatch 覆盖单个物理格（`cell_px = tile_px + halo_px * 2`），
// 对有效内容区采样源纹理并自动向四边 `halo_px` 钳边复制防渗色边距。
// 通吃 RGBA / BGRA / BC1-BC7 / Depth（`DEPTH_BIT` + `NEAREST`）/ sRGB 等
// 所有物理设备支持 `SAMPLED_IMAGE` 的 2D 格式，零 CPU 回读。
// ---------------------------------------------------------------------------

import common;

[[vk::binding(0, 0)]]
Sampler2D u_src;

[[vk::binding(1, 0)]]
[[vk::image_format("rgba8")]]
WTexture2D<float4> u_dst_atlas;

struct TileAtlasBlitPush {
    uint dst_x;
    uint dst_y;
    uint tile_px;
    uint halo_px;
    uint flags;
    uint content_width;
    uint content_height;
    uint _pad0;
};

[[vk::push_constant]]
ConstantBuffer<TileAtlasBlitPush, Std430DataLayout> pc;

// 深度纹理模式：取 R 通道深度值并灰度广播至 RGB，Alpha 置 1.0。
static const uint FLAG_IS_DEPTH    = 1u << 0;
// 目标存储视图为 UNORM（无硬件线性->sRGB 转换），需在着色器内手动编码为 sRGB。
static const uint FLAG_ENCODE_SRGB = 1u << 1;
// 垂直翻转采样 UV（适配坐标系差异）。
static const uint FLAG_FLIP_Y      = 1u << 2;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    uint cell_px = pc.tile_px + pc.halo_px * 2u;
    uint gx = tid.x;
    uint gy = tid.y;
    if (gx >= cell_px || gy >= cell_px) {
        return;
    }

    // 有效内容尺寸钳制在 [1, tile_px]，传入 0 时回退为满格 tile_px。
    uint eff_w = pc.content_width > 0u ? min(pc.content_width, pc.tile_px) : pc.tile_px;
    uint eff_h = pc.content_height > 0u ? min(pc.content_height, pc.tile_px) : pc.tile_px;

    // 钳位至有效内容区 [0, eff_w - 1] x [0, eff_h - 1]，自然生成四边与右下空白区的防渗色 Halo。
    int cx = clamp(int(gx) - int(pc.halo_px), 0, int(eff_w) - 1);
    int cy = clamp(int(gy) - int(pc.halo_px), 0, int(eff_h) - 1);
    float2 uv = (float2(float(cx), float(cy)) + 0.5) / float2(float(eff_w), float(eff_h));
    if ((pc.flags & FLAG_FLIP_Y) != 0u) {
        uv.y = 1.0 - uv.y;
    }

    float4 color = u_src.SampleLevel(uv, 0.0);

    if ((pc.flags & FLAG_IS_DEPTH) != 0u) {
        float d = clamp(color.r, 0.0, 1.0);
        color = float4(d, d, d, 1.0);
    }

    if ((pc.flags & FLAG_ENCODE_SRGB) != 0u) {
        color.rgb = linear_to_srgb(color.rgb);
    }

    u_dst_atlas.Store(int2(int(pc.dst_x + gx), int(pc.dst_y + gy)), clamp(color, 0.0, 1.0));
}
