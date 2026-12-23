// ---------------------------------------------------------------------------
// 爆炸视图单 Run 间接绘制命令压缩着色器（Slang 迁移版）。
//
// 仅并行查找已排序键数组中的首个 `SENTINEL` 得到可见实例总数 `s_end`，
// 并输出单条 `VkDrawIndirectCommand(4, s_end, 0, 0)`，彻底绕开既有 2D
// `indirect.comp` 按 `key >> 36` 分段与 `MAX_RUNS = 16` 超限丢图元的限制。
// ---------------------------------------------------------------------------

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

static const uint64_t SENTINEL = 0xFFFFFFFFFFFFFFFFull;
static const uint THREADS = 256u;

groupshared uint s_end;

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 lid_v : SV_GroupThreadID) {
    uint n = pc.prim_count;
    U32DevicePtr cmds = U32DevicePtr(pc.scratch_bda2);
    U32DevicePtr counters = U32DevicePtr(pc.scratch_bda3);
    U64DevicePtr keys = U64DevicePtr(pc.scratch_bda);

    uint tid = lid_v.x;

    if (tid == 0u) {
        s_end = n;
    }
    GroupMemoryBarrierWithGroupSync();

    if (n == 0u) {
        if (tid == 0u) {
            counters[1] = 0u;
            counters[2] = 0u;
        }
        return;
    }

    uint my_end = n;
    for (uint i = tid; i < n; i += THREADS) {
        if (keys[i] == SENTINEL) {
            my_end = i;
            break;
        }
    }
    InterlockedMin(s_end, my_end);
    GroupMemoryBarrierWithGroupSync();

    if (tid != 0u) {
        return;
    }

    uint end = s_end;
    if (end == 0u) {
        counters[1] = 0u;
        counters[2] = 0u;
        return;
    }

    cmds[0] = 4u;    // 顶点数（TRIANGLE_STRIP 四角）
    cmds[1] = end;   // 实例数（全部可见且已按 64 位键排序的 3D 图元）
    cmds[2] = 0u;    // 起始顶点
    cmds[3] = 0u;    // 起始实例
    counters[1] = 1u;
    counters[2] = end;
}
