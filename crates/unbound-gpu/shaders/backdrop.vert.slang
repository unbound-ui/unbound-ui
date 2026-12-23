// 用于背景虚化合成 Pass 的全屏三角形（P1.4，Slang 迁移版）。

struct VertOut {
    float4 position : SV_Position;
    [[vk::location(0)]] float2 v_uv : TEXCOORD0;
};

[shader("vertex")]
VertOut main(uint vertex_id : SV_VertexID) {
    float2 p = float2(float((vertex_id << 1) & 2u), float(vertex_id & 2u));
    VertOut o;
    o.v_uv = p;
    o.position = float4(p * 2.0 - 1.0, 0.0, 1.0);
    return o;
}
