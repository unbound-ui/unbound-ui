# DevTools 现有 i18n、性能面板、控制面与宿主资源上传 API 命名接入点调研报告

> 调研日期：2026-12-09  
> 基线提交：`8d9f767`（`unbound-ui/unbound-ui`）  
> 关联寻路地图：[#968](https://github.com/unbound-ui/unbound-ui/issues/968) · 调研工单：[#970](https://github.com/unbound-ui/unbound-ui/issues/970)  
> 调研范围：`crates/unbound-widgets/src/devtools/`、`crates/unbound-ui/src/`、`crates/unbound-app/src/`、`crates/unbound-asset/src/`、`crates/unbound-gpu/src/`、`crates/unbound-agent/src/` 一手源码。

---

## 1. 核心结论摘要

1. **DevTools 顶层面板扩展点清晰，但 `perf_emit.rs` 存在约 30 处残留硬编码英文文案**：新增顶层 `DevToolsPanel::Vram` 需串联 `unbound-widgets`（`DevToolsPanel`、`DevToolsHitTarget`、`DevToolsAction`、`DevToolsState`、`DevToolsSnapshot`、`DevToolsStrings`、`compute_panel_layout`、`emit_toolbar`）与 `unbound-app`（`devtools_host.rs`、`inspector.rs`、`control_plane`、`ctl`）共约 12 处枚举匹配点；`DevToolsStrings` 已采用 `lang-allow` 零分配静态双语表模式（`EN_US` / `ZH_CN`），但 `perf_emit.rs` 中各阶段图例、录制摘要、RAM/VRAM 分类账行标签与单帧捕获摘要仍有大量硬编码英文未接入 `DevToolsStrings`。
2. **全仓当前尚无任何 `debug_label` / 命名元数据接入，且底层描述符含 `Copy` 约束**：宿主应用创建外部 RGBA8 纹理、TileAtlas 瓦片、BC7 压缩纹理、视频表面与 3D 视口均经由 `unbound-app`（`AssetHub`、`TileAtlasPool`、`WindowRunner` / `MultiWindowCoordinator`）和 `unbound-gpu`（`FrameRenderer`、`CustomViewportPass`）进入；`unbound-ui` Facade 仅封装了 `UiCanvas::image` 与 `IconAtlas`。因 `ManagedExternalTextureDesc` 与 `ViewportRenderPassDesc` 均派生了 `Copy`，向后兼容的最优方案是「**句柄侧元数据表 + 可选 setter / `*_labeled` 增量方法 + `CompressedTexturePayload::with_debug_label` + `CustomViewportPass::debug_label()` 默认方法**」，零破坏性改动即可覆盖全量宿主动态资源。
3. **控制面已有 `/devtools/navigate` 与 `/perf/memory`，PNG 编码就绪但 4 类 GPU 纹理缺 `TRANSFER_SRC`**：`unbound-app` 控制面已具备只读查询与导航协议，并内置 `encode_rgba_png`（基于工作区已引入的 `png = "0.18"`）；但 GPU 侧仅 `AtlasTexture`（Glyph/Image）、`Viewport3D` Resolve 颜色目标与 `BackdropBlur` 附带 `vk::ImageUsageFlags::TRANSFER_SRC`，而 `ExternalTextureManager`、`TileAtlasManager`、`Bc7AtlasManager`、`VideoSurfaceManager` 均缺 `TRANSFER_SRC`（且 BC7 为块压缩格式不可直接拷贝为 RGBA8 PNG），导出 PNG 需补 `TRANSFER_SRC` 或统一走轻量离屏渲染回读通道。此外，独立窗口（`DevToolsWindowSurface`）虽共享同一 `Arc<Gpu>`（同 `VkDevice`），却持有独立 `Renderer` 与 Bindless 描述符集，零拷贝预览需做跨 `Renderer` 的 `vk::ImageView` 瞬态槽位镜像。

---

## 2. 问题一：DevTools 现有架构扩展点与硬编码英文盘点

### 2.1 顶层面板（`DevToolsPanel`）与全仓匹配点

`DevToolsPanel` 当前仅包含 `Elements` 与 `Performance` 两个变体（`crates/unbound-widgets/src/devtools/mod.rs:652–681`）。新增 `DevToolsPanel::Vram` 的精确改动面如下：

| 层级 | 文件与行号 | 符号 / 位置 | 当前行为与扩展要求 |
| :--- | :--- | :--- | :--- |
| 枚举与标签 | `crates/unbound-widgets/src/devtools/mod.rs:652–681` | `DevToolsPanel`、`ALL: [Self; 2]`、`label()`、`localized_label()` | 扩充 `Vram` 变体，更新 `ALL` 长度为 3，并在 `localized_label` 映射至 `strings.panel_vram` |
| 热区键编解码 | `crates/unbound-widgets/src/devtools/mod.rs:835, 1126–1130, 1329–1332` | `DevToolsHitTarget::PanelTab`、`devtools_panel_tab_key()`、`decode_devtools_key()` | 新增 `STATIC_PANEL_VRAM` 静态保留键并在双向映射中补齐分支 |
| 状态与动作 | `crates/unbound-widgets/src/devtools/mod.rs:1577–1612, 1688–1703, 1982–2089, 2913–2938` | `DevToolsSnapshot`、`DevToolsAction`、`DevToolsState`、`apply_action()` | `DevToolsSnapshot` 增挂按需显存资源树/预览元数据快照；`DevToolsState` 新增 `Vram` 面板选中项、树/列表模式、搜索过滤、预览缩放/平移/通道过滤与瞬态滚动状态（严格遵守 ADR-0062 `ScrollPersistence::Ephemeral`，参照 `mod.rs:2058–2064, 2099`） |
| 布局与绘制调度 | `crates/unbound-widgets/src/devtools/emit.rs:222, 690, 1048, 1125, 1730` | `compute_panel_layout()`、`emit_devtools_panel_with_shaper_and_char_measurer()`、`emit_devtools_highlight_overlay()`、`emit_toolbar()` | `Performance` 当前走单主区全宽布局（`tab_bar_rect` + `detail_rect`，无 `search_bar`/`tree_rect`）；`Vram` 需决定走独立左右/上下分栏（资源树/列表 + 预览画布 + 详情检查器）还是复用 `layout.tree_rect`/`detail_rect` |
| 顶栏 Tab 与图标 | `crates/unbound-widgets/src/devtools/emit.rs:1871–1951` | `emit_toolbar()` | 已按 `DevToolsPanel::ALL` 动态计算自适应宽度与极窄（`< 300px`）省图标策略，仅需在 `emit.rs:1948–1951` 为 `Vram` 补充 `FluentIcon` 映射 |
| 宿主采集开关 | `crates/unbound-app/src/devtools_host.rs:55, 119, 601, 2319`<br>`crates/unbound-app/src/inspector.rs:746` | `DevToolsHost`、`Inspector` | 按需采集守卫：仅当 `open && active_panel == DevToolsPanel::Vram` 时拉取显存资源拓扑快照，未打开时零遍历开销（ADR-0071）；`Performance > Memory & VRAM` 保留快捷跳转至 `DevToolsPanel::Vram` 的按钮 |
| 控制面与 CLI | `crates/unbound-app/src/control_plane/protocol.rs:1072–1078`<br>`crates/unbound-app/src/control_plane/bridge.rs:1395–1438`<br>`crates/unbound-app/src/ctl/mod.rs:2000–2002` | `DevToolsPanelTarget`、`apply_devtools_navigate_targets()`、`unbound-ctl devtools` | 扩充 `DevToolsPanelTarget::Vram` 及 CLI 字符串 `"vram"` |

### 2.2 `DevToolsStrings`（`i18n.rs`）现状与扩展规范

- **设计模式**：`crates/unbound-widgets/src/devtools/i18n.rs:1–667` 首行带 `//! lang-allow: built-in DevTools i18n strings` 豁免代码语言守卫，以零分配静态常量结构体 `DevToolsStrings`（`EN_US` / `ZH_CN`）提供全部文案，运行时由 `AppContext::locale()` 同步至 `DevToolsState::locale`（`DevToolsLocale::from_locale_tag`）实现热切换。
- **重导出链路**：`unbound-widgets::DevToolsStrings`（`crates/unbound-widgets/src/lib.rs:132`）→ `unbound-app::DevToolsStrings`（`crates/unbound-app/src/lib.rs:61`, `prelude.rs:86`）→ `unbound-ui::DevToolsStrings`（`crates/unbound-ui/src/lib.rs:108`）。
- **现有字段覆盖**：已覆盖工具栏、停靠菜单、多窗口目标菜单、Elements/Styles/A11y/Events/Perf 页签、右键菜单、Performance 顶层与子视图标题及部分指标，共约 150 个 `&'static str` 字段（`i18n.rs:43–346`）。

### 2.3 残留硬编码英文字符串精确清单

#### A. `crates/unbound-widgets/src/devtools/perf_emit.rs`（高优先级，须清零）

| 行号 | 所属函数 | 硬编码英文内容 | 性质与建议处理 |
| :--- | :--- | :--- | :--- |
| `439`, `891`, `1788` | `emit_timeline_subview` / `emit_last_recording_card` / `emit_capture_summary_card` | `"N/A"` | 接入 `strings.perf_na`（或复用 `strings.perf_unavailable`） |
| `661` | `emit_timeline_charts_and_stages` | `"Budget {budget_ms:.1}ms"` | 预算标签接入 `strings.perf_budget` |
| `680–684` | `emit_timeline_charts_and_stages` | `"Tick"`, `"View"`, `"Layout"`, `"Upload"`, `"Render"` | CPU 5 阶段图例接入 `strings.perf_stage_cpu_*` |
| `704–708` | `emit_timeline_charts_and_stages` | `"Scatter"`, `"Cull"`, `"Sort"`, `"Indirect"`, `"Graphics"` | GPU 5 阶段图例接入 `strings.perf_stage_gpu_*` |
| `893–921` | `emit_last_recording_card` | `"Duration"`, `"Frames"`, `"{} active / {} total"`, `"Dropped"`, `"{} (spikes: {})"`, `"FPS / 1% Low"`, `"Avg / P95 / Max"`, `"Avg GPU"`, `"Peak Prims / Draws"`, `"Total Upload"` | 录制摘要全部 8 组键值与单位模板接入 `DevToolsStrings` |
| `964` | `emit_last_recording_card` | `"Click Record to capture a session summary"` | 空态引导文案接入 `strings.perf_recording_empty` |
| `1136–1140` | `emit_ram_card` | `"UiWorld"`, `"Layout Cache"`, `"Glyph Cache"`, `"Scene Buffer"`, `"Resource Cache"` | 框架 RAM 子系统账本行名接入 `strings.perf_ram_*` |
| `1150–1152` | `emit_ram_card` | `"Custom"`, `"{name}: {} / peak {}"` | 分配器回退名与峰值模板接入 `DevToolsStrings` |
| `1238–1284` | `emit_vram_card` | `"Device Local"`, `"Persistent Pool"`, `"Transient Ring"`, `"Staging"`, `"Atlases (Glyph/Img/Tile/BC7)"`, `"Surfaces (3D/Blur/Vid/Swap)"`, `"Tracked Total"` | GPU VRAM 分类账全部 7 项行名接入 `strings.vram_cat_*`（与新 `VRAM` 面板共享同一套分类译名） |
| `1480`, `1498`, `1526` | `emit_tlsf_grid_card` | `"Capacity / Used"`, `"{:.1}% ({} free / {} blocks)"`, `"{} (gen #{})"` | TLSF 卡片指标标签与模板接入 `DevToolsStrings` |
| `1791–1818` | `emit_capture_summary_card` | `"Frame / Viewport"`, `"Primitives (Vis / Cull)"`, `"Draw Calls / Indirect"`, `"CPU / GPU Time"`, `"avg {:.2}x / max {}x"` | 单帧捕获摘要 5 组字段名与均值/峰值模板接入 `DevToolsStrings` |
| `1950` | `emit_capture_passes_card` | `"{} [{}] - {} prims, {} draws"` | Pass 行摘要词 `prims` / `draws` 接入 `DevToolsStrings` |

#### B. `crates/unbound-widgets/src/devtools/emit.rs` 与 `mod.rs`（附带发现）

| 文件与行号 | 硬编码英文内容 | 说明 |
| :--- | :--- | :--- |
| `emit.rs:2504`, `2506` | `"No UI nodes"`, `"No matching nodes"` | Elements 树空态提示，建议一并收入 `DevToolsStrings` |
| `emit.rs:4723` | `"No node selected"` | 底栏面包屑未选中提示，可复用 `strings.select_node_hint` 或独立字段 |
| `emit.rs:4173`, `4216`, `4218` | `"[#{} STOP]"`, `hops={}` | Events 轨迹冒泡标记，按需本地化 |
| `emit.rs:3624, 3640, 3656, 3704` | `"margin"`, `"border"`, `"padding"`, `"content"` | 标准 CSS 盒模型专有名词，建议保持英文（与 Chrome DevTools 一致） |
| `mod.rs:3222–3274` | `"Display Name: ..."`, `"Role: ..."`, `"FPS: ..."` 等 | `copy_tab_summary` 纯文本剪贴板摘要（面向开发者/Issue 粘贴），建议保留英文或明确约定是否随 locale 切换 |

---

## 3. 问题二：宿主资源创建/上传公开 API 盘点与 `debug_label` 兼容方案

### 3.1 全仓公开资源上传与注册入口矩阵

全仓当前**零处**存在 `debug_label` / `debug_name` / Vulkan `VK_EXT_debug_utils` 对象命名接入（经 `git grep "debug_label\|debug_name\|object_name" crates/` 核实为空）。按资源大类盘点全部公开入口如下：

| 资源类型 | 宿主直接调用入口（`unbound-app` / `unbound-ui`） | 底层渲染器/载荷入口（`unbound-gpu` / `unbound-asset`） | 关键类型与 `Copy` 约束 |
| :--- | :--- | :--- | :--- |
| **1. 独立外部 RGBA8 纹理** | `AssetHub::upload_external_rgba8`（`crates/unbound-app/src/assets.rs:467`）<br>`AssetHub::upload_external_rgba8_with_sampler`（`assets.rs:485`）<br>`AssetHub::update_external_rgba8`（`assets.rs:590`）<br>`UiCanvas::image` 仅消费已有 `slot: u32`（`crates/unbound-ui/src/canvas.rs:144`） | `Renderer::upload_external_rgba8`（`crates/unbound-gpu/src/frame.rs:2253`）<br>`Renderer::register_external_texture`（`frame.rs:2199`）<br>`ManagedExternalTextureDesc`（`crates/unbound-gpu/src/external_texture.rs:21`） | `ExternalTextureHandle(u64)` 为 `Copy`；`ManagedExternalTextureDesc` **派生了 `Copy`**（`external_texture.rs:20`），不可直接加 `String` 字段 |
| **2. TileAtlas 瓦片子项** | `AssetHub::tile_atlas_mut()`（`assets.rs:1064`）→<br>`TileAtlasPool::upload_tile`（`crates/unbound-app/src/tile_assets.rs:287`）<br>`TileAtlasPool::upload_tile_with_content_size`（`tile_assets.rs:297`）<br>`TileAtlasPool::update_tile`（`tile_assets.rs:328`） | `Renderer::create_tile_atlas_page`（`frame.rs:2683`）<br>`Renderer::stage_tile_atlas_cell`（`frame.rs:2705`）<br>`TileAtlasManager`（`crates/unbound-gpu/src/tile_atlas.rs:1020`） | `TileAtlasHandle(u64)` 为 `Copy`；元数据存于 `TileAtlasPool::entries` 哈希表，易于附加 `debug_label` |
| **3. BC7 Atlas 缩略图与独立 BC7 纹理** | `AssetHub::submit_compressed_bc7`（`assets.rs:1001`）<br>`AssetHub::submit_compressed_bc7_for`（`assets.rs:1014`） | `CompressedTexturePayload`（`crates/unbound-asset/src/compressed.rs:188`）<br>`Renderer::create_bc7_atlas_page` / `stage_bc7_atlas_subregion`（`frame.rs:2590, 2604`）<br>`Renderer::upload_external_bc7`（`frame.rs:2637`） | `CompressedTexturePayload` **非 `Copy`**（已持有 `Vec<u8>` 且全部字段私有），可直接增量扩展 `debug_label: Option<String>` 及 builder |
| **4. 视频表面（RGBA 输出 + YUV 输入）** | `AssetHub::create_video_surface`（`assets.rs:750`）<br>`AssetHub::submit_video_frame`（`assets.rs:757`）<br>`ViewBuilder::video_surface`（`crates/unbound-app/src/lib.rs:7272`，接收 `VideoSurfaceDesc`） | `VideoFramePayload`（`crates/unbound-asset/src/video.rs:421`）<br>`Renderer::upload_video_frame`（`frame.rs:2347`） | `VideoSurfaceHandle(u64)` 为 `Copy`；`VideoSurfaceDesc` 已有 `with_alt(impl Into<String>)`（`crates/unbound-app/src/video.rs:289`），但生命周期在视图层而非句柄层 |
| **5. 3D 视口（Resolve + MSAA + Depth）** | `WindowRunner::with_viewport_pass_factory` / `register_viewport_pass_factory`（`crates/unbound-app/src/window_runner.rs:897, 930`）<br>`MultiWindowCoordinator::register_viewport_pass_factory`（`crates/unbound-app/src/multi_window.rs:411`）<br>`ViewBuilder::viewport_3d` / `viewport_3d_with_layout`（`crates/unbound-app/src/lib.rs:7408, 7429`） | `CustomViewportPass` trait（`crates/unbound-gpu/src/custom_pass.rs:416`）<br>`ViewportRenderPassDesc`（`custom_pass.rs:336`）<br>`Renderer::register_viewport_pass`（`frame.rs:2484`） | `ViewportRenderPassDesc` **派生了 `Copy`**（`custom_pass.rs:335`）；`CustomViewportPass` trait 可直接添加带默认实现的方法 |
| **6. 异步 PNG / 字体 / 图标图集** | `AssetHub::request_png` / `request_font`（`assets.rs:324, 329`）<br>`ViewContext::request_png`（`crates/unbound-app/src/lib.rs:10527`）<br>`IconAtlas`（`crates/unbound-ui/src/lib.rs:74`） | `AtlasSet::upload` / `upload_batch`（`crates/unbound-gpu/src/atlas.rs:661, 679`）<br>`AtlasUpload`（`atlas.rs:374`） | `AssetId(u64)` 为 `Copy`；框架内置 Glyph/Image/Icon 图集页走 `DevToolsStrings` 静态命名，子项可由 `AssetHub` 旁路表记录标签 |

> 说明：`unbound-ui` Facade（`crates/unbound-ui/src/lib.rs`）面向轻量桌面应用，不直接暴露 `AssetHub`、`TileAtlasPool`、`Bc7AssetPool`、`VideoSurfaceHandle` 或 `Viewport3D`；使用上述高阶显存资源的宿主均通过 `unbound-app`（含 `prelude`）与 `unbound-gpu` 接入。

### 3.2 双层命名（`debug_label`）向后兼容改动面评估

为保证 **100% 源码向后兼容**（不破坏任何现有调用签名与 `Copy` 语义），推荐采用「**元数据旁路存储 + 非破坏性增量入口**」方案：

1. **句柄侧元数据存储（统一使用 `Option<Arc<str>>` 降克隆开销）**：
   - `AssetHub`（`assets.rs`）：在 `ExternalTextureRecord` 增设 `debug_label: Option<Arc<str>>`；为 `AssetId`（PNG / 字体）维护 `asset_labels: FxHashMap<AssetId, Arc<str>>`（随释放/失效清理）。
   - `TileAtlasPool`（`tile_assets.rs`）：在内部 `TileEntry` 记录增设 `debug_label: Option<Arc<str>>`。
   - `Bc7AssetPool`（`bc7_assets.rs`）：从 `CompressedTexturePayload::debug_label()` 提取并存入 BC7 资产元数据条目，驱逐/释放时同步回收。
   - `VideoSurfaceManager`（`crates/unbound-app/src/video.rs:383`）：在内部 `VideoSurfaceEntry` 增设 `debug_label: Option<Arc<str>>`。
   - `Viewport3DManager`（`crates/unbound-gpu/src/viewport_3d.rs:295`）：在注册 Pass 时读取 `pass.debug_label()` 并缓存在视口条目中。
2. **公开 API 增量入口（零破坏）**：
   - **独立 Setter（支持创建后动态改名，如视频复用句柄切换播放源）**：
     - `AssetHub::set_external_texture_label(&mut self, handle: ExternalTextureHandle, label: impl Into<Arc<str>>)`
     - `AssetHub::set_video_surface_label(&mut self, handle: VideoSurfaceHandle, label: impl Into<Arc<str>>)`
     - `AssetHub::set_asset_label(&mut self, id: AssetId, label: impl Into<Arc<str>>)`
     - `TileAtlasPool::set_tile_label(&mut self, handle: TileAtlasHandle, label: impl Into<Arc<str>>)`
   - **创建期一步到位便捷方法（可选）**：`upload_external_rgba8_labeled`、`create_video_surface_labeled`、`upload_tile_labeled`、`request_png_labeled`（内部直接委托原方法 + setter，无代码重复）。
   - **载荷与 Trait 原生扩展（零破坏）**：
     - `CompressedTexturePayload`（`crates/unbound-asset/src/compressed.rs:188`）：新增私有字段 `debug_label: Option<String>`，公开 `pub fn with_debug_label(mut self, label: impl Into<String>) -> Self` 与 `pub fn debug_label(&self) -> Option<&str>`。
     - `CustomViewportPass`（`crates/unbound-gpu/src/custom_pass.rs:416`）：新增默认方法 `fn debug_label(&self) -> Option<&str> { None }`，所有现有实现无需修改即可编译通过。
3. **双层回退规则**：当 `debug_label` 为 `Some(label)` 且非空时展示宿主业务标签；为 `None` 时由 DevTools 按 `DevToolsStrings` 本地化模板生成回退名（如 `External Texture #42 (1920×1080)` / `外部纹理 #42 (1920×1080)`），确保框架与宿主命名体系彻底解耦。

---

## 4. 问题三：控制面协议、无头测试与 GPU 读回 / PNG 导出能力现状

### 4.1 现有内置控制面（ControlPlane）与 `unbound-agent` 协议边界

1. **HTTP/IPC 控制面（`crates/unbound-app/src/control_plane/` + `crates/unbound-app/src/ctl/mod.rs`）**：
   - 现有与 DevTools / 性能 / 显存直接相关的端点清单（`crates/unbound-app/src/control_plane/server.rs:691, 1016–1207`）：
     - `GET /inspect`（`server.rs:1016`, `bridge.rs:661, 1162`）：返回语义树与布局诊断；
     - `GET /perf/snapshot`（`server.rs:1026`, `bridge.rs:1204`, `protocol.rs:871`）：只读返回 FPS、1% Low、P95、GPU 耗时、图元/DrawCall 与 `vram_tracked_bytes`（严禁调用 `settle_runtime` 保护静止零功耗）；
     - `GET /perf/memory?buckets=N`（`server.rs:1036`, `bridge.rs:1239`, `protocol.rs:982`）：只读返回 `RamLedger` + `VramLedgerSnapshot` + 可选 `PerfTlsfSummary`（首次若无拓扑则登记按需导出）；
     - `POST /perf/record/start`、`POST /perf/record/stop`、`POST /perf/capture-frame`、`POST /perf/diff`（`server.rs:1070–1173`）；
     - `POST /devtools/navigate`（`server.rs:1174`, `bridge.rs:1364–1444`, `protocol.rs:1098–1126`）：支持切换 `open`、`panel`（`DevToolsPanelTarget`）、`perfView`（`PerformanceSubViewTarget`）、`highlightNodeKey`、`highlightPrimitive`；
     - `GET|POST /screenshot`（`server.rs:691`）：窗口/区域/桌面截图并返回 PNG（Base64 或写文件）。
   - **面向显存专项检查器的控制面扩展建议**：
     - 扩展 `DevToolsPanelTarget` 增加 `Vram`（向后兼容现有 `elements` / `performance`）；
     - 新增只读端点 `GET /perf/vram/resources`（或扩展 `/perf/memory?includeResources=true`），按需返回全量已追踪显存资源清单（含框架分类、宿主 `debug_label`、尺寸、格式、Bindless 槽位、精确字节数与图集子项汇总），严格沿用 `PerfMemory` 的「不触发 `settle_runtime`」零功耗约定。
2. **`unbound-agent` 的职责边界**：
   - 经查证 `crates/unbound-agent/src/lib.rs:1–45` 及全目录源码，`unbound-agent` **刻意不包含任何 DevTools 或 Perf 专用查询协议**——其定位是与 `unbound_a11y::Semantics` 恒等的语义自动化层（`AgentRequest` / `SemanticAction` / `Assertion`）及离屏像素断言辅助（`pixel.rs:224` 调用 `renderer.read_pixels()`）。DevTools 与性能观测协议统一归口在 `unbound-app::control_plane` 与 `unbound-ctl`（`crates/unbound-app/src/ctl/mod.rs`）。
3. **无头测试现状**：
   - `crates/unbound-app/tests/integration/devtools_perf_suite.rs` 已建立完整的无头 DevTools + ControlPlane 回归套件，覆盖三档遥测解耦（`L125`）、观察者效应隔离（`L264`）、TLSF 桶投影与 RAM/VRAM 降级（`L340`）、单帧捕获（`L446`）以及原始 HTTP 往返测试 `/perf/*` + `/devtools/navigate`（`L552`）。
   - `OffscreenHarness`（`crates/unbound-app/src/testing/offscreen.rs`）已具备真实 Vulkan 离屏渲染、`register_viewport_pass`（`L391`）、`read_pixels`（`L576, 1346`）与 `save_png`（`L238`），可直接承接未来 `VRAM` 面板的渲染与回读自动化验收。

### 4.2 GPU 纹理读回（`TRANSFER_SRC`）与 PNG 编码能力矩阵

#### A. PNG 编码依赖与现成封装

- **工作区依赖已就绪**：根 `Cargo.toml:73` 已声明 `png = { version = "0.18", default-features = false }`，且 `crates/unbound-app/Cargo.toml:44` 已直接依赖 `png.workspace = true`，无需引入任何新第三方 crate。
- **现成编码函数**：`crates/unbound-app/src/control_plane/bridge.rs:1690–1714` 已实现 `pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String>`（支持 RGBA8 8-bit 编码与长度校验）；`crates/unbound-app/src/testing/offscreen.rs:238–256` 另有 BGRA→RGBA 落盘封装。
- **架构分层**：`unbound-widgets` 不依赖 `png` 且严禁磁盘 I/O（ADR-0062），PNG 导出动作由 `DevToolsAction` 抛回 `unbound-app` 宿主执行 GPU 读回 → `encode_rgba_png` → 系统保存对话框/指定路径落盘。

#### B. 各 GPU 纹理/表面 `vk::ImageUsageFlags` 与读回现状核查

| 资源类别 | 创建位置（文件与行号） | 当前 `vk::ImageUsageFlags` | 现有读回 API | 导出 PNG 所需改动 |
| :--- | :--- | :--- | :--- | :--- |
| **Glyph R8 / Image RGBA8 图集** | `crates/unbound-gpu/src/atlas.rs:109–111` | `SAMPLED \| TRANSFER_DST \| TRANSFER_SRC` | `AtlasSet::read_layer`（`atlas.rs:947`） | **已就绪**（R8 导出时扩展为灰度或 RGBA8 即可） |
| **3D 视口 Resolve 颜色目标** | `crates/unbound-gpu/src/viewport_3d.rs:186–188` | `COLOR_ATTACHMENT \| SAMPLED \| TRANSFER_SRC` | `Renderer::readback_viewport_rgba8`（`frame.rs:2570`） | **已就绪** |
| **离屏帧目标 / BackdropBlur** | `frame.rs:729, 1364, 1392`<br>`backdrop_blur.rs:221` | 均含 `TRANSFER_SRC` | `Renderer::read_pixels` / `read_region_pixels`（`frame.rs:3644, 2911`） | **已就绪**（注意 `B8G8R8A8_SRGB` 需 B/R 互换） |
| **独立外部 RGBA8 纹理（含模糊输出）** | `crates/unbound-gpu/src/external_texture.rs:149, 162–164` | `SAMPLED \| TRANSFER_DST`（模糊输出另含 `STORAGE`）——**缺 `TRANSFER_SRC`** | 无 | 补 `TRANSFER_SRC` 或走统一离屏采样 Blit 读回 |
| **TileAtlas 瓦片图集页** | `crates/unbound-gpu/src/tile_atlas.rs:880` | `SAMPLED \| TRANSFER_DST`——**缺 `TRANSFER_SRC`** | 无 | 同上 |
| **BC7 图集页与独立 BC7 纹理** | `crates/unbound-gpu/src/bc7_atlas.rs:151` | `SAMPLED \| TRANSFER_DST`——**缺 `TRANSFER_SRC`** | 无（且为 `BC7_*_BLOCK` 压缩块，不能直接喂给 PNG） | **强烈建议走离屏采样渲染到临时 `RGBA8_UNORM`（`COLOR_ATTACHMENT \| TRANSFER_SRC`）目标再读回**：一套路径同时解决 BC7 硬件解压、R8 灰度展开、通道过滤导出与零额外常驻 `TRANSFER_SRC` 标志 |
| **视频 RGBA 输出表面** | `crates/unbound-gpu/src/video.rs:1416–1418` | `SAMPLED \| STORAGE \| TRANSFER_DST`——**缺 `TRANSFER_SRC`** | 无（YUV 原始平面 `video.rs:1762, 1806, 1854` 不在可视化/导出范围内） | 同上，走统一离屏采样 Blit 读回 |

#### C. 独立窗口模式（Undocked）零拷贝实时预览的关键架构发现

- 经查证 `crates/unbound-app/src/devtools_window.rs:1–65`，`DevToolsWindowSurface` 复用宿主同一份 `Arc<Gpu>`（即共享同一 `VkDevice`），但**独立持有自己的 `Surface`、`Swapchain` 与 `Renderer`**（各自维护独立的 Bindless 描述符集与 `external_slots`）。
- 因此：
  - **停靠模式（Right/Bottom/Left）**：DevTools 与宿主共享同一 `Renderer`，可直接通过宿主 Bindless 槽位实现零拷贝实时纹理预览；
  - **独立窗口模式（Undocked）**：因共享 `VkDevice`，宿主的 `vk::ImageView` 在独立窗口 `Renderer` 中天然合法，但**不能直接复用宿主槽位号**——需在 `DevToolsWindowSurface` 的 `Renderer` 上将当前选中的 1 张目标资源 `vk::ImageView` 瞬态注册至专用预览 Bindless 槽位（仅 1 个槽位、切换/关闭时立即解绑，零显存拷贝），即可在独立窗口中同样实现零拷贝实时 GPU 预览。
