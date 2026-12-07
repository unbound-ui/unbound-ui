# `unbound-gpu` 可观测性缺口调研报告（TLSF、显存图集、时间戳与管线解剖）

- 调研日期：2026-12-07
- 关联工单：[unbound-ui/unbound-ui#861](https://github.com/unbound-ui/unbound-ui/issues/861)
- 调研范围：`crates/unbound-gpu/src/` 及 `crates/unbound-gpu/shaders/` 一手源码（只读静态核查，未执行编译）
- 目标前提：不大改渲染热路径，保持三档按需零干扰（L0 关闭零开销 / L1 轻量常驻遥测 / L2 按需性能剖析与拓扑采样 / L3 单帧深度解剖）

---

## 1. 核心结论摘要

1. **TLSF 块级拓扑导出完全可行且无锁，但存在三处关键缺口与一处精度偏差**：
   - `Tlsf` 底层采用内联 64B `BlockHeader` 构成连续物理块链，且已内置 `Tlsf::blocks(&self)`（`crates/unbound-gpu/src/tlsf.rs:648-661`）；`Renderer::pool` 为单线程独占，无锁竞争。
   - **缺口**：`PersistentPool` 未向上透出块链与 `Slot` 归属映射；`EpochQuarantine` 虽已追踪 `parked_bytes()` / `peak_parked()` / `dropped()`（`quarantine.rs:61-77, 160-164`），但未透出到 `GpuMemoryWatermark`，且隔离块在 `Tlsf::blocks()` 中仍显示为“已用”；`Tlsf::largest_free()`（`tlsf.rs:294-310`）仅读取最高非空桶的表头而非桶内最大值，存在最高 ~6.25% 的低估偏差。
2. **显存与 Staging 分类账呈“碎片化、半盲区”状态**：
   - `Gpu::query_vram_telemetry(tracked_vram_bytes)`（`device.rs:2090-2120`）在无 `VK_EXT_memory_budget` 扩展时依赖调用方传入 `tracked_vram_bytes`，但 `Renderer` 缺少聚合全量显存资源的统一总账接口。
   - **重灾盲区**：`Bc7AtlasManager` 完全无 `vram_bytes()`；`ExternalTextureManager` 无活跃数量与字节统计；`Viewport3DManager`（4x MSAA 下单视口可达数十 MiB）无任何字节统计；`BackdropBlurPipeline`（含 `BlurTargets` 池与 `BackdropScratch`）仅暴露累计创建次数；`Swapchain` 未暴露 `image_count()`；`Renderer::staging`（16 MiB 起步且 `read_pixels` 扩容后不收缩，`frame.rs:863-868, 3324-3334`）漏计于 `Renderer::staging_buffer_bytes()`（`frame.rs:2565-2576`）之外；`TransientRing` 已有 `frame_used()`/`high_water()`/`overflows()`（`ring.rs:84-99`）却未从 `Renderer` 透出。
3. **时间戳与管线统计在多 Pass 帧下存在“覆写失真”与“阶段串账”，且存在一处现存 Bug**：
   - **多 Pass 计数器覆写**：`record_cull_sort_indirect()` 每次调用均清零并覆写同一 `counters_offset`（`frame.rs:1478-1482`），导致 `Canvas + UI` 或多段 `Backdrop` 帧中，`counters[1]`/`counters[2]` 仅保留最后一个 Pass 的结果。
   - **时间戳串账与 Bug**：`STAGE_MARKS = 6`（`frame.rs:91`）仅对首个 `record_cull_sort_indirect` 写入 Mark 2/3/4；BC7/TileAtlas 上传与零拷贝纹理模糊耗时混入 `scatter_ms`，3D 视口 Pass 混入 `cull_ms`，后续所有 Pass 与 Backdrop Blur 全部混入 `graphics_ms`。此外，`Renderer::read_gpu_ms()`（`frame.rs:2872`）调用 `ring.last_elapsed_ms(0, 1)`，实际返回的是 `scatter_ms` 而非整帧 `total_ms`（应为 `(0, 5)`）。
   - **零成本扩展红利**：`counters` 缓冲每帧槽位已预分配并常驻映射 64 字节（16 个 `u32`，`frame.rs:205, 843-854`），目前仅使用 `c[0..3]`，剩余 `c[3..15]`（13 个 `u32`）可直接承载分类剔除计数与 `MAX_DRAW_RUNS` 溢出标志，无需新增缓冲或修改描述符布局。

---

## 2. TLSF 持久缓冲池可观测性分析

### 2.1 现有块链表结构与内存布局

`crates/unbound-gpu/src/tlsf.rs` 在 CPU 侧维护了一块与 GPU `pool_buffer`（默认 `64 MiB`，`device.rs:682`）严格 1:1 偏移对应的连续影子区 `storage: Vec<u128>`（`tlsf.rs:348-354`）：

- **内联块头**：每个物理块起始处内联 64 字节 `BlockHeader`（`tlsf.rs:31-48`），包含 `size: u32`（含头部总字节）、`prev_size: u32`（物理前驱块大小，首块为 0）、`next_free: u32`、`prev_free: u32`、`flags: u32`（`FLAG_FREE = 1`）及 `_pad: [u32; 11]`。最小块 `MIN_BLOCK = 128`（64B 头 + 64B 载荷，天然 64B 对齐，`tlsf.rs:20`）。
- **两级隔离空闲链表**：`FreeLists`（`tlsf.rs:119-123`）维护 `fl_bitmap: u32`、`sl_bitmap: [u32; 32]` 与 `heads: [[u32; 16]; 32]`（共 512 个桶，2 KiB 固定数组，零堆分配）。
- **物理块遍历能力**：由于每个块记录 `size` 且严格平铺 `[0, self.len)`，从偏移 `0` 开始按 `off += h.size` 即可线性遍历全部物理块。`Tlsf::blocks(&self) -> Vec<(u32, u32, bool)>`（`tlsf.rs:648-661`）已实现该遍历。
- **持久化池封装**：`PersistentPool`（`crates/unbound-gpu/src/pool.rs:84-98`）在 `Tlsf` 之上叠加三层状态：
  - `slots: Vec<Slot>`（`pool.rs:41-52`）：记录代际句柄对应的 `offset`、`len`（有效字节）、`capacity`（TLSF 实际可用载荷字节）、`generation`、`state`（`STATE_FREE = 0` / `STATE_LIVE = 1` / `STATE_PENDING = 2`）、`last_frame`。
  - `quarantine: EpochQuarantine`（`crates/unbound-gpu/src/quarantine.rs:25-40`）：按时间线 `epoch` 隔离已 `free()` 但仍在飞的块，待 `reclaim(completed_epoch)`（`pool.rs:337-363`）时才真正调用 `self.tlsf.deallocate(block.payload)`。
  - `Renderer` 初始化时固定申请 4 个核心槽位：`prim_handle`（64 KiB 起步）、`transform_handle`、`clip_handle`、`payload_handle`（各 16 KiB 起步，`frame.rs:743-761`），超容时通过 `ensure_capacity` 成倍扩容并隔离旧块（`pool.rs:288-309`）。

### 2.2 已暴露水位指标与现存缺口

| 层级 | 现有结构体 / 方法 | 已暴露指标 | 源码位置 | 缺口与问题 |
| :--- | :--- | :--- | :--- | :--- |
| `Tlsf` | `TlsfStats` / `Tlsf::stats(&mut self)` | `capacity`, `allocated`, `free`, `largest_free`, `block_count`, `free_block_count`, `successful_allocations`, `failed_allocations`, `fragmentation()`, `utilisation()` | `tlsf.rs:86-116, 421-458` | ① `stats()` 要求 `&mut self`；② `largest_free()`（`tlsf.rs:294-310`）只取最高非空桶表头，同桶无序导致最大 ~6.25% 误差；③ `refresh_stats()` 已全量遍历块链却未顺手求精确 `max_free` |
| `EpochQuarantine` | `EpochQuarantine` 方法集 | `parked()`, `peak_parked()`, `parked_bytes()`, `reclaimed()`, `pending_buckets()`, `is_saturated()`, `dropped()` | `quarantine.rs:57-95, 162-164` | 指标完整，但 `PersistentPool` 仅转发了 `parked_blocks()`（`pool.rs:379-381`），其余 6 项在 `Pool` 与 `Renderer` 层完全不可见 |
| `PersistentPool` | `PoolStats` / `stats(&self)` / `tlsf_stats(&mut self)` | `live_slots`, `pending_slots`, `free_slots`, `capacity_bytes`, `live_bytes`, `uploads_this_frame`, `bytes_uploaded_this_frame`, `allocs_this_frame`, `total_uploaded_bytes` | `pool.rs:71-81, 367-381` | ① 未透出 `tlsf.blocks()`；② 未暴露 `slots` 与物理块的归属关系；③ 未暴露隔离字节数 `parked_bytes`（隔离块在 TLSF 视图中与存活块无法区分） |
| `Renderer` | `GpuMemoryWatermark` / `memory_watermark(&mut self)` | `pool_live_bytes`, `pool_capacity_bytes`, `pool_live_slots`, `tlsf_allocated_bytes`, `tlsf_capacity_bytes`, `tlsf_fragmentation` | `frame.rs:386-399, 2827-2838` | 缺少 `largest_free_bytes`、`block_count`、`free_block_count`、`pending_slots`、`parked_bytes`、`quarantine_dropped` 及 4 个核心数组（prim/transform/clip/payload）各自容量与偏移 |

> **额外发现（宿主影子内存开销）**：`Tlsf::storage: Vec<u128>`（`tlsf.rs:350, 374`）按 `pool_capacity`（默认 64 MiB）在 CPU 堆上全量分配连续字节数组，用于承载内联 `BlockHeader` 与清零操作，但实际载荷数据从未在 CPU 侧持久化存放在 `Tlsf::storage` 中（渲染器仅使用 `Tlsf` 计算偏移量，实际写入发生在 GPU `pool_buffer`）。这属于可观测性报告中值得标注的 64 MiB 常驻系统内存基线。

### 2.3 导出块级拓扑快照的可行性、数据结构建议与开销评估

- **可行性**：**高（无需修改 TLSF 分配/释放热路径）**。`BlockHeader` 已内联在连续 `storage` 中，只读遍历无需改动任何指针或位图逻辑；修正 `largest_free` 只需在遍历循环中维护 `max_free = max_free.max(h.size)`。
- **锁与拷贝开销**：
  - `Renderer` 及其内部 `pool: PersistentPool` 均为单线程 `&mut self` 所有权（无 `Mutex` / `RwLock`，`frame.rs:453-462`），快照采集**零锁竞争**。
  - 稳态下 `Renderer` 仅持有 4 个核心数组块（+ 少量扩容期隔离块），总块数通常 `< 64`，全链遍历耗时 `< 1 μs`。即便未来扩展到细粒度组件块（如 4096 块），步进读取 64B 头部约耗时 30–60 μs。
  - **零干扰控制**：在 `PersistentPool` 维护一个单调递增的 `topology_generation: u64`（仅在 `allocate`/`free`/`reclaim`/`reset` 时 `+1`，热路径零额外分支）。按需采样端对比 `generation` 未变时直接复用上一帧快照；需要导出时使用 `collect_topology_into(&self, out: &mut TlsfTopologySnapshot)` 复用 `Vec` 容量，实现**稳态零堆分配、L0 关闭时零开销**。
- **建议数据结构**：

```rust
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TlsfBlockState {
    Free,
    Live,
    /// 已调用 Pool::free() 但仍在 EpochQuarantine 等待 GPU 退役
    Quarantined,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TlsfBlockSnapshot {
    /// 块起始字节偏移（含 64B BlockHeader）
    pub offset: u32,
    /// 块总字节数（含 64B BlockHeader）
    pub size: u32,
    /// 实际有效载荷字节（Free 时为 0）
    pub live_len: u32,
    pub state: TlsfBlockState,
    /// 关联的 PersistentPool 槽位索引（Free 时为 u32::MAX）
    pub slot_index: u32,
    /// 可选用途标签（如 Prim / Transform / Clip / Payload / Generic）
    pub tag: u8,
}

#[derive(Clone, Debug, Default)]
pub struct TlsfTopologySnapshot {
    pub generation: u64,
    pub capacity_bytes: u32,
    pub allocated_bytes: u32,
    pub live_payload_bytes: u32,
    pub quarantined_bytes: u64,
    pub free_bytes: u32,
    /// 精确最大连续空闲块字节数（遍历实测，非桶头近似）
    pub largest_free_bytes: u32,
    pub block_count: u32,
    pub free_block_count: u32,
    pub fragmentation: f32,
    pub quarantine_dropped: u64,
    pub blocks: Vec<TlsfBlockSnapshot>,
}
```

---

## 3. 图集与显存资源字节占用分类账缺口

### 3.1 设备级 VRAM 遥测现状

`Gpu::query_vram_telemetry(&self, tracked_vram_bytes: u64) -> GpuVramTelemetry`（`device.rs:150-223, 2090-2120`）已支持：
- 当驱动启用 `VK_EXT_memory_budget` 时，累加所有 `DEVICE_LOCAL` 堆的 `heapBudget` 与 `heapUsage`；
- 否则回退为 `budget_bytes = device_local_total_bytes`、`usage_bytes = tracked_vram_bytes`。

**核心缺口**：`Renderer` 尚未提供汇总自身及子管理器全部显存的 `tracked_vram_bytes()` / `memory_ledger()` 方法，导致无 `VK_EXT_memory_budget` 驱动或需要按子系统拆账时，无法对账驱动报告的 `usage_bytes` 究竟消耗在何处。此外，全仓几乎所有图像分配（`AtlasPage`、`TileAtlasImage`、`Bc7Image`、`ManagedExternalTexture`、`ViewportAttachments`、`RenderTarget`、`BlurTexture`、`BackdropScratch`）在调用 `get_image_memory_requirements(image)` 后仅用于 `allocate_memory`，**均未将驱动实际对齐后的 `requirements.size` 保存下来**，导致估算值与真实显存占用存在对齐/压缩元数据偏差。

### 3.2 全资源字节占用与统计缺口总表

| 资源子系统 | 内存域 | 源码位置 | 现有已暴露统计 | 明确缺口 |
| :--- | :--- | :--- | :--- | :--- |
| **持久场景池 (`pool_buffer`)** | `DeviceLocal` | `frame.rs:461-462, 743-767`; `device.rs:682` | `memory_watermark()`（容量默认 64 MiB、活跃字节、TLSF 已分配） | 缺 `quarantined_bytes`、4 个核心数组各自占用明细 |
| **同步图集 (`AtlasSet`: R8 + RGBA8)** | `DeviceLocal` + `HostVisible` Staging | `atlas.rs:30-73, 189-345, 574-626`; `frame.rs:2557-2576` | `atlas_vram_bytes()`、`allocated_page_counts()`、`staging_bytes()`（已计入 `staging_buffer_bytes`） | ① 仅按 `2048×2048×bpp` 估算，未存 `requirements.size`；② 无页内已用像素面积/装载率（packer 位于上层 `unbound-text`）；③ `staging_bytes()` 需获取 `Mutex`（`atlas.rs:621`） |
| **瓦片图集 (`TileAtlasManager`)** | `DeviceLocal` + `HostVisible` Staging 环 | `tile_atlas.rs:802-824, 1681-1761`; `frame.rs:2545-2553, 2572` | `tile_atlas_active_page_count()`、`tile_atlas_vram_bytes()`、`staging_bytes()`；`TileAtlasAllocator` 有 `resident_count()` / `page_occupied_count()` | ① `Renderer` 未透出 `deferred_destroy_count()`、`pending_upload_count()`；② 未统计 `deferred_images` 与 `deferred_staging` 滞留字节；③ 未存 `requirements.size` |
| **BC7 压缩图集 (`Bc7AtlasManager`)** | `DeviceLocal` + `HostVisible` Staging 环 | `bc7_atlas.rs:119-127, 300-307, 885-949`; `frame.rs:2484-2494, 2573` | 仅 `bc7_active_page_count()`、`bc7_deferred_destroy_count()`、`staging_bytes()` | **严重缺口**：无 `vram_bytes()`（既未算 `pages` 也未算 `external_images`），未暴露 `external_images.len()` 与延迟队列字节数 |
| **托管/外部纹理 (`ExternalTextureManager` / `ExternalTextureSlots`)** | `DeviceLocal`（含导入外部句柄） | `external_texture.rs:116-122, 349-392`; `pipeline.rs:124-164`; `inspector.rs:54-71`; `frame.rs:2055-2176` | 仅 `pending_external_texture_destroys()`；`ExternalTextureSlots::used()` 为公开类型方法但 `Renderer` 未透出 | **严重缺口**：无活跃托管纹理数量与总字节、无延迟队列字节、无 `external_slots.used() / capacity` 透出；`register_external_texture()` 借用槽位未登记 `allocation_size`（`ExternalImageDesc::allocation_size` 仅用于校验） |
| **视频表面 (`VideoSurfaceManager`)** | `DeviceLocal` + `HostVisible` Staging 环 | `video.rs:1305-1350, 1502-1510, 1662`; `frame.rs:2574` | `staging_bytes()`（已计入 `staging_buffer_bytes`）；单帧上传结果返回 `vram_bytes` | 未暴露常驻活跃 `surfaces` 数量、常驻视频目标 VRAM 总字节与 `deferred_destroys` 字节 |
| **3D 视口 (`Viewport3DManager`)** | `DeviceLocal`（1x Resolve + 可选 4x MSAA Color + 1x/4x D32 Depth） | `viewport_3d.rs:148-164, 276-296, 478-488`; `frame.rs:2371-2381` | 仅 `viewport_ids()`、`pending_destroys()`、`take_pass_dispatches()` | **严重缺口**：完全无 VRAM 统计（含活跃 `attachments`、挂起 `pending_attachments`、延迟队列 `deferred_destroys`）；4x MSAA 下单 1080p 视口即占 ~66 MiB |
| **背景模糊 (`BackdropBlurPipeline`)** | `DeviceLocal`（`BlurTargets` 离屏池 + `BackdropScratch`） | `backdrop_blur.rs:175-259, 392-442`; `frame.rs:1932-1934` | 仅 `blur_pool_creation_count()`（累计创建次数） | 无当前活跃模糊槽位数/字节数、`deferred_destroys` 字节数及 `BackdropScratch` 中转颜色缓冲字节数 |
| **离屏主目标与每帧深度 (`RenderTarget` + `frame_depths`)** | `DeviceLocal` | `frame.rs:95-110, 273-278, 504, 610-646, 869-872` | 仅 `target.width`/`height` 公开 | 未统计 `target.color`、`target.depth`（`depth_alloc` 只增不缩）及 `frame_depths`（`frames_in_flight` 份 D32_SFLOAT）占用 |
| **交换链 (`Swapchain`)** | 驱动/呈现引擎显存 | `surface.rs:678-732, 1029-1067` | `format()`, `extent()`, `composite_alpha()`, `present_timeouts()` | **缺失 `image_count()`**（`images: Vec<vk::Image>` 私有）与估算显存字节；且生命周期在 `Renderer` 之外 |
| **瞬态环 (`TransientRing` + `ring_buffer`)** | `HostVisible` | `ring.rs:26-105`; `frame.rs:463-465, 538, 768-776, 2570` | `ring_buffer.size` 计入了 `staging_buffer_bytes()` | `Renderer` 未透出 `ring.slot_capacity()`、`ring.frame_used()`、`ring.high_water()`、`ring.overflows()`、`ring.total_allocated()` 及 `deferred_ring_destroys` 滞留字节 |
| **管线内部缓冲 (`keys/idx/sort_scratch/commands/counters/patches/lut/staging`)** | `DeviceLocal` + `HostVisible` | `frame.rs:164-239, 466-502, 777-868, 3324-3334` | **无任何统计接口** | ① `keys_a/b`、`idx_a/b`、`sort_scratch`、`commands`（DeviceLocal）未入账（默认 `capacity_primitives = 1M` 时多帧切片可达数十 MiB）；② `counters`/`patches`/`lut_buffer` 与 **`Renderer::staging`（16 MiB 起步，read_pixels 扩容后永不收缩）均漏计于 `staging_buffer_bytes()`** |

---

## 4. `FrameTiming`、`FrameStats` 与渲染管线单帧解剖缺口

### 4.1 现有管线阶段与观测机制

`Renderer::record_frame`（`frame.rs:1657-1928`）实际执行顺序如下：

```text
[Mark 0: TOP_OF_PIPE]  (frame.rs:1378, TimestampRing::begin_slot)
  0a. backdrop_blur.begin_frame()                      (frame.rs:1665)
  0b. bc7_atlas.record_pending_uploads()               (frame.rs:1674)
  0c. tile_atlas.record_pending_uploads()              (frame.rs:1681)
  0d. backdrop_blur.record_pending_texture_blurs()     (frame.rs:1688)
  1/2. Scatter Compute (if upload.patch_count > 0)     (frame.rs:1703-1736)
[Mark 1: COMPUTE_SHADER]                               (frame.rs:1738)
  2.5. viewport_3d.record_passes()                     (frame.rs:1750)
  3..7. 按条件执行 1 至多趟 Pass：
        - 若 canvas_count > 0：
            record_cull_sort_indirect(emit_marks=true) -> [Mark 2/3/4]
            begin_rendering -> opaque_core + uber_normal -> end_rendering
        - 若 ui_count > 0：
            - 有 Backdrop 分层 (tier_count > 0)：
                对每个 tier_z：record_cull_sort_indirect(emit_marks = !color_cleared && is_first)
                              -> Graphics -> record_backdrop_for_tier -> pass_reuse_barrier
                末段顶层 Overlay：record_cull_sort_indirect(emit_marks=false) -> Graphics
            - 无 Backdrop 分层：
                record_cull_sort_indirect(emit_marks = !color_cleared) -> Graphics -> record_backdrop
  8. 可选 finish_frame_scratch_copy / PRESENT 布局转换 (frame.rs:1894-1921)
[Mark 5: BOTTOM_OF_PIPE]                               (frame.rs:1925)
```

现有观测机制：
- **非阻塞按需时间戳**：`TimestampRing`（`timing.rs:155-330`）按 `frames_in_flight` 隔离槽位，`set_timing_enabled(false)` 时零查询录制；启用后在 `Renderer::render()` 头部等待旧槽围栏退役后调用 `try_read_retired()`（`frame.rs:1303-1305`）零阻塞读回 `FrameTiming`（`scatter_ms`/`cull_ms`/`sort_ms`/`indirect_ms`/`graphics_ms`/`total_ms`，`timing.rs:19-73`）。
- **非阻塞 GPU 计数器**：`render()` 头部读回退役槽的 `counters[1]`（`retired_draw_calls`）与 `counters[2]`（`retired_visible`，`frame.rs:1296-1302, 2821-2823`）。
- **CPU 帧统计**：`FrameStats`（`frame.rs:366-382`）记录 `submitted`/`visible`/`draw_calls`/`patches`/`bytes_uploaded`/`sort_dispatches`/`compute_dispatches`。

### 4.2 实现轻量单帧渲染解剖的 7 大核心缺口

1. **多 Pass 下 GPU `counters` 互相覆写，统计仅剩最后一个 Pass**：
   - `record_cull_sort_indirect()` 每次调用都在同一 `counters_offset` 执行 `cmd_fill_buffer(..., 64, 0)`（`frame.rs:1478-1482`）。
   - 在含 `PassLayer::Canvas` + `PassLayer::Ui` 或多段 `Backdrop`（`tier_count > 0`）的真实应用中，前序 Pass 的 `visible` 与 `draw_calls` 被后续 Pass 清零覆盖，宿主读回的 `retired_draw_stats()` 严重失真。
2. **固定 6 标记（`STAGE_MARKS = 6`）导致多阶段串账，且存在 `read_gpu_ms` Bug**：
   - `bc7_atlas` 上传、`tile_atlas` 上传与零拷贝纹理模糊全部落在 Mark 0→1，被误算入 `scatter_ms`（`frame.rs:1674-1698, 1738`）。
   - `viewport_3d.record_passes()` 落在 Mark 1→2，被误算入首个 Pass 的 `cull_ms`（`frame.rs:1750`）。
   - 仅首个 `record_cull_sort_indirect` 传入 `emit_marks = true`（`frame.rs:1771, 1804, 1876`），因此只要存在 Canvas Pass 或 Backdrop 分层，后续所有 Pass 的 Cull/Sort/Indirect/Graphics、所有 Backdrop Kawase 模糊与合成、以及 `BackdropScratch` 拷贝均被打包进 `graphics_ms`（Mark 4→5）。
   - **源码缺陷**：`Renderer::read_gpu_ms()`（`frame.rs:2857-2873`）第 2872 行返回 `Ok(ring.last_elapsed_ms(0, 1))`，实际只测了 Mark 0→1（Scatter 阶段）而非整帧 Mark 0→5。
3. **`FrameStats::draw_calls` 双重语义冲突**：
   - 录制期 CPU 侧在 `record_graphics()` 执行 `self.stats.draw_calls += 2`（`opaque_core` + `uber_normal`，`frame.rs:3308`），在 `BackdropBlurPipeline` 执行 `stats.draw_calls += 1`（`backdrop_blur.rs:1429`）；
   - 但在 `refresh_counters()`（`frame.rs:2919`）和 `read_pixels()`（`frame.rs:3387`）中，同一字段被直接覆写为 `counters[1]`（最后一次 `indirect.comp` 生成的 draw run 批次数），导致 `render()` 返回值与 `last_stats()` 语义完全不一致。建议拆分 `indirect_draw_runs`、`graphics_pass_count`、`backdrop_composite_draws`、`viewport_3d_passes`。
4. **剔除阶段无分因计数与图层/图元分布**：
   - `cull.comp`（`shaders/cull.comp:39-99`）依次执行 4 种剔除：Z 区间过滤（`43-45`）、视口 AABB 剔除（`77-80`）、`< 0.5px²` 亚像素剔除（`84-86`）、裁剪矩形剔除（`89-99`），但仅写入 `c[0]` 可见总数（`112`），无法诊断“大量图元是被裁切、出屏还是退化为亚像素”。
   - 同样缺少按 `PassLayer`（`Canvas`/`Ui`/`Overlay`/`Modal`/`Debug`，`data.rs:119-129`）和 `PrimType`（`data.rs:21-74`）的提交/可见分布。
5. **DrawCall 合批明细不可见且溢出静默丢弃**：
   - `indirect.comp`（`shaders/indirect.comp:100-143`）按 `(layer, barrier, variant)`（高 28 位 `key >> 36`）合并连续区间，写入最多 `MAX_DRAW_RUNS = 16` 条 `DrawIndirectCommand`（每条 16B，总计 256B）至 `DeviceLocal` 的 `commands` 缓冲（`frame.rs:835-842`）。
   - 当批次数超过 `MAX_DRAW_RUNS` 时（`indirect.comp:134-139`），着色器直接截断丢弃剩余图元，**既无溢出计数器/标志位，也无主机侧只读回看每个批次 `(first_instance, instance_count, key_prefix)` 的通道**。
6. **Backdrop Blur 与 3D 视口缺少逐帧结构化指标**：
   - 缺少每帧 `backdrop_request_count`、`backdrop_tier_count`、`kawase_dispatch_count`、`using_backdrop_scratch` 布尔状态、以及每个 `ViewportId` 独立渲染耗时与实际生效 MSAA 级别（可能已从 4x 回退至 1x，`viewport_3d.rs:43-50`）。
7. **中间纹理预览缺乏非阻塞路径与内部纹理接入能力**：
   - 现有像素回读接口（`Renderer::read_pixels` `frame.rs:3316`、`read_region_pixels` `frame.rs:2603`、`Viewport3DManager::readback_rgba8` `viewport_3d.rs:491`）均调用 `gpu.wait_idle()` 造成整条管线停顿，且 `AtlasSet::read_layer`（`atlas.rs:947`）同样走同步 `end_single_time`。
   - 内部中间纹理（`BlurTargets::textures` 模糊中间图、`BackdropScratch`、`frame_depths` 深度图、`TileAtlas`/`Bc7Atlas` 单页）未暴露任何只读 `ImageView` 或零拷贝 Bindless 预览槽映射，无法直接复用于已有的 `TextureInspectorParams`（`inspector.rs:210-292`：支持 R/G/B/A/Luminance 通道掩码、曝光、Gamma、范围映射与棋盘格）。

---

## 5. 三档按需零干扰演进路线建议

为在不改动渲染热路径、不引入帧内锁与停顿的前提下补齐上述缺口，建议按三档分级落地：

| 档位 | 触发条件 | 开销约束 | 覆盖能力与实现要点 |
| :--- | :--- | :--- | :--- |
| **L0（关闭 / 默认）** | 生产默认态 | **零查询、零分配、零锁** | `TimestampRing` 保持关闭；不额外拷贝 `commands`；不遍历 TLSF 物理块链 |
| **L1（轻量常驻遥测）** | 面板/状态栏常驻开启（如 1–4 Hz 采样） | 纯 CPU 整数求和 O(1) | ① 补齐 `GpuMemoryLedger`：为 `Bc7AtlasManager`/`ExternalTextureManager`/`Viewport3DManager`/`BackdropBlurPipeline`/`VideoSurfaceManager`/`RenderTarget`/`frame_depths` 及管线内部缓冲补 `vram_bytes()`，记录图像真实 `requirements.size`，将 `Renderer::staging` 补入 `staging_buffer_bytes()`，为 `Swapchain` 补 `image_count()`，透出 `TransientRing` 水位与 `EpochQuarantine` 指标；② 拆分 `FrameStats` 的 CPU 录制计数与 GPU 间接批次数；③ 修正 `read_gpu_ms()` 读 `(0, 5)` |
| **L2（按需性能剖析）** | 用户打开 Profiler / 内存拓扑面板 | 零阻塞退役槽读回；按 `topology_generation` 变更采样 | ① 扩展 `TimestampRing` 的 `marks_per_slot`（例如由 6 扩至 32，按固定语义或动态 `PassTimingSpan` 记录 Upload / 3D Viewport / 每趟 Pass 的 Cull-Sort-Indirect-Graphics / Backdrop Blur / Scratch Copy）；② 扩展 `Tlsf::collect_topology_into(&self, ...)` + `PersistentPool` 槽位/隔离态联查，精确计算 `largest_free`；③ 按 Pass 切片 `counters`（每帧槽位预留 `MAX_PASSES_PER_FRAME` × 64B）消除多 Pass 覆写 |
| **L3（单帧深度解剖 / 抓帧）** | 用户点击“捕获当前帧”单次触发 | 仅影响单次捕获帧，稳态帧零影响 | ① 利用每 Pass 已映射 `counters` 64B 中未用的 `c[3..15]` 记录 `indirect_overflow` 标志及（开启调试标志时）4 类剔除计数；② 单帧结束后通过异步 Staging 拷贝 256B `commands` + 批次前缀回读，输出完整 DrawCall 合批清单；③ 对内部中间纹理（Blur / Depth / Atlas 页）提供临时只读 Bindless 预览绑定（复用 `TextureInspectorParams`）或单帧异步 Staging 缩略图回读，避免 `wait_idle()` |

---

## 6. 一手源码索引清单

- **TLSF / 持久池 / 隔离队列**：`crates/unbound-gpu/src/tlsf.rs`（`MIN_BLOCK:20`, `BlockHeader:33`, `TlsfStats:86`, `FreeLists:119`, `largest_free:294`, `Tlsf:348`, `refresh_stats:426`, `blocks:648`）；`crates/unbound-gpu/src/pool.rs`（`Slot:41`, `PoolStats:71`, `PersistentPool:84`, `free:314`, `reclaim:337`, `tlsf_stats:373`, `parked_blocks:379`）；`crates/unbound-gpu/src/quarantine.rs`（`EpochQuarantine:25`, `parked_bytes:75`, `dropped:162`）。
- **显存与图集管理**：`crates/unbound-gpu/src/device.rs`（`GpuVramTelemetry:150`, `GpuConfig:652`, `query_vram_telemetry:2090`）；`crates/unbound-gpu/src/atlas.rs`（`AtlasKind:34`, `AtlasPage:77`, `AtlasTexture:189`, `AtlasSet:470`, `vram_bytes:574`, `staging_bytes:620`, `read_layer:947`）；`crates/unbound-gpu/src/tile_atlas.rs`（`TileAtlasAllocator:448`, `page_occupied_count:822`, `TileAtlasImage:843`, `TileAtlasManager:1020`, `staging_bytes:1681`, `vram_bytes:1757`）；`crates/unbound-gpu/src/bc7_atlas.rs`（`Bc7Image:119`, `Bc7AtlasManager:300`, `staging_bytes:885`, `active_page_count:941`）；`crates/unbound-gpu/src/external_texture.rs`（`ManagedExternalTexture:116`, `ExternalTextureManager:349`）；`crates/unbound-gpu/src/inspector.rs`（`ExternalImageDesc:54`, `ExtendedExternalSlots:94`, `TextureInspectorParams:210`）；`crates/unbound-gpu/src/video.rs`（`VideoSurfaceManager:1305`, `staging_bytes:1662`）；`crates/unbound-gpu/src/viewport_3d.rs`（`ViewportAttachments:148`, `Viewport3DManager:289`, `readback_rgba8:491`）；`crates/unbound-gpu/src/backdrop_blur.rs`（`BlurTexture:175`, `BackdropScratch:192`, `BlurTargets:246`, `BackdropBlurPipeline:392`, `stats:1316, 1429`）；`crates/unbound-gpu/src/surface.rs`（`Swapchain:678`, getters `1029-1067`）；`crates/unbound-gpu/src/ring.rs`（`TransientRing:26`, metrics `72-105`）；`crates/unbound-gpu/src/staging_policy.rs`（`AdaptiveStagingTracker:84`）。
- **时间戳、管线编排与着色器**：`crates/unbound-gpu/src/timing.rs`（`FrameTiming:19`, `TimestampSlotTracker:77`, `TimestampRing:155`, `TimestampScope:334`）；`crates/unbound-gpu/src/frame.rs`（`STAGE_MARKS:91`, `RenderTarget:95`, `FrameBufferSlices:164`, `FrameStats:366`, `GpuMemoryWatermark:386`, `Renderer:453`, `Renderer::new_shared:731`, `render:1288`, `record_cull_sort_indirect:1457`, `record_frame:1657`, `staging_buffer_bytes:2565`, `set_timing_enabled:2781`, `memory_watermark:2827`, `read_gpu_ms:2857`, `refresh_counters:2906`, `record_graphics:3235`, `read_pixels:3316`）；`crates/unbound-gpu/src/data.rs`（`PassLayer:119`）；`crates/unbound-gpu/shaders/cull.comp`（`39-115`）；`crates/unbound-gpu/shaders/indirect.comp`（`19-20, 100-144`）。
