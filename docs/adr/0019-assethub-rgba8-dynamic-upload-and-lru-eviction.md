# ADR-0019：`AssetHub` RGBA8 原始像素动态上传与显式/LRU 回收

- **状态**：已采纳（对应 `GAP-UI-001`）
- **影响 crate**：`unbound-asset`、`unbound-gpu`、`unbound-app`

## 背景

`crates/unbound-app/src/assets.rs` 目前仅暴露 `request_png(Vec<u8>)` 与 `request_font(Vec<u8>)`，依赖内置 PNG 解码线程。而 下游资产应用 等媒体工作台已在应用侧完成并发解码（JPEG/WebP/AVIF/缩略图块缓存/画布 520px 瓦片），直接持有内存中的 RGBA8 像素缓冲区。若强行重新编码为 PNG 再交给 `AssetHub`，会带来不可接受的 CPU/内存浪费。

另一方面，`crates/unbound-gpu/src/atlas.rs` 已有 `AtlasUpload` 与 `PAGE_SIZE = 2048` 的 RGBA8 图集页，且 `crates/unbound-gpu/src/pipeline.rs` 已有 `ExternalTextureSlots` 与 `bind_external_texture` / `unbind_external_texture`。

## 决策

1. **新增零重新编码上传入口**：
   - 在 `AssetHub` 新增：
     ```rust
     pub fn upload_rgba8(
         &mut self,
         width: u32,
         height: u32,
         stride_bytes: u32,
         pixels: std::sync::Arc<[u8]>,
     ) -> Result<AssetId, AssetUploadError>;
     ```
   - 严格校验 `width > 0 && height > 0`、`stride_bytes >= width * 4` 及 `pixels.len() >= stride_bytes as usize * height as usize`，不满足则返回强类型 `AssetUploadError`。
2. **双路存储策略（统一 `AssetId` 寻址）**：
   - 尺寸 `<= 512 × 512` 且图集页有空位：打包进 RGBA8 `AtlasKind::Rgba8` 图集页，产出 `AtlasUpload` 走现有 `take_uploads()`；
   - 尺寸 `> 512 × 512` 或单张超页宽：分配 `ExternalTextureSlots` 槽位，产出独立外部纹理上传指令，避免大图打爆共享图集页。
3. **显式释放 + 预算制 LRU 回收**：
   - 新增 `pub fn release_asset(&mut self, id: AssetId) -> bool`：立即回收句柄与对应图集槽/外部纹理槽，并将旧图集页在空页或碎片率超阈值时整体重置复用；
   - 新增 `pub fn touch_asset(&mut self, id: AssetId, frame_index: u64)` 与 `pub fn evict_lru_to_budget(&mut self, max_bytes: usize) -> Vec<AssetId>`，保证大目录滚动或深缩放画布下显存占用有严格上界。

## 后果

- 下游资产应用 的文件浏览缩略图与单图查看器可直接零拷贝对接 `AssetHub`；
- 为 `ADR-0020`（瓦片金字塔渲染）提供统一的 `AssetId` 纹理驻留与回收底座。

## 实现修订（2026-11-21）

交接补丁集落地后，本 ADR 决策中的部分 API 名与最终实现不一致；以代码为准的对照如下。

| 决策稿写法 | 实际 API（`unbound-app`） |
| :--- | :--- |
| `AssetHub::upload_rgba8` | `AssetHub::upload_external_rgba8` / `update_external_rgba8` |
| `AssetHub::release_asset` | `AssetHub::release_external_texture` |
| `AssetId` 寻址 | `ExternalTextureHandle` 寻址（`ExternalTextureState` 状态机 + `ExternalTextureOp` 每帧队列） |

每帧的上传/释放指令由运行器在 `frame_report` 中排空（`AssetHub::commit_external_texture_slot` 回填槽位）。

## VRAM 治理修订（2026-12-13，#1581 / #1585）

为消除多窗口启动显存冗余、全链路重复上传与主渲染线程同步管线停顿，本 ADR 补充并固化以下不变量：

1. **全链路内容寻址去重与 COW 防踩踏**：
   - `AssetHub` 对 PNG、BC7、瓦片及不可变 `ExternalTexture` 基于 128-bit 内容哈希维护共享引用计数，重复提交复用单一物理纹理与 Bindless 槽位；
   - 对共享句柄调用 `update_external_rgba8` / `update_external_bgra8` 时触发写时复制（COW），拆离为独立物理槽位并保护原共享句柄像素不被踩踏；所有引用释放后物理槽位归零。
2. **`ShelfAtlas < 40` 层号硬红线与空页释放**：
   - `ShelfAtlas` 严格受限于层号 `< 40`（禁止越界覆盖 `40..48` 区间内的 `IconAtlas`），满载时安全拒收并在释放后复用空闲槽位；
   - `AtlasTexture` 第 0 页改为按需懒分配，消除冷启动空置 20 MiB（4 MiB R8 + 16 MiB RGBA8），并支持空页释放。
3. **帧初主命令缓冲区异步 Staging 环上传**：
   - `ExternalTextureManager`（`upload_texture*` / `update_*`）与 `AtlasSet::upload_batch`（经 `Renderer::install_atlases` 开启异步模式后）全面移除热路径 `end_single_time` 同步等待，迁入帧初主命令缓冲区 + 按 `frames_in_flight` 分槽的异步 Staging 环；
   - 扩容与缩容退役的旧 Staging 缓冲统一交由 `DeferredDestroyQueue` 在围栏退役后释放，并同步入账至 `GpuMemoryLedger::staging_bytes` 与 `VramStagingBreakdown`。
4. **窗口模式离屏目标懒分配与深度附件异步缩容**：
   - `Renderer::target` 改为 `Option<RenderTarget>`，窗口化路径初始化保持 `None`（仅无头 `render()` / `read_pixels()` 时懒分配），1080p 单窗初始化较基线立省 `>= 18 MiB`；
   - `Renderer::ensure_depth_size` 移除 `gpu.wait_idle()`，对窗口扩缩容退役的旧 `DepthAttachment` 走 `DeferredDestroyQueue` 异步延迟销毁，并在窗口大幅缩小（`>= 2×` 面积滞后阈值）后安全缩容。
