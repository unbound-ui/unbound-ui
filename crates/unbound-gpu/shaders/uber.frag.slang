// ---------------------------------------------------------------------------
// Uber 片元着色器（2D `noperspective` 插值入口，Slang 迁移版）。
//
// 公共片元着色逻辑统一收敛至 `uber_common.slang`，此处仅声明 2D 阶段接口并特化
// `evaluate_uber_fragment<false>`。
// ---------------------------------------------------------------------------

import uber_common;

struct FragIn {
    [[vk::location(0)]] noperspective float2 v_local : TEXCOORD0;
    [[vk::location(1)]] noperspective float2 v_rel : TEXCOORD1;
    [[vk::location(2)]] nointerpolation float2 v_size : TEXCOORD2;
    [[vk::location(3)]] nointerpolation float4 v_radii : TEXCOORD3;
    [[vk::location(4)]] nointerpolation float2 v_border_pad : TEXCOORD4;
    [[vk::location(5)]] nointerpolation uint4 v_tokens : TEXCOORD5;
    [[vk::location(6)]] nointerpolation float v_opacity : TEXCOORD6;
    [[vk::location(7)]] nointerpolation float v_shadow : TEXCOORD7;
    [[vk::location(8)]] nointerpolation uint2 v_misc : TEXCOORD8;
    [[vk::location(9)]] nointerpolation float2 v_chunk_base : TEXCOORD9;
};

[shader("fragment")]
UberFragOut main(FragIn fin, float4 frag_coord : SV_Position) {
    UberFragIn inp;
    inp.v_local = fin.v_local;
    inp.v_rel = fin.v_rel;
    inp.v_size = fin.v_size;
    inp.v_radii = fin.v_radii;
    inp.v_border_pad = fin.v_border_pad;
    inp.v_tokens = fin.v_tokens;
    inp.v_opacity = fin.v_opacity;
    inp.v_shadow = fin.v_shadow;
    inp.v_misc = fin.v_misc;
    inp.v_chunk_base = fin.v_chunk_base;
    return evaluate_uber_fragment<false>(inp, frag_coord);
}
