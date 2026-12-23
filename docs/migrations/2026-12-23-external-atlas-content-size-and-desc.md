---
id: 2026-12-23-external-atlas-content-size-and-desc
kind: breaking
crates:
  - unbound-gpu
  - unbound-app
adrs: []
summary: ExternalImageDesc 新增 vk_image_flags_raw/vk_usage_flags_raw/vk_tiling_raw/vk_samples_raw/vk_image_type_raw 字段与 builder；TileAtlasOp::BlitCellFromExternal 新增 content_width/content_height 字段；新增 stage_*_with_content_size 接口并修正 tile_atlas_blit.comp 内容区与 Halo 钳边。
verification:
  - git diff --check
  - git grep -n "BlitCellFromExternal"
---

## 变更摘要

- **`unbound-gpu` — `ExternalImageDesc` 扩展 Vulkan 建图标志（#2764）**：
  - 新增 `vk_image_flags_raw`、`vk_usage_flags_raw`、`vk_tiling_raw`、`vk_samples_raw`、`vk_image_type_raw` 字段，并提供 `with_vk_image_flags`、`with_mutable_format`、`with_vk_usage_flags`、`with_vk_tiling`、`with_vk_samples`、`with_vk_image_type` 及 `resolved_vk_*` 解析方法；
  - `import_win32_sampled_image_non_blocking` 与 `import_win32_image_and_memory` 按需透传上述标志；`ExternalHeapCache` 新增 `key_allocation_size` 并在复用缓存堆时执行偏移/大小防越界校验。
- **`unbound-gpu` / `unbound-app` — 外部图集 Blit 透传 `content_width`/`content_height`（#2764）**：
  - `TileAtlasOp::BlitCellFromExternal` 新增 `content_width` 与 `content_height`（钳制在 `1..=tile_px`）；
  - `Renderer` 与 `TileAtlasGpu` 保留原有满格方法，新增 `stage_tile_atlas_cell_blit_from_external_with_content_size` / `stage_tile_atlas_cell_blit_from_borrowed_image_with_content_size`；
  - `tile_atlas_blit.comp` 推送常量（维持 32 字节）将 `_pad0/_pad1/_pad2` 调整为 `content_width/content_height/_pad0`，仅将源图写入 `[0, eff_w) × [0, eff_h)` 并向四边与右下空白区填充 Halo；
  - 核查并抽离 `compute_tile_blit_flags`：当前 `R8G8B8A8_SRGB` 页使用 `R8G8B8A8_UNORM` `storage_view`（无硬件写回编码），需保留 `ENCODE_SRGB`；若未来 `storage_view` 为 sRGB 则自动关闭以防双重编码。

## 迁移步骤

1. 下游构造 `ExternalImageDesc` 若使用结构体字面量，请改用 `ExternalImageDesc::from_format` / `from_vk_format` 配合 `with_*` builder，或补齐新增的 5 个字段默认值。
2. 下游若模式匹配 `TileAtlasOp::BlitCellFromExternal`，请解构 `content_width`、`content_height`（或使用 `..`）。
3. 在具备 `glslc` 的热机/CI 环境中需重新编译 `crates/unbound-gpu/shaders/spv/tile_atlas_blit.comp.spv` 并随 PR 或后续步骤确认二进制指纹同步。
