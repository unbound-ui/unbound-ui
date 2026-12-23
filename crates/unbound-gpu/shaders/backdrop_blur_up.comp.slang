// ---------------------------------------------------------------------------
// 应用内亚克力（In-App Acrylic）高精度 Dual-Kawase 升采样（ADR-0069，Slang 迁移版）。
//
// 采用标准 12 权重 8-tap Dual-Kawase 升采样核重建钟形高斯分布，并输出至
// `rgba8` 只写存储图像（`WTexture2D`），保留 Alpha 通道并匹配 `R8G8B8A8_UNORM`（4 B/px）金字塔格式。
// ---------------------------------------------------------------------------

[[vk::binding(0, 0)]]
Sampler2D u_source;

[[vk::binding(1, 0)]]
[[vk::image_format("rgba8")]]
WTexture2D<float4> u_dest;

struct BlurPush {
    // UV 空间中的源区域：(x, y, width, height)。
    float4 uv_rect;
    // 目标像素尺寸。
    float2 dst_size;
    // 当前层级无混叠偏移倍率（目标纹素单位）。
    float radius;
    // 当前金字塔层级编号（从 0 开始）。
    uint iteration;
};

[[vk::push_constant]]
ConstantBuffer<BlurPush, Std430DataLayout> pc;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    int2 p = int2(tid.xy);
    if (p.x >= int(pc.dst_size.x) || p.y >= int(pc.dst_size.y)) {
        return;
    }
    float2 uv = (float2(p) + 0.5) / pc.dst_size;
    float2 suv = pc.uv_rect.xy + uv * pc.uv_rect.zw;
    // 目标尺寸约为源尺寸的 2 倍，按目标纹素单位缩放半步偏移。
    float2 halfpixel = (pc.uv_rect.zw / pc.dst_size) * max(pc.radius, 0.5);
    // 所有采样点严格钳制在半纹素内缩的 `[uv_min, uv_max]` 有效子区域内，
    // 防止 256px 桶对齐中间纹理底边/右侧未初始化填充区在升采样阶段向内渗色产生灰块与横条。
    uint sw, sh;
    u_source.GetDimensions(sw, sh);
    float2 texel = 1.0 / float2(float(sw), float(sh));
    float2 uv_min = pc.uv_rect.xy + 0.5 * texel;
    float2 uv_max = max(uv_min, pc.uv_rect.xy + pc.uv_rect.zw - 0.5 * texel);

    float4 sum = float4(0.0);
    sum += u_source.SampleLevel(clamp(suv + float2(-halfpixel.x * 2.0, 0.0), uv_min, uv_max), 0.0);
    sum += u_source.SampleLevel(clamp(suv + float2(-halfpixel.x, halfpixel.y), uv_min, uv_max), 0.0) * 2.0;
    sum += u_source.SampleLevel(clamp(suv + float2(0.0, halfpixel.y * 2.0), uv_min, uv_max), 0.0);
    sum += u_source.SampleLevel(clamp(suv + float2(halfpixel.x, halfpixel.y), uv_min, uv_max), 0.0) * 2.0;
    sum += u_source.SampleLevel(clamp(suv + float2(halfpixel.x * 2.0, 0.0), uv_min, uv_max), 0.0);
    sum += u_source.SampleLevel(clamp(suv + float2(halfpixel.x, -halfpixel.y), uv_min, uv_max), 0.0) * 2.0;
    sum += u_source.SampleLevel(clamp(suv + float2(0.0, -halfpixel.y * 2.0), uv_min, uv_max), 0.0);
    sum += u_source.SampleLevel(clamp(suv + float2(-halfpixel.x, -halfpixel.y), uv_min, uv_max), 0.0) * 2.0;
    u_dest.Store(p, sum / 12.0);
}
