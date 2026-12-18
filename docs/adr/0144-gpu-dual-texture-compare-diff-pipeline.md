# ADR-0144: GPU 双纹理视觉对比与像素差值管线

- **状态**：已接受（Accepted）
- **日期**：2026-12-18
- **关联工单**：`#2185`（子工单 `#2186`、`#2187`、`#2188`、`#2189`）
- **关联 ADR**：
  - **承接与演进**：64B `GpuInspectorParams` 帧级 BDA 扩展检视管线、外部托管纹理与视频表面统一 Bindless 采样架构
  - **重申与延续**：`128B PushConstants` 零扩容红线、帧级槽位独立世代同步与零新增 RenderPass 约束

---

## 1. 背景与动机

`PRIM_IMAGE` 片元管线此前仅支持单 Bindless 纹理采样与单源 64B `GpuInspectorParams` 检视，缺乏零拷贝双纹理实时对比能力。当桌面框架使用者需要构建静图、HDR 浮点纹理、动图或 60fps 视频帧的并排卷帘（Wipe）、洋葱皮混合（Blend）、闪烁（Blink）、棋盘格（Checkerboard）与像素差值热力图（Diff）检视界面时，若退回 CPU/SIMD 离屏合成或额外 `CustomViewportPass` 离屏渲染目标，会带来显著的显存分配、像素回读拷贝与帧率损耗，难以满足 60fps+ 低延迟交互与跨媒体态实时对比需求。

因此决定沿用 `GpuInspectorParams` 已验证的帧级 BDA 扩展范式，在零新增 RenderPass、零 `128B PushConstants` 扩容的前提下，直接于主图形片元管线与爆炸视图片元管线内提供统一的 GPU 双纹理对比差值能力。

---

## 2. 已决方案

### 2.1 64B `GpuCompareDiffParams` ABI 契约与 `scratch_bda4` 通道

- **按位正交标志位与载荷索引槽**：
  - 新增 `IMAGE_FLAG_COMPARE_DIFF: u32 = 1 << 16`，与 `IMAGE_FLAG_INSPECTOR_PARAMS`（第 12 位）、`IMAGE_FLAG_SUBRECT_TILE`（第 14 位）及 `IMAGE_FLAG_EXTENDED_INSPECTOR`（第 15 位）100% 正交共存。
  - 在 `GpuPayload` 空闲的 `_reserved[2]`（着色器侧 `pl.pad2`）存放 `compare_diff_idx`，通过 `GpuPayload::with_compare_diff_idx`、`image_has_compare_diff` 与 `image_compare_diff_idx` 访问，不触碰 `_reserved[0]` / `_reserved[1]` 或既有图像属性字段。
- **64 字节 `std430` 镜像结构体**：
  - `#[repr(C, align(16))] pub struct GpuCompareDiffParams` 经编译期断言与单元测试锁死 `size_of == 64`、`align_of == 16`，字段偏移依次为：`second_texture_slot`（0）、`mode`（4）、`diff_op`（8）、`color_map`（12）、`second_uv0`（16）、`second_uv1`（24）、`align_offset_uv`（32）、`gain`（40）、`split_or_alpha`（44）、`threshold`（48）、`checker_size`（52）、`channel_mode`（56）、`flags`（60）。
- **帧级 BDA 槽位分配（`PushConstants::scratch_bda4`，偏移 112）**：
  - `PushConstants` 严格维持 `128B` 零扩容；图形 Pass（`uber` 与 `exploded_uber`）中完全空闲的 `scratch_bda4`（偏移 112）承载本帧 `GpuCompareDiffParams` 物理设备地址，`scratch_bda5`（偏移 120）继续承载 `GpuInspectorParams`，计算 Pass 对 `scratch_bda4` 的既有语义不受影响。
  - `FrameContext` 复刻 `inspector_params` 每帧槽位独立世代追踪机制，提供 `write_compare_diff_params`、`push_compare_diff_params`、`clear_compare_diff_params` 与 `compare_diff_params_address_for_slot` 接口；参数表为空时返回设备地址 `0`。

### 2.2 数学语义、副源越界零值守卫与自适应色彩口径

- **5 档对比模式**：`Wipe`（支持水平/垂直分割）、`Blend`（洋葱皮线性叠加）、`Blink`（相位切换）、`Checkerboard`（像素级棋盘格交错）与 `Diff`（像素差值可视化）。
- **5 档差值算子 × 4 档视觉映射 × 7 态通道隔离**：
  - 差值算子覆盖 `Signed`（支持 `A-B` / `B-A` 方向切换）、`Abs`、`Squared`、`RelAbs` 与 `Tolerance`；
  - 视觉映射覆盖 `Grayscale`、`PosNeg`（默认绿/红与 `colorblind_safe` 蓝/橙双极）、`Turbo`（6 阶多项式感知平滑热力图）与 `FalseColorLog`（HDR 对数假彩）；
  - 通道隔离复用 7 态 `HdrChannelMode`，遵循「先通道掩码再求差」顺序；独立 Alpha 差异可叠加棋盘格背景；差值增益支持 `[0, +8] EV`（`2^EV`）。
- **副源越界 UV 透明零值守卫**：副源坐标经 `second_uv0` / `second_uv1` 与 `align_offset_uv` 变换后，任一分量超出 `[0.0, 1.0]` 或非有限时直接返回透明零值 `vec4(0.0)`，禁止边缘钳制伪差异。
- **自适应色彩空间口径**：双 8-bit SDR 源默认在感知 sRGB 码值空间计算差值（1 LSB 对应 `1/255`），并支持显式切换线性空间；当任一源为线性浮点/HDR 纹理或启用 `linear_diff_space` 时，双源统一在线性浮点空间完成差值计算后衔接同一套 `HdrInspectorParams` 管线。
- **CPU 参考求值器与 `<= 2 LSB` 回归基线**：`unbound_gpu::evaluate_compare_texels` 提供与片元着色器数学等价的纯函数参考求值器，作为软光栅与 GPU 离屏回读逐像素 `<= 2 LSB` 精度回归测试的唯一真值基线。

### 2.3 `CompareSecondarySource` 统一副源绑定与全链路场景同步

- **统一副源枚举（`unbound-app`）**：
  - 新增 `CompareSecondarySource::{ExternalTexture(ExternalTextureHandle), VideoSurface(VideoSurfaceHandle)}` 与 `CompareDiffBinding { secondary, params }`；
  - `ExternalTextureDesc` 与 `VideoSurfaceDesc` 对称新增 `compare_diff: Option<CompareDiffBinding>` 字段及 `.with_compare_diff(secondary, params)` / `.compare_diff(binding)` 链式 builder，单条片元管线无缝覆盖静图 vs 静图、静图 vs 视频、视频 vs 静图及双视频跨态对比。
- **发射期安全降级与线性源自动提升**：
  - 场景发射阶段将 `CompareSecondarySource` 统一解析为 Bindless `second_texture_slot: u32`（副源为视频表面时同步标记可见以防离屏 LRU 驱逐）；
  - 副源句柄无效、首帧未上传、被驱逐或已释放时安全降级跳过 `IMAGE_FLAG_COMPARE_DIFF`，确保零 panic、零野槽位引用；
  - 主源或副源任一为线性浮点纹理时自动标注对应线性源标志并提升 `linear_diff_space = true`。
- **脏区同步、多宿主与 Facade 透传**：
  - `AppRuntime` 与 `unbound-ui` 均独立追踪 `previous_compare_diff_params`，对比参数变更触发 `aux_changed` 与整帧重绘（`damage_rect = None`），副源外部纹理就地更新时同步并入局部脏区；参数表清空时通过 `sync_scene_compare_diff_params` 调用 `clear_compare_diff_params` 防止跨帧残留。
  - 主窗口运行器、多窗协调器、离屏测试宿主、`unbound-agent::OffscreenPixelSource`（`render_with_compare_diff`）与 `unbound-ui::UiCanvas`（`image_with_compare_diff` / `push_compare_diff_params` / `ViewBuilder::push_with_compare_diff`）全链路对称透传并重新导出全部公开类型。

---

## 3. 硬约束与不变量

1. **`128B PushConstants` 零扩容**：`scratch_bda4`（偏移 112）仅在图形 Pass（`uber`、`exploded_uber`）承载对比参数 BDA，绝不干扰计算 Pass 的既有槽位语义。
2. **64B ABI 锁死**：`size_of::<GpuCompareDiffParams>() == 64`、`align_of == 16`，与着色器 `std430` 结构体逐字段偏移严格一致。
3. **标志位 100% 正交**：`IMAGE_FLAG_COMPARE_DIFF (1 << 16)` 与 `IMAGE_FLAG_EXTENDED_INSPECTOR (1 << 15)`、`IMAGE_FLAG_SUBRECT_TILE (1 << 14)`、`IMAGE_FLAG_INSPECTOR_PARAMS (1 << 12)` 互不抢占标志位与 `_reserved` 槽位。
4. **越界 UV 严格零值**：副源采样 UV 超出 `[0.0, 1.0]` 一律返回 `vec4(0.0)`，杜绝边缘钳制伪差异。
5. **零新增 RenderPass 与 `<= 2 LSB` 精度守卫**：不新增离屏 RT 或 Blit Pass，GPU 离屏回读结果相对 `evaluate_compare_texels` 逐像素误差不超过 `2 LSB`。

---

## 4. 已否决方案及原因

| 淘汰方案 | 否决原因 |
|---|---|
| 通过 `CustomViewportPass` 独立离屏 RT + Blit Pass 合成双纹理对比 | 每帧引入独立渲染目标分配、内存屏障与额外 Blit Pass 开销，对 2D 双纹理像素对比过重。 |
| 应用层 CPU/SIMD 离屏合成差值图像再回传纹理 | 无法满足 60fps 实时视频与高分辨率 HDR 浮点纹理零拷贝对比，破坏 Bindless 零拷贝架构。 |
| 将 `PushConstants` 扩容至超过 128B 或复用 `scratch_bda5` | 突破 Vulkan 最小 PushConstant 上限保证，或与 `GpuInspectorParams` 冲突破坏正交共存不变量。 |
| 首期纳入 PSNR / SSIM / 全图直方图回读与 `DeltaE 2000` | 需引入额外 Compute Reduce Pass 与 GPU→CPU 回读链路，过度膨胀首期管线复杂度，留作后续增量。 |
| 强制全场景仅在线性空间求差 | 会导致双 8-bit SDR 暗部 1 LSB 码值差异在感知端被压扁失真，因此保留默认 sRGB 码值口径并由 `linear_diff_space` 切换。 |

---

## 5. 后果与影响

- **正面后果**：
  - 上层应用无需编写自定义着色器或离屏 Pass，即可通过 `ExternalTextureDesc::with_compare_diff`、`VideoSurfaceDesc::with_compare_diff` 或 `UiCanvas::image_with_compare_diff` 获得 60fps 零拷贝跨媒体态双纹理对比与像素差值能力；
  - 与既有 64B `HdrInspectorParams` 及子区平铺机制完全正交，可任意组合；
  - 统一的 CPU 参考求值器 `evaluate_compare_texels` 为软光栅与云端 CI 提供可复现的逐像素精度守卫。
- **兼容性与迁移成本**：
  - 纯增量扩展，无破坏性 API 移除；采用 `ExternalTextureDesc::new` / `VideoSurfaceDesc::new` 的既有调用方零改动兼容，详见 `docs/migrations/2026-12-18-gpu-dual-texture-compare-diff-pipeline.md`。
