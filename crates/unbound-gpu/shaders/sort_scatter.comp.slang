// ---------------------------------------------------------------------------
// 稳定 LSD 基数排序，第 3/3 步：稳定散布（Slang 迁移版）。
//
// 每个块的线程 0 **按索引顺序**遍历块内 256 个键，并为每个键分配其位值对应的下一个槽位。
// 这种串行遍历换取了严格稳定性：`InterlockedAdd` 的执行顺序未定义，非稳定散布会导致
// 相等键在每帧被重排。
//
// 各块相互独立，因此所有块并行执行时每块串行开销仅 O(BLOCK)。键数组与索引数组按相同
// 位置置换，确保图元索引始终随其排序键同步移动。
// ---------------------------------------------------------------------------

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

static const uint BLOCK = 256u;

groupshared uint s_pos[256];    // 本块内各位值的当前写游标
groupshared uint s_out[BLOCK];  // 每个元素的目标槽位

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 gid : SV_GroupID, uint3 lid_v : SV_GroupThreadID) {
    uint block = gid.x;
    uint base = block * BLOCK;
    if (base >= pc.prim_count) {
        return;
    }
    uint lid = lid_v.x;
    uint count = min(BLOCK, pc.prim_count - base);

    U32DevicePtr scratch = U32DevicePtr(pc.scratch_bda5);
    uint hist_words = pc.block_count * BLOCK;

    if (lid < 256u) {
        s_pos[lid] = scratch[hist_words + block * BLOCK + lid];
    }
    GroupMemoryBarrierWithGroupSync();

    if (lid == 0u) {
        U64DevicePtr keys_in = U64DevicePtr(pc.scratch_bda);
        for (uint i = 0u; i < count; ++i) {
            uint64_t key = keys_in[base + i];
            uint digit = uint((key >> pc.digit) & 0xFFu);
            s_out[i] = s_pos[digit];
            s_pos[digit] = s_pos[digit] + 1u;
        }
    }
    GroupMemoryBarrierWithGroupSync();

    if (lid < count) {
        uint dst = s_out[lid];
        U64DevicePtr(pc.scratch_bda2)[dst] = U64DevicePtr(pc.scratch_bda)[base + lid];
        U32DevicePtr(pc.scratch_bda4)[dst] = U32DevicePtr(pc.scratch_bda3)[base + lid];
    }
}
