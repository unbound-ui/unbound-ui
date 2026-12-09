# DevTools 显存资源盘点、图集装箱元信息与零拷贝调试预览可行性调研

- **调研日期**：2026-12-09
- **基准提交**：`8d9f767`
- **关联工单**：#969（Research）；归属路线图：#968
- **目标范围**：`crates/unbound-gpu`、`crates/unbound-text`、`crates/unbound-icons`、`crates/unbound-asset`、`crates/unbound-app`

---

## 核心结论摘要

1. **12 类显存资源盘点能力现状**：`GpuMemoryLedger` 已对 12 类互不重叠的显存口径实现汇总统计（`crates/unbound-gpu/src/frame.rs:455-505`），且底层管理器基本持有单页/单资源的物理尺寸、Bindless 槽位与 `allocation_bytes`；但除 `PersistentPool`（已有 `export_topology_into`）与 `TransientRing` 外，其余 9 类纹理/附件管理器均**缺少面向外部的逐页/逐资源只读枚举接口**，且 CPU 侧装箱器（`unbound-text`、`unbound-icons`、`AssetHub`、`TileAtlasPool`、`Bc7AssetPool`）的装箱条目表全部为私有字段，尚未暴露子项矩形与可读调试标签（`debug_label`）。
2. **零拷贝调试预览与通道重映射可行性**：`uber.frag` 的 `PRIM_IMAGE` 分支**已经内建** `ImageChannelMask`（`Rgba`/`Red`/`Green`/`Blue`/`Alpha`/`Luma`）、`IMAGE_FLAG_DISABLE_ALPHA`（RGB 不透明模式）、7 种滤波模式（含 `Nearest` 像素网格放大）及 `PrimType::RoundedRect + FLAG_CHECKERBOARD` 棋盘格背景。RGBA8 图集、TileAtlas、BC7 图集/独立 BC7、ExternalTexture、VideoSurface 输出与 Viewport3D Resolve 均已绑定至 `u_atlas_rgba[0..560]`，可直接零拷贝预览。仅需极小改动即可补齐两大缺口：
   - **R8 字形/图标图集**：当前仅能经由 `PRIM_GLYPH` 采样，会强制叠加 `glyph_alpha` 干粗化/伽马曲线且不支持 `Nearest` 与通道切换；可通过在 `Payload::flags` 空闲位（bits `11..31`）新增 `IMAGE_FLAG_SOURCE_R8` 与 `IMAGE_FLAG_LINEAR_SOURCE`（或将 `R8_UNORM` 视图绑定至临时外部 Bindless 槽位）实现无失真零拷贝预览。
   - **`BackdropScratch` 与 `BlurTargets`**：均具备 `SAMPLED` 用途位，但未绑定 Bindless；且 `BackdropScratch` 在帧内经历多次布局转换（帧末停留在 `TRANSFER_SRC_OPTIMAL`），`BlurTexture` 常驻 `GENERAL` 布局，直接纳入主通道零拷贝采样存在同帧读写冒险与布局不匹配，建议 v1 仅展示精确字节与元信息（或独立抓帧拷贝）。
3. **停靠与独立（Undocked）窗口跨窗共享约束**：停靠模式与主窗口共用同一 `Renderer` 与 Bindless 描述符集，天然零拷贝；独立窗口（`DevToolsWindowSurface`）虽通过 `Arc<Gpu>` **共享同一 `VkDevice` 与图形队列**，但持有**完全独立的 `Renderer`、`Pipelines`（独立 `VkDescriptorSet`）与 `AtlasSet`**，其外部槽位 `48..560` 默认全为占位纹理。基于同 `VkDevice` 特性，可在独立窗口的 `Pipelines` 上预留少量临时预览槽位（Bindless `48..560`），按需绑定主窗口 `vk::ImageView` 实现跨窗零拷贝预览，但必须严格治理主窗口 `DeferredDestroyQueue` 异步回收与独立窗口在飞帧的生命周期同步（防止 `VkImageView` 悬空）。

---

## 一、12 类 `GpuMemoryLedger` 显存资源盘点与元信息缺口

### 1.1 总账结构与硬件预算遥测

- **追踪总账**：`GpuMemoryLedger`（`crates/unbound-gpu/src/frame.rs:455-505`）由 `Renderer::memory_ledger(&self, swapchain_bytes: u64)`（`crates/unbound-gpu/src/frame.rs:2849-2884`）聚合计算，`total_tracked_bytes()`（`frame.rs:491-504`）累加全部 12 个互不重叠字段，并附带 3 个子指标（`persistent_pool_used_bytes`、`quarantined_bytes`、`transient_ring_used_bytes`）。
- **物理显存预算**：`Gpu::query_vram_telemetry(&self, tracked_vram_bytes: u64)`（`crates/unbound-gpu/src/device.rs:2176-2208`）在启用 `VK_EXT_memory_budget` 时实时读取各 `DEVICE_LOCAL` 堆的 `heapBudget` / `heapUsage`，否则回退为物理堆总量与 `tracked_vram_bytes`。

### 1.2 12 类显存资源全量盘点矩阵

| # | Ledger 字段 | 底层 GPU 结构与文件定位 | 像素格式 / 典型尺寸 | Bindless 槽位 / 可采样性 | 当前已暴露元信息 | 关键缺失项（Gap） |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 1 | `glyph_atlas_bytes` | `AtlasSet::r8: AtlasTexture` (`atlas.rs:189,472`)；CPU 装箱：`GlyphAtlas::r8` (`unbound-text/src/atlas.rs:195,644`) + `IconAtlas::r8` (`unbound-icons/src/atlas.rs:185,317`) | `R8_UNORM`，`2048×2048`（4 MiB/页），上限 64 页；`unbound-text` 从 0 页起，`unbound-icons` 占用 `56..64` 页（`unbound-icons/src/atlas.rs:13-15`） | `set=0, binding=0` `u_atlas_r8[0..64]`，可采样（`SAMPLED \| TRANSFER_DST \| TRANSFER_SRC`，`atlas.rs:109-111`） | GPU：`layers()`, `allocated_page_count()`, `vram_bytes()`, `layer_view(layer)`, `binding_generation()`；CPU：`GlyphAtlas::occupancy()/report()`、`IconAtlas::stats()` | ① `AtlasTexture::pages` 私有，无已分配页下标列表（页可稀疏分布）；② `vram_bytes()` 为理论估算值而非 `requirements.size`；③ `GlyphCache` 未暴露 `atlas()` 引用，`GlyphAtlas::slots` 与 `IconAtlas::entries` 均私有，无法枚举子项像素/UV 矩形及图标名称（仅存 `source_hash: u64`）。 |
| 2 | `image_atlas_bytes` | `AtlasSet::rgba: AtlasTexture` (`atlas.rs:474`)；CPU 装箱：`AssetHub::atlas: ShelfAtlas` (`unbound-app/src/assets.rs:202,262`) + `GlyphAtlas::rgba` (`unbound-text/src/atlas.rs:646`) + `IconAtlas::rgba8` (`unbound-icons/src/atlas.rs:318`) | `R8G8B8A8_UNORM`，`2048×2048`（16 MiB/页），上限 48 页（`EXTERNAL_TEXTURE_BASE = 48`，`pipeline.rs:114`）；`AssetHub` 从 0 起，`IconAtlas` 占用 `40..48` 页（`unbound-icons/src/atlas.rs:18-20`） | `set=0, binding=1` `u_atlas_rgba[0..48]`，可采样 | GPU 同 `AtlasTexture`；`AssetHub` 无图集统计导出 | ① 同 R8 页列表与精确 `requirements.size` 缺口；② 3 个 CPU 装箱器共享 48 层且各自私有，无统一按页归属与子项矩形快照接口；③ `AssetHub::residency`（`assets.rs:261`）私有且无 `debug_label`。 |
| 3 | `tile_atlas_bytes` | `TileAtlasManager::pages: HashMap<u32, TileAtlasImage>` (`tile_atlas.rs:843-852,1020-1022`)；CPU：`TileAtlasAllocator<K>` (`tile_atlas.rs:448`) + `TileAtlasPool` (`unbound-app/src/tile_assets.rs:167`) | `R8G8B8A8_UNORM` 或 `R8G8B8A8_SRGB`（`tile_atlas.rs:1063-1069`）；`Standard2080`（4×4=16 格，~16.5 MiB）或 `Large4160`（8×8=64 格，~66 MiB） | `u_atlas_rgba[48..560]`（每页独立 `bindless_slot`），可采样（`SAMPLED \| TRANSFER_DST`） | GPU：`layout()`, `config()`, `page_bindless_slot(id)`, `active_page_count()`, `deferred_destroy_count()`, `vram_bytes()`, `staging_bytes()`；CPU：`page_ids()`, `page_occupied_count(id)`, `locate(k)`, `uv_bounds(k)` | ① `TileAtlasImage` 未记录 `format` 与 `allocation_bytes`；② `vram_bytes()` 为理论值且未计入 `deferred_images`；③ 无逐页列表接口及按页枚举 `owners`（`handle, cell_index, content_w/h, uv_bounds`）接口。 |
| 4 | `bc7_atlas_bytes` | `Bc7AtlasManager`（`bc7_atlas.rs:119-129,303`）含 `pages`（图集页）与 `external_images`（`>512px` 独立 BC7）+ `deferred_images`；CPU：`Bc7AssetPool` (`bc7_assets.rs:150`) 封装 `TieredShelfMultiPageAllocator` (`compressed.rs:576`) | `VK_FORMAT_BC7_UNORM_BLOCK`；图集页 `2048×2048`（4 MiB/页），独立 BC7 按图尺寸分配 | `u_atlas_rgba[48..560]`（页与独立 BC7 各自占用 `bindless_slot`），可采样 | GPU（仅 `pub(crate)`）：`active_page_count()`, `external_image_count()`, `deferred_destroy_count()`, `vram_bytes()`（含 `allocation_bytes` 与 `deferred`）, `staging_bytes()`, `slot_view_and_size(slot)` | ① `bc7_atlas_bytes` 将图集页与独立 BC7 合并统计，无法区分；② GPU 侧无逐页/逐独立纹理清单接口；③ `Bc7AssetPool::entries`（`bc7_assets.rs:159`）与 `page_slots` 私有，无法导出 `AtlasAllocation`（`x, y, w, h, shelf_height, uv_bounds`）与 `pre_rotated_cw90`、`debug_label`。 |
| 5 | `external_texture_bytes` | `ExternalTextureManager::managed: HashMap<u32, ManagedExternalTexture>` (`external_texture.rs:116-124,352`) + `deferred_destroys`；CPU：`AssetHub::external_textures` (`assets.rs:265`) | 恒为 `R8G8B8A8_UNORM`（`external_texture.rs:108-111`），尺寸按图动态分配 | `u_atlas_rgba[48..560]`，可采样（模糊输出槽位另带 `STORAGE` 位：`storage_capable = true`） | GPU（仅 `pub(crate)`）：`active_count()`, `pending_destroys()`, `vram_bytes()`（含 `requirements.size` 与 `deferred`）, `desc(slot)` | ① 无遍历所有已注册 `(slot, desc, storage_capable, allocation_bytes)` 的接口；② 计算模糊输出纹理（`storage_capable = true`）与普通宿主外部纹理混在同一账目中；③ `AssetHub` 无句柄枚举与 `debug_label`。 |
| 6 | `video_surface_bytes` | `VideoSurfaceManager::surfaces: HashMap<u32, VideoSurface>` (`video.rs:508-514,1317`) + `deferred_destroys`；CPU：`unbound-app::video::VideoSurfaceManager` (`unbound-app/src/video.rs:26-128`) | `target_rgba`: `R8G8B8A8_UNORM`；`source_planes`: `NV12` / `P010` / `I420` 原始平面 | `target_rgba` 绑定 `u_atlas_rgba[48..560]`（可采样）；`source_planes` **未绑定 Bindless**（不可在主通道直接预览） | GPU：`active_surface_count()`, `pending_destroys()`, `vram_bytes()`（`target_rgba + source_planes` + `deferred`，Tier 1 导入记 0）, `staging_bytes()`, `slot_view_and_size(slot)` | ① 无逐视频表面枚举接口，无法拆解 `target_rgba` 字节与各 YUV 原始平面字节/尺寸/格式；② 缺少可读标签（如流名称/媒体标识）。 |
| 7 | `viewport_3d_bytes` | `Viewport3DManager::passes: HashMap<ViewportId, ManagedViewport3D>` (`viewport_3d.rs:148-166,295`) + `deferred_destroys` | `resolve_image`: `R8G8B8A8_UNORM`；可选 `msaa_color`（4× `R8G8B8A8_UNORM`）；`depth_image`: `D32_SFLOAT` | `resolve_image` 绑定 `u_atlas_rgba[48..560]`（可采样）；`msaa_color` 与 `depth_image` **无 `SAMPLED` 位**（不可采样） | GPU（仅 `pub(crate)`）：`viewport_ids()`, `bindless_slot(id)`, `pending_destroys()`, `vram_bytes()` | ① `ViewportAttachments` 将 resolve/msaa/depth 的 `requirements.size` 求和为单个 `allocation_bytes`（`viewport_3d.rs:250-252`），未分开记录；② 无逐视口元信息枚举接口（`ViewportId, slot, width, height, sample_count, depth_mode, breakdown`）。 |
| 8 | `backdrop_blur_bytes` | `BackdropBlurPipeline`（`backdrop_blur.rs:400`）含 `blur: BlurTargets`（256px 桶对齐）与 `backdrop_scratch: Option<BackdropScratch>`（`backdrop_blur.rs:196,406`）+ 各自延迟销毁队列 | `BlurTexture`: `R8G8B8A8_UNORM` / `R16G16B16A16_SFLOAT` / `R8_UNORM`；`BackdropScratch`: 与交换链同格式（如 `B8G8R8A8_SRGB`） | 均有 `SAMPLED` 用途位，但**均未绑定至 Bindless 描述符集** | GPU（仅 `pub(crate)`）：`pool_creation_count()`, `vram_bytes()` | ① 未拆分 `BlurTargets` 金字塔池与 `BackdropScratch` 字节；② 无枚举各金字塔层级/桶尺寸/格式/布局与 `using_backdrop_scratch` 状态的只读接口。 |
| 9 | `swapchain_bytes` | `Surface` / `Swapchain`（`surface.rs:1030-1073`），由宿主计算后传入 `Renderer::memory_ledger(swapchain_bytes)`（`window_runner.rs:3023`、`multi_window.rs:6334`） | `Swapchain::format()`（通常 `B8G8R8A8_SRGB`），`image_count()` 通常 2–3 张 | **不可采样**（交换链未保证 `SAMPLED` 用途，这也是 `BackdropScratch` 存在的原因） | `format()`, `color_space()`, `composite_alpha()`, `extent()`, `image_count()`, `estimated_vram_bytes()` | ① `estimated_vram_bytes()` 为理论估算 `w * h * bpp * count`，非驱动实际对齐分配；② `Renderer` 自身不掌握交换链格式/尺寸/张数，需由宿主随快照一并注入。 |
| 10 | `persistent_pool_bytes` | `Renderer::pool: PersistentPool` + `pool_buffer: Buffer`（`pool.rs:87`、`frame.rs:567-568,2868-2870`） | 线性 GPU Storage Buffer（TLSF 管理） | 非纹理（SSBO） | `PoolStats`（`live_slots, free_slots, capacity_bytes, live_bytes` 等）、`tlsf_stats()`, `quarantined_bytes()`, `parked_blocks()`, `topology_generation()`, `export_topology_into(&mut TlsfTopologySnapshot)`（`pool.rs:415-481`） | 已有完整块级拓扑快照；唯一缺口是 `Slot` 未携带语义标签（无法按 primitives / transforms / clips / payloads 细分归属，需结合 `Renderer` 内 `prim_handle`/`transform_handle`/`clip_handle`/`payload_handle` 关联）。 |
| 11 | `transient_ring_bytes` | `Renderer::ring: TransientRing` + `ring_buffer: Buffer`（`ring.rs:26`、`frame.rs:569-571,2871-2872`） | 线性环形 Staging/Uniform Buffer（按 `frames_in_flight` 切槽） | 非纹理（SSBO） | `slot_capacity()`, `frames_in_flight()`, `frame_used()`, `high_water()`, `overflows()`, `total_allocated()`, `active_epoch()`, `epoch_of(slot)` | `memory_ledger` 仅上报总容量与当前槽位已用字节；`high_water`、`overflows`、`AdaptiveStagingTracker`（`ring_tracker`）水位策略及每槽使用明细尚未并入统一显存快照。 |
| 12 | `staging_bytes` | 5 处子来源聚合（`frame.rs:2859-2865`）：`self.staging.size` + `tile_atlas.staging_bytes()` + `bc7_atlas.staging_bytes()` + `video.staging_bytes()` + `atlases.staging_bytes()` | Host-visible 线性 Staging Buffer | 非纹理（Transfer Buffer） | 仅汇总为单一 `staging_bytes: u64` | ① 5 路子来源未分项暴露，难以定位哪类上传导致 Staging 膨胀；② `TileAtlasManager`、`Bc7AtlasManager`、`VideoAsyncStagingRing` 中的 `deferred_staging` 退役缓冲未计入 `staging_bytes()`；③ `Renderer` 内还有未入账的辅助缓冲（`lut_buffer`, `keys_a/b`, `idx_a/b`, `sort_scratch`, `commands`, `counters`, `patches`, `frame_depths`，`frame.rs:572,600-612`），应在盘点面板中考虑是否作为"管线内部缓冲/深度附件"补充说明或单列，以解释 `total_tracked_bytes` 与 `VK_EXT_memory_budget` 的差值。 |

---

## 二、渲染管线与着色器零拷贝调试预览可行性核查

### 2.1 Bindless 描述符布局与现有通道重映射能力

- **Bindless 数组定义**（`crates/unbound-gpu/src/pipeline.rs:30,114-118,672-696,848-880`；`crates/unbound-gpu/shaders/uber.frag:20-21`）：
  - `set = 0, binding = 0`：`sampler2D u_atlas_r8[64]`（R8 字形/图标图集页 `0..64`）；
  - `set = 0, binding = 1`：`sampler2D u_atlas_rgba[560]`（`0..48` 为内部 RGBA8 图集页，`48..560` 共 512 个扩展外部槽位，供 ExternalTexture、TileAtlas 页、BC7 图集页/独立 BC7、VideoSurface `target_rgba`、Viewport3D `resolve_view` 与计算模糊输出共享）；
  - 描述符池已启用 `VK_DESCRIPTOR_POOL_CREATE_UPDATE_AFTER_BIND_BIT`（`pipeline.rs:683`），可在帧间无重建刷新单个外部槽位（`bind_external_texture` / `unbind_external_texture`，`pipeline.rs:949-994`）。
- **`PRIM_IMAGE` 已内置的调试预览能力**（`crates/unbound-gpu/shaders/uber.frag:378-406`、`crates/unbound-gpu/shaders/common.glsl:58-84`、`crates/unbound-gpu/src/data.rs:538-573`）：
  - **通道重映射（`ImageChannelMask`，`Payload::flags` bits `0..=2`）**：已完整实现 `0 = Rgba`、`1 = Red`（灰度显示 R）、`2 = Green`、`3 = Blue`、`4 = Alpha`（灰度显示 A）、`5 = Luma`（Rec.709 亮度）；
  - **RGB 不透明模式**：`IMAGE_FLAG_DISABLE_ALPHA`（bit 3）强制输出 `tex_a = 1.0`；
  - **最近邻放大（像素网格检视）**：`ExternalTextureFilter`（bits `4..=6`）支持 `Nearest`（含 `sampler_nearest` 硬件采样器，`pipeline.rs:928-947`）以及 `Bilinear` / `Bicubic` / `Mitchell` / `Lanczos2` / `Lanczos3`；
  - **UV 局部裁切、90° 逆时针旋转与寻址模式**：`Payload::p0/p1` 指定 UV 矩形，`IMAGE_FLAG_ROTATE_CCW90`（bit 8，用于预旋转 BC7 预览还原）、`TextureAddressMode`（bits `9..=10`）；
  - **透明棋盘格底图**：`PrimType::RoundedRect` + `FLAG_CHECKERBOARD`（`uber.frag:323-332`）已提供 GPU 过程化棋盘格，零纹理开销。
- **既有 CPU 检查器模块现状**：`TextureInspectorParams`（`crates/unbound-gpu/src/inspector.rs:210-292`）定义了 `exposure`、`gamma`、`range_min/max`、`mip_level`、`array_layer`、`checkerboard_size`，但当前仅用于 CPU 侧 `evaluate_texel` 单元测试，尚未接入 `uber.frag`；若后续扩展曝光/窗宽窗位，`GpuPayload`（48 字节，`data.rs`）在 `PRIM_IMAGE` 下仍有未使用的 `p2`、`line_width`、`extra` 与 `_reserved: [u32; 3]`，无需扩大结构体体积。

### 2.2 分资源类型的零拷贝路径与改动点

| 目标资源 | 零拷贝可行性 | 现有障碍与风险 | 推荐最小改动路径 |
| :--- | :--- | :--- | :--- |
| **Image RGBA8 / ExternalTexture / BC7 Atlas / 独立 BC7 / Video `target_rgba` / Viewport3D `resolve_view`** | **直接可行（0 拷贝）** | 均已常驻 `u_atlas_rgba[0..560]` 且布局保持 `SHADER_READ_ONLY_OPTIMAL`。唯一细节：`PRIM_IMAGE` 在 `uber.frag:380` 无条件执行 `srgb_to_linear(t.rgb)`，对 `UNORM` 存 sRGB 的纹理正确，但对纯线性数据纹理会造成二次伽马失真。 | 直接发射 `PrimType::Image`（`border_token_or_tex = slot`，`Payload::flags` 设置 `ImageChannelMask` / `IMAGE_FLAG_DISABLE_ALPHA` / `Nearest`）；可选在 `Payload::flags` bit 12 增加 `IMAGE_FLAG_LINEAR_SOURCE` 以在调试线性纹理时跳过 `srgb_to_linear`。 |
| **TileAtlas（含 `srgb: true` 配置）** | **直接可行（0 拷贝）** | 当 `TileAtlasConfig::srgb == true` 时底层创建为 `VK_FORMAT_R8G8B8A8_SRGB`（`tile_atlas.rs:1065`），硬件采样已自动 sRGB→Linear 解码；若再经 `uber.frag:380` 的 `srgb_to_linear` 会发生双重解码变暗。 | 复用上述 `IMAGE_FLAG_LINEAR_SOURCE`（bit 12），当 `TileAtlasImage` 格式为 `*_SRGB` 时置位跳过着色器软件解码。 |
| **Glyph R8 / Icon R8 图集（`u_atlas_r8[0..64]`）** | **可行（0 拷贝，小改动）** | 当前仅 `PRIM_GLYPH`（`uber.frag:343-346`）采样 `u_atlas_r8`，会强制经过 `glyph_alpha(tex_a, on_dark)` 干粗化/伽马曲线，且不支持 `Nearest` 采样与通道模式切换。 | **路径 A（停靠模式首选）**：在 `Payload::flags` 空闲位新增 `IMAGE_FLAG_SOURCE_R8 = 1 << 11`（`common.glsl` & `data.rs`），`uber.frag` 中 `PRIM_IMAGE` 检测该位后采样 `u_atlas_r8[nonuniformEXT(tex)]` 返回 `vec4(r, 0, 0, 1)` 并跳过 `srgb_to_linear`，天然复用 `Nearest` 与 `Red`/`Luma` 通道掩码（改动约 15 行 GLSL，需按 `shader.rs:40-44` 重新编译并提交 `shaders/spv/*.spv`）。<br>**路径 B（跨窗通用）**：在 Vulkan 中 `VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER` 对格式透明，可将 `R8_UNORM` 页的 `vk::ImageView` 绑定至 `u_atlas_rgba[preview_slot]`，采样直接返回 `(r, 0, 0, 1)`，搭配 `IMAGE_FLAG_LINEAR_SOURCE` 即可在停靠与独立窗口统一复用，甚至无需分支采样 `u_atlas_r8`。 |
| **`BackdropScratch` 与 `BlurTargets`** | **不建议直接主通道零拷贝** | ① 二者均未绑定至 Bindless 描述符集；② `BackdropScratch` 是本帧主渲染目标，帧内经历 `COLOR_ATTACHMENT_OPTIMAL → SHADER_READ_ONLY_OPTIMAL → COLOR_ATTACHMENT_OPTIMAL → TRANSFER_SRC_OPTIMAL`（`backdrop_blur.rs:556-640,1092-1115,1490-1496`），若在停靠面板中于主 Pass 采样自身颜色附件将构成 Vulkan **反馈环 / 读写冒险**；③ `BlurTexture` 常驻 `VK_IMAGE_LAYOUT_GENERAL`（`backdrop_blur.rs:749,802`），与 `bind_external_texture` 声明的 `SHADER_READ_ONLY_OPTIMAL`（`pipeline.rs:965`）不匹配。 | **v1 策略**：遵循 #968 约束，对 `BackdropScratch` 与 `BlurTargets` 仅展示精确字节、尺寸、格式、桶对齐利用率与活跃状态。<br>**后续可选增强**：若确需可视化，须由显式"抓取快照"按钮触发一次性 `cmd_copy_image` 拷贝至专用预览 `ExternalTexture` 槽位（按需单次拷贝，避免常驻开销与反馈环）。 |
| **Swapchain / Depth / MSAA / YUV 原始平面** | **不可直接采样** | Swapchain 未保证 `SAMPLED`；`Viewport3D` 的 `msaa_color`/`depth_image` 无 `SAMPLED` 位；`VideoSurface::source_planes` 为多平面原始格式且未绑定 Bindless。 | 按 #968 约束仅展示精确字节（或理论估算标注）与格式/尺寸/采样数元信息，不尝试零拷贝预览。 |

---

## 三、停靠模式与独立窗口（Undocked）GPU 资源共享现状与限制

### 3.1 现状对照（`devtools_window.rs`、`devtools_host.rs`、`window_runner.rs`、`multi_window.rs`）

| 维度 | 停靠模式（Right / Bottom / Left） | 独立窗口模式（Undocked：`DevToolsWindowSurface`） |
| :--- | :--- | :--- |
| **`VkDevice` (`Arc<Gpu>`)** | 与主窗口同一份 | **共享同一份 `Arc<Gpu>`**（单窗经 `renderer.shared_gpu()`，`window_runner.rs:2030-2035`；多窗经 `self.shared_gpu`，`multi_window.rs:5039-5048`） |
| **`Renderer` 与 `Pipelines`** | 共用主窗口 `Renderer` 与 `Pipelines` | **独立创建** `Renderer::new_shared(Arc::clone(&gpu), width, height)`（`devtools_window.rs:107`），拥有独立的 `command_pool`、`frames`、`Pipelines`（独立 `VkDescriptorSet` 数组）与 `ExternalTextureSlots` |
| **`AtlasSet`（R8 / RGBA8）** | 共用主窗口 `AtlasSet` | **独立创建** `AtlasSet::new(&renderer.gpu, 64)` 并调用 `renderer.install_atlases(...)`（`devtools_window.rs:115-130`）；独立持有 `TextEngine`、`GlyphCache` 与 `IconAtlas`（`devtools_window.rs:68-70,225-240`） |
| **外部 Bindless 槽位 `48..560`** | 已绑定主窗口全部 External / Tile / BC7 / Video / 3D 纹理 | **完全为空**（全部指向 `dummy_rgba` 1×1 占位纹理），`DevToolsUndockedFrame`（`crates/unbound-app/src/lib.rs:11743-11752`）仅传递 `primitives`、`payloads`、`clips`、`atlas_uploads` |
| **图元发射与调度** | 在主窗口 `emit_devtools_panel` 中直接写入主场景列表 | 经 `render_undocked_devtools_frame_with_icons`（`devtools_host.rs:1805-1989`）产出 `DevToolsUndockedFrame`，由 `window_runner.rs:2710-2718` 或 `multi_window.rs:5819-5827` 喂给 `DevToolsWindowSurface::render`（`devtools_window.rs:243-335`） |
| **多窗目标切换** | 绑定当前宿主窗口 | 支持 `SelectTargetWindow(win_id)`（`devtools_host.rs:253-268,520-526`），`multi_window.rs` 可将同一独立窗口切换检查不同宿主窗口 |

### 3.2 独立窗口零拷贝预览的可行路径与核心限制

1. **为什么可行（零拷贝基础）**：由于 `DevToolsWindowSurface` 与所有宿主窗口在单窗和多窗架构下均**共享同一 `VkDevice`（`Arc<Gpu>`）**，且共享同一图形队列，宿主 `Renderer` 内任何已处于 `SHADER_READ_ONLY_OPTIMAL` 布局的 `vk::ImageView`（包括主窗口 `AtlasSet` 的 R8/RGBA8 页、`ExternalTextureManager`、`TileAtlasManager`、`Bc7AtlasManager`、`VideoSurfaceManager::target_rgba`、`Viewport3DManager::resolve_view`）均可**合法、零拷贝地**写入独立 DevTools 窗口 `Renderer::pipelines` 的外部 Bindless 槽位（`48..560`）。
2. **关键限制与必须遵守的工程约束**：
   - **限制 1：禁止全量镜像主窗口 560 槽位**。独立窗口的 `u_atlas_r8[0..64]` 与 `u_atlas_rgba[0..48]` 必须继续绑定自身 `AtlasSet` 以渲染 DevTools 自身的 UI 文字与图标；因此**不能**直接复写 `0..48` 内部图集槽位或共享主窗口 `VkDescriptorSet`。应仅在独立窗口 `Renderer` 的外部槽位区（`48..560`）预留 **1 个（或少量固定数量）临时预览槽位**（如 `PREVIEW_BINDLESS_SLOT`），仅当用户选中某一纹理资源时按需绑定该资源的 `vk::ImageView`（包括主窗口的 R8/RGBA8 图集页），关闭面板或切换目标时立即 `unbind_external_texture` 恢复为 `dummy_rgba`。
   - **限制 2：跨 `Renderer` 的 `VkImageView` 生命周期与 UAF 风险（最关键）**。主窗口的 `ExternalTextureManager`、`TileAtlasManager`、`Bc7AtlasManager`、`VideoSurfaceManager`、`Viewport3DManager` 均通过各自的 `DeferredDestroyQueue` 依**主窗口的 `frame_index` 与围栏**回收旧图像；而独立 DevTools 窗口有**各自独立的 `frames` 围栏与 `frame_index`**（`devtools_window.rs:275-277`）。若独立窗口仍在飞渲染某主窗口纹理时，主窗口已推进两帧并触发 `reap_retired` 销毁该 `vk::ImageView`，将导致 Vulkan 设备丢失或崩溃。
     - **治理方案**：
       1. 在独立窗口每帧渲染前，由宿主（`window_runner.rs` / `multi_window.rs`）通过当前选中的 `VramPreviewTarget`（资源类型 + 页/槽位 ID + 代次校验）从目标窗口 `Renderer` 实时解析 `(vk::ImageView, vk::Sampler)` 并绑定到独立窗口的临时预览槽位；
       2. 在目标窗口准备执行 `reap_retired` 销毁被独立窗口当前绑定的纹理前（或在目标窗口切换/销毁、独立窗口切换预览目标时），先对独立窗口调用 `renderer.wait_for_previous_frame()` 并 `unbind_external_texture(preview_slot)`，或由独立窗口在每帧 `render()` 末尾先不释放、在主窗口销毁该资源时触发一次轻量 `devtools_window.unbind_preview_and_wait()` 同步屏障；
       3. 对主窗口 `AtlasSet` 页，因 `AtlasSet` 由 `Arc<AtlasSet>` 持有且页一旦分配仅在 `AtlasSet` 整体释放时销毁，独立窗口可安全临时持有 `Arc<AtlasSet>` 克隆以消除页级 UAF 风险。
   - **限制 3：`DevToolsUndockedFrame` 需扩展预览绑定描述**。当前 `DevToolsUndockedFrame`（`lib.rs:11743-11752`）仅含 CPU 数据，不携带跨窗纹理预览目标；在实现阶段需增加一个轻量描述符（如 `preview_target: Option<VramPreviewBinding>`，记录逻辑目标类型、页/槽位、UV 与通道/滤波标志），由 `window_runner.rs` / `multi_window.rs` 在调用 `DevToolsWindowSurface::render` 前完成单槽 `bind_external_texture` 接线，保持 `unbound-widgets` 与 `DevToolsUndockedFrame` 对 Vulkan 句柄零依赖。
   - **限制 4：独立窗口自身的显存占用隔离**。打开独立 DevTools 窗口后会额外创建一套 `Swapchain` + `Renderer` + `AtlasSet`（冷启动至少 1 页 R8 4 MiB + 1 页 RGBA8 16 MiB + 交换链 + 池/环缓冲）。盘点面板展示的是**目标宿主窗口**的 `GpuMemoryLedger`，应明确标注"当前统计仅归属目标窗口（不含独立 DevTools 窗口自身开销）"，以避免与 `VK_EXT_memory_budget` 全局进程显存对比时产生误解。

---

## 四、面向后续实现工单的架构建议

1. **只读盘点快照契约（零常驻开销，满足 ADR-0071）**：
   - 在 `unbound-gpu` 中新增 `Renderer::vram_inventory_snapshot(&self, swapchain: SwapchainVramMeta) -> GpuVramInventorySnapshot`，仅在 VRAM 面板开启且按需刷新（或定时节流，如 250ms–500ms）时调用；关闭面板时零遍历、零分配。
   - 各子管理器补齐最小只读枚举方法：
     - `AtlasTexture::allocated_pages(&self) -> Vec<AtlasPageInfo>`（补充记录真实 `allocation_bytes`）；
     - `TileAtlasManager::page_infos(&self)`（在 `TileAtlasImage` 补充保存 `format` 与 `allocation_bytes`）；
     - `Bc7AtlasManager::inventory(&self)`（拆分图集页与独立 BC7 清单）；
     - `ExternalTextureManager::entries(&self)`（区分普通外部纹理与 `storage_capable` 模糊输出）；
     - `VideoSurfaceManager::surface_infos(&self)`（拆分 `target_rgba` 与 `source_planes`）；
     - `Viewport3DManager::viewport_infos(&self)`（在 `ViewportAttachments` 拆存 `resolve_bytes` / `msaa_bytes` / `depth_bytes`）；
     - `BackdropBlurPipeline::inventory(&self)`（拆分 `BlurTargets` 桶纹理与 `BackdropScratch`）；
     - `Renderer` 拆分 5 路 `StagingBreakdown` 并合并暴露 `TransientRing` 的 `high_water`/`overflows`。
2. **CPU 装箱元信息与 `debug_label` 补齐**：
   - 为 `GlyphCache` 暴露 `atlas_packing_snapshot(layer)`（导出 `GlyphSlot` 像素/UV 矩形与字形键摘要）；
   - 为 `IconAtlas` 暴露 `packing_snapshot(format, layer)`（在 `IconAtlasSlot` 或 `CachedEntry` 补充像素 `(x, y)` 与可选图标名）；
   - 为 `AssetHub`、`TileAtlasPool`、`Bc7AssetPool` 暴露按页枚举子项矩形的只读方法，并为外部纹理与图集资产支持可选 `debug_label: Option<Arc<str>>`。
3. **着色器最小改动**：
   - 在 `common.glsl` / `data.rs` 的 `Payload::flags` 中新增 `IMAGE_FLAG_SOURCE_R8 = 1 << 11` 与 `IMAGE_FLAG_LINEAR_SOURCE = 1 << 12`，更新 `uber.frag` 并重编 `shaders/spv/*.spv`；即可统一覆盖停靠与独立窗口下全部可采样纹理的零拷贝实时预览、R/G/B/A/RGB/Luma 通道切换、Nearest 像素网格与棋盘格底图。
