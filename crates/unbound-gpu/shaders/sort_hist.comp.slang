// ---------------------------------------------------------------------------
// 稳定 LSD 基数排序，第 1/3 步：逐块直方图统计（Slang 迁移版）。
//
// 每趟处理 8 位数字可将共享内存直方图控制在 1 KiB 并保证散布精确。8 趟覆盖完整 64 位键。
//
// 稳定性是 LSD 基数排序正确的前提：相等的键必须保持输入顺序，
// 否则节点内部的子元素顺序会每帧打乱，导致画家算法闪烁。
// ---------------------------------------------------------------------------

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

static const uint BLOCK = 256u;

groupshared uint s_hist[BLOCK];

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 gid : SV_GroupID, uint3 lid_v : SV_GroupThreadID) {
    uint block = gid.x;
    uint base = block * BLOCK;
    if (base >= pc.prim_count) {
        return;
    }
    uint lid = lid_v.x;
    if (lid < BLOCK) {
        s_hist[lid] = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    uint count = min(BLOCK, pc.prim_count - base);
    if (lid < count) {
        uint64_t key = U64DevicePtr(pc.scratch_bda)[base + lid];
        uint digit = uint((key >> pc.digit) & 0xFFu);
        InterlockedAdd(s_hist[digit], 1u);
    }
    GroupMemoryBarrierWithGroupSync();

    // 直方图位于暂存缓冲区的前 `block_count * 256` 个 word 中；逐块偏移紧随其后。
    U32DevicePtr hist = U32DevicePtr(pc.scratch_bda5);
    if (lid < BLOCK) {
        hist[block * BLOCK + lid] = s_hist[lid];
    }
}
