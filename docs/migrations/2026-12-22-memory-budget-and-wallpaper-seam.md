---
id: 2026-12-22-memory-budget-and-wallpaper-seam
kind: breaking
crates:
  - unbound-backdrop
  - unbound-gpu
  - unbound-icons
  - unbound-text
  - unbound-vector
  - unbound-app
adrs:
  - ADR-0049
  - ADR-0083
  - ADR-0116
summary: 内存预算与壁纸加载接缝收口（Spec #2700 / 工单 #2701–#2705）：将 load_wallpaper 与 load_wallpaper_for_query 改为显式接收 max_dim: u32 并即时释放原图；新增 clear_wallpaper_cache、TextCache 与 DEFAULT_TEXT_CACHE_BUDGET_BYTES、AtlasSet 可变页阶梯（512→1024→2048）查询与扩容接口、IconAtlas 阶梯页同步接口、SvgPathCache::with_capacity 与空闲内存回收钩子。
verification:
  - python3 scripts/check_bare_allow.py
  - python3 scripts/check_utf8_slice.py
  - python3 scripts/check_adr_refs.py
---

## 变更摘要

本迁移条目对应 `unbound-ui` `perf/mem-under-50mb` 内存收口（Spec `#2700` / 工单 `#2701`–`#2705`，关联 [ADR-0049](../adr/0049-multi-window-atlas-isolation-and-split-pane-clip.md)、[ADR-0083](../adr/0083-devtools-vram-inspector-and-zero-copy-preview.md)、[ADR-0116](../adr/0116-render-pipeline-debugger-frame-panel-and-mcp.md)）：

- **`unbound-backdrop`（破坏性签名变更）**：将壁纸降采样下推至加载接缝，解码后立即释放全分辨率原图与原始字节缓冲；缓存键纳入 `(modified, len, max_dim)`。
- **`unbound-gpu`**：`AtlasSet` 引入可变页尺寸阶梯 `512 → 1024 → 2048`；未满尺阶梯页（`512`/`1024`）创建时附带 `TRANSFER_SRC` 以便无损 GPU-to-GPU 扩容拷贝，满尺 `2048` 页默认省略 `TRANSFER_SRC` 以保留硬件隐式压缩；`enqueue_upload_batch` 仅预分配未分配页，将扩容替换延后至持有 `cmd` 的 `record_pending_uploads_inner`。`GpuConfig::default()` 收口至轻量默认预算（`pool=2 MiB` / `ring=1 MiB` / `INITIAL_CAPACITY_PRIMITIVES=32_768`），`DepthAttachment` 改为单实例共享并按需开关 `TRANSFER_SRC`。
- **`unbound-text`**：合并四套双代缓存为统一字节预算的 `TextCache`（默认 `2 MiB`）；`AtlasConfig::default().page_size` 从硬编码 `2048` 对齐为 `512`（与 `AtlasSet::INITIAL_PAGE_SIZE` 一致）；`shared_font_db` 优先直扫系统字体目录消除双份 `fontdb::Database` 峰值。
- **`unbound-icons`**：支持可变页阶梯 `IconAtlas::new_with_initial_page_size` 与 `sync_page_size`，并在 `window_runner` 图集批次上传成功后同步页尺寸与缓存 UV。
- **`unbound-vector` / `unbound-app`**：`SvgPathCache` 增加有界 LRU 上限（默认 `512`）；`window_runner` 新增线程安全的 `set_idle_memory_reclaim_hook` 空闲回收钩子。

## 破坏性符号与替代映射表

| 旧符号 / 旧签名 | 变更类型 | 新符号 / 新签名 | 说明 |
| :--- | :--- | :--- | :--- |
| `unbound_backdrop::load_wallpaper()` | 破坏性签名变更 | `pub fn load_wallpaper(max_dim: u32) -> Option<RgbaImage>` | 显式传入降采样目标最大边长，避免常驻全分辨率壁纸原图。 |
| `unbound_backdrop::load_wallpaper_for_query(query)` | 破坏性签名变更 | `pub fn load_wallpaper_for_query(query: &str, max_dim: u32) -> Option<RgbaImage>` | 同上，支持指定壁纸查询键与降采样上限。 |

## 新增公开接口

| 模块 | 新增符号 | 说明 |
| :--- | :--- | :--- |
| `unbound-backdrop` | `clear_wallpaper_cache()` | 主动清理进程级壁纸解码缓存。 |
| `unbound-gpu::atlas` | `atlas_page_usage_for_size(size, readback_enabled)` | 计算阶梯页图像用途（`< 2048` 附带 `TRANSFER_SRC`，`2048` 默认省略）。 |
| `unbound-gpu::atlas` | `AtlasSet::{page_size, page_size_or_initial, page_uv_rect, page_vram_bytes, grow_page}` | 查询与显式扩容可变页尺寸阶梯（`512 → 1024 → 2048`）。 |
| `unbound-text` | `TextCache`, `DEFAULT_TEXT_CACHE_BUDGET_BYTES` | 统一字节预算（默认 `2 MiB`）的 `O(1)` LRU 文本缓存。 |
| `unbound-icons` | `IconAtlas::{new_with_initial_page_size, sync_page_size}` | 对齐 GPU 图集页阶梯并在扩容后同步缓存 UV。 |
| `unbound-vector` | `SvgPathCache::with_capacity(capacity)` | 有界 LRU SVG 路径缓存构造入口。 |
| `unbound-app` | `set_idle_memory_reclaim_hook(hook)` | 窗口最小化/隐藏/遮挡时触发的可选空闲内存回收钩子。 |

## 下游消费方适配步骤

1. 更新所有 `load_wallpaper` / `load_wallpaper_for_query` 调用方，显式传入目标 `max_dim: u32`（例如 `mica.rs` 按逻辑/物理尺寸上限降采样）：

   ```rust
   // 旧代码
   let img = unbound_backdrop::load_wallpaper();

   // 新代码
   let img = unbound_backdrop::load_wallpaper(1024);
   ```

2. 若外部测试或渲染器直接构造 `AtlasSet` 并上传自定义图块，请使用 `atlases.page_size_or_initial(kind, layer)` 而非硬编码 `PAGE_SIZE`（`2048`）计算归一化 UV。
3. 若业务宿主自持 `IconAtlas` 与 `AtlasSet`，在每帧图集上传完成后调用 `icon_atlas.sync_page_size(format, layer, size)` 以保持扩容后 UV 一致。
