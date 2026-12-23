// ---------------------------------------------------------------------------
// 应用内亚克力（In-App Acrylic）高精度 Dual-Kawase 降采样（ADR-0069，Slang 迁移版）。
//
// 采用标准 5-tap Dual-Kawase 降采样核并写入 `rgba8` 只写存储图像（`WTexture2D`），
// 保留 Alpha 通道并匹配 `R8G8B8A8_UNORM`（4 B/px）金字塔格式。`pc.radius` 为当前层级受控的
// 无混叠纹素偏移倍率（典型范围 `0.5..=1.75`）。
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
    // 当前层级无混叠偏移倍率（源纹素单位）。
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
    // 降采样源尺寸约为目标尺寸的 2 倍，故 1 源纹素对应 0.5 目标纹素。
    float2 halfpixel = (pc.uv_rect.zw / pc.dst_size) * 0.5 * max(pc.radius, 0.5);
    // 所有采样点严格钳制在半纹素内缩的 `[uv_min, uv_max]` 有效子区域内，
    // 防止 256px 桶对齐中间纹理底边/右侧未初始化填充区渗入有效模糊画面。
    uint sw, sh;
    u_source.GetDimensions(sw, sh);
    float2 texel = 1.0 / float2(float(sw), float(sh));
    float2 uv_min = pc.uv_rect.xy + 0.5 * texel;
    float2 uv_max = max(uv_min, pc.uv_rect.xy + pc.uv_rect.zw - 0.5 * texel);

    float4 sum = u_source.SampleLevel(clamp(suv, uv_min, uv_max), 0.0) * 4.0;
    sum += u_source.SampleLevel(clamp(suv - halfpixel, uv_min, uv_max), 0.0);
    sum += u_source.SampleLevel(clamp(suv + halfpixel, uv_min, uv_max), 0.0);
    sum += u_source.SampleLevel(clamp(suv + float2(halfpixel.x, -halfpixel.y), uv_min, uv_max), 0.0);
    sum += u_source.SampleLevel(clamp(suv - float2(halfpixel.x, -halfpixel.y), uv_min, uv_max), 0.0);
    u_dest.Store(p, sum * 0.125);
}
