# ADR 0082: 显存资源只读盘点（L1/L2）、双层 `debug_label` 与零拷贝预览 / 非阻塞离屏读回

## 状态

已采纳（2026-12-08）；决策 3 由 ADR-0116 追加内部瞬态 RT 限定注记（2026-12-14）

## 背景

ADR-0080 为 `unbound-ui` 建立了 `GpuMemoryLedger` 12 类标量分类账、TLSF 块级拓扑快照（`TlsfTopologySnapshot`）与纯 CPU 单帧渲染解剖（`FrameCaptureSnapshot`），但在面向实际显存泄漏排查、图集碎片审计与 DevTools 纹理检视器（VRAM Inspector）落地时仍存在四项关键缺口：

1. **分类账仅有标量总和，缺乏逐页/逐资源与装箱子项明细**：`GpuMemoryLedger` 仅汇报 12 个分类的总字节数，开发者无法得知某分类具体驻留了哪些页或外部纹理、各自的像素格式与真实对齐分配字节（`VkMemoryRequirements::size`），更无法展开查看 `GlyphAtlas`、`IconAtlas`、`TileAtlasPool` 或 `Bc7AssetPool` 页内的子项装箱矩形与占用率。
2. **`staging_bytes` 缺少细粒度归因，且延迟回收 Staging 未完整入账**：部分子系统（`TileAtlasManager`、`Bc7AtlasManager`、`VideoSurfaceManager`）在生命周期内持有待回收的 `deferred_staging` 缓冲区；若不拆出 `VramStagingBreakdown` 五路细分并将延迟释放队列精确入账，调试器将漏报临时传输峰值。
3. **底层 GPU 纹理与句柄描述符缺少可读 `debug_label`，且受 `Copy` 约束限制**：`ManagedExternalTextureDesc` 与 `ViewportRenderPassDesc` 均为严格 `Copy` 类型，直接塞入 `String` 或 `Arc<str>` 会破坏现有 ABI 与大量调用点；但缺少可读命名时，DevTools 只能展示冰冷的槽位号与整数句柄。
4. **纹理导出与像素吸管需要读回，但运行时纹理不应强加 `TRANSFER_SRC`**：为全部运行时纹理默认附加 `VK_IMAGE_USAGE_TRANSFER_SRC_BIT` 可能在某些移动/平铺架构（TBDR）或压缩格式上禁用隐式压缩或增加驱动开销；同时在渲染主循环内调用 `vkDeviceWaitIdle` 做同步读回会直接卡顿掉帧。

## 决策

### 1. L1/L2 分级只读显存盘点与 `GpuMemoryLedger` 严格对齐

- 保持 `GpuMemoryLedger` 现有 12 个核心字段向后完全兼容，不破坏现有遥测与基线 Diff 契约。
- 在 `unbound-gpu::vram_inventory` 新增 `VramCategory`（12 类与 `GpuMemoryLedger` 一一对应）、`VramResourceKind`、`VramResourceSummary`、`VramSubItem`、`VramStagingBreakdown`、`VramBudgetSummary` 与 `GpuVramInventorySnapshot`：
  - **L1 全局摘要**：包含 12 类分类账、`pipeline_internal_bytes`、5 路 `staging_breakdown`（含 `deferred_staging`）、`budget` 摘要以及全部显存资源/图集页的头信息列表 `resources: Vec<VramResourceSummary>`（含编码 `id`、`kind`、`category`、`debug_label`、`format`、`width`/`height`、`allocation_bytes`、`estimated_bytes`、`bindless_slot`、`occupancy_ratio`、`sub_item_count`、`previewable`、`unsampleable_reason`、`generation`），**严禁在 L1 携带子项数组**。
  - **L2 按需子项明细**：仅当 DevTools 或控制面针对指定 `resource_id` 发起检视请求时，按需采集 `Vec<VramSubItem>`（含 `label`、`pixel_rect`、`uv_rect`、`bytes`、`meta`）；其中 `GlyphAtlas` 与 `IconAtlas` 由 `unbound-text` / `unbound-icons` 分别暴露只读 `packing_snapshot_*` 接口，`TileAtlasPool` / `AssetHub` / `Bc7AssetPool` 由 `unbound-app` 暴露按槽位/层号查询的只读装箱子项接口。
- 为 `AtlasTexture`、`TileAtlasManager`、`Bc7AtlasManager`、`ExternalTextureManager`、`VideoSurfaceManager`、`Viewport3DManager`、`BackdropBlur`（`BlurTargets`/`BackdropScratch`）、`Swapchain`（显式标记 `is_estimated = true`）、`PersistentPool`（复用 `export_topology_into`）、`TransientRing` 与 `Staging` 补齐只读枚举与精确 `requirements.size` 记录，并通过单元测试严格校验 L1 分类字节求和与 `GpuMemoryLedger` 12 类字段完全一致。

### 2. 双层非侵入式 `debug_label` 命名契约

- 严禁破坏 `ManagedExternalTextureDesc` 与 `ViewportRenderPassDesc` 的 `Copy` 约束。
- **句柄侧旁路表（`unbound-app`）**：在 `AssetHub` 与 `TileAtlasPool` 内部维护 `FxHashMap<Handle, Arc<str>>` 旁路表，新增 `set_external_texture_label`、`set_video_surface_label`、`set_asset_label`、`TileAtlasPool::set_tile_label` 以及 `*_labeled` 便捷构造入口，并在句柄释放时自动清理；同时提供 `slot_debug_label(slot)` 供运行时反查。
- **底层 GPU 带标签上传入口（`unbound-gpu`）**：在 `Renderer` 新增 `upload_external_texture_labeled(desc, data, debug_label)`，将可选调试标签存放在 `ExternalTextureManager` 内部托管记录而非 `Copy` 的 `ManagedExternalTextureDesc` 上，空字符串归一化为 `None` 并与无标签 `upload_external_texture` 路径保持完全兼容，L1 快照直接透出该 `debug_label`。
- **载荷与通道特征扩展**：在 `CompressedTexturePayload` 新增 `debug_label: Option<String>` 与 `with_debug_label` / `debug_label()`（提交到 `AssetHub` 时自动同步写入 `asset_labels` 旁路表）；在 `CustomViewportPass` trait 新增默认返回 `None` 的 `debug_label(&self) -> Option<&str>` 方法，由 `Viewport3DManager` 自动同步至 `Viewport3DInfo`。

### 3. `IMAGE_FLAG_LINEAR_SOURCE` 着色器扩展与零改动运行时 `ImageUsageFlags` 的非阻塞离屏读回

- 在 `shaders/common.glsl` 与 `data.rs` 新增 `IMAGE_FLAG_LINEAR_SOURCE = 1 << 12`，并在 `uber.frag` 的 `PRIM_IMAGE` 分支对 RGB 与 Alpha 跳过 `srgb_to_linear` 转换，确保线性格式纹理在预览或离屏 Blit 时保持原始数值而不被二次伽马解码。
- **显存格式判定单一真源与真实 `vk::Format` 暴露**：
  - 在 `unbound-gpu::vram_inventory` 提供并重导出 `vram_format_is_single_channel_r8(fmt: &str) -> bool`（精确匹配单通道 `R8` / `R8_*`，严格排除 `R8G8*` / `R8G8B8A8_*` 等多通道格式）与 `vram_format_needs_linear_source(fmt: &str) -> bool`（单通道 `R8_*`、浮点/HDR `*SFLOAT` / `*UFLOAT` 以及硬件采样已转线性的 `*_SRGB` 返回 `true`；承载 sRGB 编码色彩的 `R8G8B8A8_UNORM`、`B8G8R8A8_UNORM`、`BC7_UNORM_BLOCK` 返回 `false`），供上层 DevTools 与读回路径统一消费，禁止各层散落手写字符串子串判断。
  - `ExternalTexture` 在 L1 快照中的 `format` 字段必须输出托管纹理的真实 `vk::Format` 规范名（如 `R8G8B8A8_UNORM`、`B8G8R8A8_UNORM`、`R16G16B16A16_SFLOAT`、`R32_SFLOAT`），禁止硬编码为 `"R8G8B8A8_UNORM"`。
- **视频表面逐帧内容代次（`content_generation`）**：
  - `VideoSurfaceManager` 为每个活跃视频表面维护单调递增的 `content_generation: u64`，每次成功上传或转码有效视频帧时递增（失败上传不虚增），并统一接入 `vram_inventory_snapshot` 与 `vram_resource_generation` 返回，确保同分辨率连续播放时显存预览与读回缓存能可靠识别内容变更而非误判为静态未变。
- **零拷贝预览与非阻塞读回分离**：
  - DevTools UI 纹理缩略图直接复用现有 Bindless 纹理槽与 UV 矩形进行零拷贝 GPU 采样渲染，不产生额外读回缓冲。
  - 当用户主动请求导出 PNG 或像素吸管读回时，`Renderer::submit_texture_readback` 通过轻量离屏采样 Blit（复用 `Pipelines::graphics_for_format(..., vk::Format::R8G8B8A8_UNORM)`，支持整页或裁切区域、`ImageChannelMask`、`IMAGE_FLAG_DISABLE_ALPHA`、`IMAGE_FLAG_LINEAR_SOURCE` 与 `IMAGE_FLAG_ROTATE_CCW90`）绘制到临时 `RGBA8_UNORM`（`COLOR_ATTACHMENT | TRANSFER_SRC`）目标，随后执行 `cmd_copy_image_to_buffer` 拷贝至临时 host-visible staging buffer，提交独立围栏并立即返回 `TextureReadbackJob`；调用方通过非阻塞 `Renderer::poll_texture_readback`（`vkGetFenceStatus`）轮询回收像素与临时 GPU 资源。
  - 全程**零改动**运行时业务纹理、图集页与外部/视频纹理的 `ImageUsageFlags`，且对于不可直接采样的资源（如 `Depth`、`Swapchain`、Linear Staging Buffer）在 L1 快照中诚实标注 `previewable = false` 与 `VramUnsampleableReason`。
  - **ADR-0116 显式限定注记**：为支撑内置渲染管线帧调试器在 `Inspect` 单帧精确截存深度与模糊中间目标，显式限定允许仅对引擎内部 3 类瞬态渲染目标（`DepthAttachment`、`CustomViewport` 深度图、`BlurTargets`）追加 `VK_IMAGE_USAGE_TRANSFER_SRC_BIT`，且仅在 `Inspect` 单帧对应 Pass `end_rendering` 后即时执行截存拷贝；业务纹理与全部图集（`GlyphAtlas`/`IconAtlas`/`TileAtlasPool`/`Bc7AssetPool`）及外部/视频纹理继续严守零改动 `ImageUsageFlags` 红线，平台 Swapchain 缺少 `TRANSFER_SRC` 时改由 `Inspect` 单帧临时离屏 Color 镜像 + `cmd_blit_image` 兜底。

## 备选方案对比

- **方案 A：每帧在 L1 快照内全量打包所有图集子项矩形与标签**
  - 否决原因：重型工作台场景下字形与瓦片子项可达数千至上万条，每帧克隆导出会造成显著 CPU 与内存分配抖动；L1/L2 分级按需采集可将常态开销控制在常数级别。
- **方案 B：破坏 `ManagedExternalTextureDesc` 与 `ViewportRenderPassDesc` 的 `Copy` 约束以直接内嵌 `String`**
  - 否决原因：大量现有控件与多窗录制代码依赖其 `Copy` 语义，破坏该约束会导致大面积级联修改且增加帧内克隆成本；旁路表 + trait 默认方法在零破坏的前提下实现了同等命名能力。
- **方案 C：为全部运行时 `VkImage` 附加 `TRANSFER_SRC` 并使用同步 `vkDeviceWaitIdle` 读回**
  - 否决原因：全局附加 `TRANSFER_SRC` 可能影响驱动对渲染目标或压缩纹理的布局优化，而同步等空闲会直接导致主渲染线程掉帧；离屏采样 Blit + 独立围栏非阻塞轮询兼顾了零运行时侵入、格式统一与像素精确性。

## 权衡与后果

- **正面**：
  - L1 快照与 `GpuMemoryLedger` 12 类字段严格对齐，为上层 DevTools UI 与 Control Plane 提供单一可信数据源。
  - L2 子项盘点、双层 `debug_label` 与零拷贝预览共同构成完整的可观测性底座，且对未开启 DevTools 的常态帧保持零额外 GPU 读回与零纹理用途污染。
  - `IMAGE_FLAG_LINEAR_SOURCE` 使 R8/线性数据纹理的预览与读回免受错误 sRGB 解码失真。
- **约束**：
  - 交换链（`Swapchain`）图像在不同平台与合成器下不一定暴露独立显存分配句柄，其字节数仍通过尺寸、格式与图像数估算并显式标注 `is_estimated = true`。
  - 非阻塞离屏读回在请求发起后需等待目标 GPU 围栏就绪（通常 1–2 帧），调用方应通过 `poll_texture_readback` 异步消费结果。

## VRAM 治理校准（2026-12-13，#1581 / #1585）

1. **运行时移除 `AtlasPage` 冗余 `TRANSFER_SRC_BIT`**：
   - 与本 ADR 决策 3 保持一致，默认运行时 `AtlasPage` 仅携带 `TRANSFER_DST | SAMPLED`，不再默认附加 `VK_IMAGE_USAGE_TRANSFER_SRC_BIT`，以恢复硬件隐式显存压缩（DCC / CCS / AFBC）；
   - `atlas-readback` 像素回读单测与调试路径通过 `cfg(test)` / 调试标志隔离启用 `TRANSFER_SRC_BIT`，运行时 DevTools 纹理导出与吸管继续严格走 `Renderer::submit_texture_readback` 的离屏采样 Blit 路径（零运行时 `ImageUsageFlags` 侵入）。
2. **异步 Staging 环与离屏目标懒分配账本校准**：
   - `ExternalTextureManager` 与 `AtlasSet` 迁入帧初主命令缓冲区异步 Staging 环后，`VramStagingBreakdown::core_staging_bytes` 合并统计 `Renderer.staging` 与 `ExternalTextureManager` 异步 Staging 环，`atlas_staging_bytes` 统计 `AtlasSet` 异步 Staging 环，`deferred_staging_bytes` 同步汇总五路延迟销毁 Staging 缓冲，维持 `staging_breakdown.total_bytes() == ledger.staging_bytes` 严格恒等式；
   - 窗口模式 `Renderer.target` 改为 `Option<RenderTarget>` 懒分配，未分配时 `pipeline_internal_bytes` 中离屏主目标占用为 `0`；当调用方在上传外部纹理/图集后立即发起 `submit_texture_readback`（尚未执行主帧渲染）时，读回命令缓冲区会在采样 Blit 前以一次性延迟回收 Staging 刷入排队中的异步像素上传，确保零 `end_single_time` 且读回像素准确。

## 2026-12-22 修订注记（单实例按需 `DepthAttachment` 与低水位 Staging）

1. **`DepthAttachment` 单实例共享与按需 `TRANSFER_SRC`**：
   - `Renderer` 的深度附件收口为单实例共享 `D32_SFLOAT`（保持完整深度精度，零 `z-order` / 3D 视口回归）；
   - 默认运行态移除 `VK_IMAGE_USAGE_TRANSFER_SRC_BIT`，仅在 DevTools `Inspect` 抓帧激活时按需重建/切换带 `TRANSFER_SRC` 的附件，退出 `Inspect` 后恢复默认并在延迟销毁队列中回收旧附件。
2. **Staging 低水位收口与账本恒等式**：
   - `DEFAULT_MIN_RESIDENT_BYTES` 由 `2 MiB` 收口至 `256 KiB`（并保留完全空闲后缩容至极小保底或 `0` 的能力）；
   - 严格守住 `staging_breakdown.total_bytes() == ledger.staging_bytes` 恒等式。
3. **阶梯图集页（`512`/`1024`）扩容期 `TRANSFER_SRC` 校准**：
   - 对于尚未达到上限 `2048` 的可变尺寸图集页（`512`/`1024`），创建时附带 `VK_IMAGE_USAGE_TRANSFER_SRC_BIT`，以确保生产运行态触发 `512 → 1024 → 2048` 阶梯扩容时可通过 GPU-to-GPU 拷贝无损保留既有像素；
   - 一旦扩容至满尺上限 `2048`，默认运行态（非读回/非测试模式）不再附带 `TRANSFER_SRC`，继续恢复硬件隐式色彩压缩（DCC / CCS / AFBC）。
   - `AtlasSet::enqueue_upload_batch` 仅预分配未分配页，将既有页的扩容替换统一延迟至持有命令缓冲区的 `record_pending_uploads_inner` 阶段，确保每次扩容必录制 `record_copy_preserve`。
4. **未分类差值口径修正、多窗口聚合、`DepthAttachment` 子分配与 `trim_staging()`（#2727）**：
   - `VramBudgetSummary::uncategorized_delta_bytes` 统一由 `compute_uncategorized_delta_bytes(driver_usage, tracked_total, pipeline_internal)` 计算，避免管线内部缓冲落入未分类黑洞；
   - 新增 `aggregate_vram_inventory_snapshots` 与 `Renderer::vram_inventory_snapshot_aggregated`，聚合同一 `VkDevice` 下多窗口 `Renderer`（含 DevTools 窗口）的显存账本并对共享 `Arc<AtlasSet>` 按指针去重；
   - `DepthAttachment` 显存分配与销毁切换至 `Gpu::allocate_image_memory` / `Gpu::free_suballocation`（块式 `SubAllocator`）；
   - 暴露 `Renderer::trim_staging()` 作为空闲态主动收缩钩子，将超出保底水位的暂存/瞬态缓冲裁剪至基线并走延迟销毁。
