// ---------------------------------------------------------------------------
// 阶段 1 — 增量散布更新（Slang 迁移版）。
//
// CPU 永不重传持久化池，而是向帧瞬态环追加稀疏的 `{dst_offset, src_offset, len}` 补丁列表，
// 由本着色器就地拷贝。仅移动相机的帧入队零个补丁，从而真正实现“每帧 0 字节”上传。
// ---------------------------------------------------------------------------

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

struct ScatterPatch {
    uint dst_offset;
    uint src_offset;
    uint len;
    uint _pad;
};

typealias PatchPtr = Ptr<ScatterPatch, Access.Read, AddressSpace.Device>;
typealias WordPtr = Ptr<uint4, Access.ReadWrite, AddressSpace.Device>;

// 每个补丁分配一个工作组：组内 64 个线程协作完成拷贝。
// 若每个补丁仅用单线程，会将数兆字节的上传串行化到单个 SM 的一条通道上，
// 完整场景下会耗费数百毫秒。
[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint3 lid_v : SV_GroupThreadID) {
    uint patch_index = gid.x;
    if (patch_index >= pc.prim_count) {
        return;
    }
    ScatterPatch sp = PatchPtr(pc.scratch_bda)[patch_index];
    WordPtr dst = WordPtr(pc.scratch_bda2);
    WordPtr src = WordPtr(pc.scratch_bda3);

    // 按 16 字节粒度拷贝：两端均已约定 16B 对齐（池偏移 64B 对齐，环偏移 16B 对齐）。
    uint words = sp.len >> 4;
    uint d = sp.dst_offset >> 4;
    uint s = sp.src_offset >> 4;

    // 整个工作组协作遍历并拷贝该补丁。
    uint lid = lid_v.x;
    for (uint k = lid; k < words; k += 64u) {
        dst[d + k] = src[s + k];
    }
}
