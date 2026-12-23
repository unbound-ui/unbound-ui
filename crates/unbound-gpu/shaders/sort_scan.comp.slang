// ---------------------------------------------------------------------------
// 稳定 LSD 基数排序，第 2/3 步：全局桶前缀扫描（Slang 迁移版）。
//
// 单个工作组，每个数字位值对应一个线程（共 256 线程）。每个线程仅遍历自身位值的
// 逐块直方图，因此整体扫描复杂度为每线程 O(block_count)，而非 O(256 × block_count) 串行。
// ---------------------------------------------------------------------------

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

static const uint BLOCK = 256u;

groupshared uint s_digit_base[256];

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 lid_v : SV_GroupThreadID) {
    uint d = lid_v.x;
    U32DevicePtr scratch = U32DevicePtr(pc.scratch_bda5);
    uint hist_words = pc.block_count * BLOCK;
    uint blocks = pc.block_count;

    // 所有块中具有该位值的键总数。
    uint total = 0u;
    for (uint b = 0u; b < blocks; ++b) {
        total += scratch[b * BLOCK + d];
    }
    s_digit_base[d] = total;
    GroupMemoryBarrierWithGroupSync();

    // 对各桶总数执行独占前缀和，由线程 0 一次性完成（256 次迭代）。
    if (d == 0u) {
        uint running = 0u;
        for (uint i = 0u; i < 256u; ++i) {
            uint t = s_digit_base[i];
            s_digit_base[i] = running;
            running += t;
        }
    }
    GroupMemoryBarrierWithGroupSync();

    // 写回每个块对应该位值的起始偏移。
    uint running = s_digit_base[d];
    for (uint b = 0u; b < blocks; ++b) {
        uint c = scratch[b * BLOCK + d];
        scratch[hist_words + b * BLOCK + d] = running;
        running += c;
    }
}
