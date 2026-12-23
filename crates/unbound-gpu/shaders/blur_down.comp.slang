// ---------------------------------------------------------------------------
// Dual-Kawase 模糊——降采样（P1.4，Slang 迁移版）。
//
// 使用 13-tap 帐篷核采样背景并写入半分辨率存储图像。该核仅需源区域
// （`uv_rect`）和目标尺寸，因此同一 Pass 可模糊整窗、模态框或弹出层。
// ---------------------------------------------------------------------------

[[vk::binding(0, 0)]]
Sampler2D u_source;

[[vk::binding(1, 0)]]
[[vk::image_format("rgba8")]]
RWTexture2D<float4> u_dest;

struct BlurPush {
    // UV 空间中的源区域：(x, y, width, height)。
    float4 uv_rect;
    // 目标像素尺寸。
    float2 dst_size;
    // 逻辑像素模糊半径。
    float radius;
    // 当前迭代轮次（从 0 开始）；用于缩放采样核偏移。
    uint iteration;
};

[[vk::push_constant]]
ConstantBuffer<BlurPush, Std430DataLayout> pc;

// 偏移量为 `o` 的 13-tap 帐篷滤波。中心点仅占 1/13 权重，
// 避免单个高对比度图块主导模糊结果；所有采样坐标均钳制在半像素内缩的
// `[uv_min, uv_max]` 子区域边界内，防止图集子区域模糊时相邻图块渗色。
float4 tent(float2 uv, float2 o, float2 uv_min, float2 uv_max) {
    float4 c = u_source.SampleLevel(clamp(uv, uv_min, uv_max), 0.0);
    c += (u_source.SampleLevel(clamp(uv + float2(o.x, 0.0), uv_min, uv_max), 0.0)
        + u_source.SampleLevel(clamp(uv - float2(o.x, 0.0), uv_min, uv_max), 0.0)
        + u_source.SampleLevel(clamp(uv + float2(0.0, o.y), uv_min, uv_max), 0.0)
        + u_source.SampleLevel(clamp(uv - float2(0.0, o.y), uv_min, uv_max), 0.0)) * 2.0;
    c += u_source.SampleLevel(clamp(uv + float2(o.x, o.y), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(uv + float2(-o.x, o.y), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(uv + float2(o.x, -o.y), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(uv + float2(-o.x, -o.y), uv_min, uv_max), 0.0);
    return c / 13.0;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    int2 p = int2(tid.xy);
    if (p.x >= int(pc.dst_size.x) || p.y >= int(pc.dst_size.y)) {
        return;
    }
    float2 uv = (float2(p) + 0.5) / pc.dst_size;
    float2 suv = pc.uv_rect.xy + uv * pc.uv_rect.zw;
    float2 o = pc.uv_rect.zw / pc.dst_size * max(pc.radius, 0.0) * 0.75;
    uint sw, sh;
    u_source.GetDimensions(sw, sh);
    float2 texel = 1.0 / float2(float(sw), float(sh));
    float2 uv_min = pc.uv_rect.xy + 0.5 * texel;
    float2 uv_max = max(uv_min, pc.uv_rect.xy + pc.uv_rect.zw - 0.5 * texel);
    u_dest[p] = tent(suv, o, uv_min, uv_max);
}
