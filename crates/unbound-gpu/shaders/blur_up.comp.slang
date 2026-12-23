// ---------------------------------------------------------------------------
// Dual-Kawase 模糊——升采样（P1.4，Slang 迁移版）。
//
// 通过 8 个帐篷滤波采样从半分辨率图像重建平滑结果。
// 最后一个 Pass 写入全分辨率纹理，供背景虚化合成直接采样。
// ---------------------------------------------------------------------------

[[vk::binding(0, 0)]]
Sampler2D u_source;

[[vk::binding(1, 0)]]
[[vk::image_format("rgba8")]]
RWTexture2D<float4> u_dest;

struct BlurPush {
    float4 uv_rect;
    float2 dst_size;
    float radius;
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
    float2 o = pc.uv_rect.zw / pc.dst_size * max(pc.radius, 0.0) * 0.5;
    uint sw, sh;
    u_source.GetDimensions(sw, sh);
    float2 texel = 1.0 / float2(float(sw), float(sh));
    float2 uv_min = pc.uv_rect.xy + 0.5 * texel;
    float2 uv_max = max(uv_min, pc.uv_rect.xy + pc.uv_rect.zw - 0.5 * texel);

    float4 c = float4(0.0);
    c += u_source.SampleLevel(clamp(suv + float2(-o.x * 2.0, 0.0), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(suv + float2(-o.x, o.y), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(suv + float2(0.0, o.y * 2.0), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(suv + float2(o.x, o.y), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(suv + float2(o.x * 2.0, 0.0), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(suv + float2(o.x, -o.y), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(suv + float2(0.0, -o.y * 2.0), uv_min, uv_max), 0.0);
    c += u_source.SampleLevel(clamp(suv + float2(-o.x, -o.y), uv_min, uv_max), 0.0);

    u_dest[p] = c / 8.0;
}
