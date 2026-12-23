// ---------------------------------------------------------------------------
// GPU MTSDF 生成（Slang 迁移版）。
//
// 通过三次调度将光栅化覆盖率位图直接转为有向距离场，全程不经过 CPU：
//
//   Pass 0 (h)   ：沿 X 方向计算“到外部”和“到内部”的 1D 平方距离
//   Pass 1 (v)   ：沿 Y 方向执行同样计算，完成可分离 2D 变换
//   Pass 2 (pack)：确定符号、按 spread 归一化并写入 RGBA8
//
// 1D 变换采用 Felzenszwalb 下包络算法。该算法按行/列天然串行，因此每次调用负责
// 一行（或一列）：对于 64×64 字形仅需 128 次调用各 128 步，在现代队列上开销极低，
// 且关键在于生成结果与 CPU 参考实现逐比特一致，便于测试比对。
//
// 通道策略：距离场同时复制到 R、G、B 三通道。片元着色器的三通道取中值操作成为恒等变换但
// 保持正确性，同时布局也为后续无需修改采样代码即可支持按边分配通道做好准备。
// ---------------------------------------------------------------------------

import common;

[[vk::push_constant]]
ConstantBuffer<PC, Std430DataLayout> pc;

static const float INF = 1.0e20;

typealias F32DevicePtr = Ptr<float, Access.ReadWrite, AddressSpace.Device>;

// 覆盖率按字节打包；通过 u32 视图读取可避免依赖非强制特性集的 8-bit 存储扩展。
uint coverage_at(U32DevicePtr buf, int i) {
    return (buf[i >> 2] >> uint((i & 3) * 8)) & 0xFFu;
}

// 1D 变换暂存区，按允许的最大字形图块尺寸分配。
groupshared float s_f[1024];
groupshared float s_d[1024];
groupshared int s_v[1024];
groupshared float s_z[1025];

void edt_1d(int n) {
    // s_f 存放采样值；s_d 接收平方距离。
    int k = 0;
    s_v[0] = 0;
    s_z[0] = -INF;
    s_z[1] = INF;
    for (int q = 1; q < n; ++q) {
        float fq = s_f[q] + float(q * q);
        while (true) {
            int p = s_v[k];
            float fp = s_f[p] + float(p * p);
            float s = (fq - fp) / (2.0 * float(q) - 2.0 * float(p));
            if (s <= s_z[k]) {
                if (k == 0) {
                    s_v[0] = q;
                    s_z[0] = -INF;
                    s_z[1] = INF;
                    break;
                }
                k -= 1;
                continue;
            }
            k += 1;
            s_v[k] = q;
            s_z[k] = s;
            s_z[k + 1] = INF;
            break;
        }
    }
    k = 0;
    for (int q = 0; q < n; ++q) {
        while (s_z[k + 1] < float(q)) {
            k += 1;
        }
        int p = s_v[k];
        float dq = float(q) - float(p);
        s_d[q] = dq * dq + s_f[p];
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void main(uint3 gid : SV_GroupID) {
    int width = int(pc.prim_count);
    int height = int(pc.block_count);
    int pass_id = int(pc.aux);
    uint spread_q8 = pc.digit;

    U32DevicePtr coverage = U32DevicePtr(pc.scratch_bda);
    // 每纹素两个 float：到外部的平方距离、到内部的平方距离。
    F32DevicePtr temp = F32DevicePtr(pc.scratch_bda2);
    U32DevicePtr out_pack = U32DevicePtr(pc.scratch_bda3);

    if (pass_id == 0) {
        // 水平 Pass：每次调用处理一行。
        int y = int(gid.x);
        if (y >= height) {
            return;
        }
        for (int pair = 0; pair < 2; ++pair) {
            bool want_inside = (pair == 1);
            for (int x = 0; x < width; ++x) {
                bool inside = coverage_at(coverage, y * width + x) >= 128u;
                bool seed = want_inside ? inside : !inside;
                s_f[x] = seed ? 0.0 : INF;
            }
            edt_1d(width);
            for (int x = 0; x < width; ++x) {
                temp[(y * width + x) * 2 + pair] = s_d[x];
            }
        }
    } else if (pass_id == 1) {
        // 垂直 Pass：每次调用处理一列。
        int x = int(gid.x);
        if (x >= width) {
            return;
        }
        for (int pair = 0; pair < 2; ++pair) {
            for (int y = 0; y < height; ++y) {
                s_f[y] = temp[(y * width + x) * 2 + pair];
            }
            edt_1d(height);
            for (int y = 0; y < height; ++y) {
                temp[(y * width + x) * 2 + pair] = s_d[y];
            }
        }
    } else {
        // 打包 Pass：每次调用处理一个纹素。
        int i = int(gid.x);
        if (i >= width * height) {
            return;
        }
        bool inside = coverage_at(coverage, i) >= 128u;
        float d_out = sqrt(temp[i * 2 + 0]);
        float d_in = sqrt(temp[i * 2 + 1]);
        float signed_dist = inside ? -d_out : d_in;
        float spread = float(spread_q8) / 256.0;
        float value = clamp(0.5 - signed_dist / (2.0 * spread), 0.0, 1.0);
        uint v = uint(value * 255.0 + 0.5);
        uint alpha = coverage_at(coverage, i);
        out_pack[i] = v | (v << 8) | (v << 16) | (alpha << 24);
    }
}
