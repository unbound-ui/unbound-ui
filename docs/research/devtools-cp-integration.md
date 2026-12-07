# DevTools 现有渲染架构、F9 采集器与 Control Plane 扩展接入点调研（issue #863）

- 状态：已完成一手源码调研
- 日期：2026-12-07
- 关联：issue #863、#855（默认内置控制面与双轨扩展）、#856（纯值协议拆层、本地无端口 IPC 与微提示徽章）、ADR-0047、ADR-0052、ADR-0062、ADR-0071
- 调研方法：直接对照仓库一手源码（零编译执行），所有论断均附带精确文件路径、符号名与行号引用。

## 1. 结论摘要

1. **DevTools 现有 Tab 仅为详情区子页签，且停靠态存在观察者效应污染**：
   - `DevToolsTab` 目前只有详情区的 4 个子页签（`StylesAndLayout`、`A11y`、`EventsAndHealth`、`Perf`），尚无顶层 `Elements | Performance` 一级 Tab 切换模型（`crates/unbound-widgets/src/devtools/mod.rs:562-593`）。
   - `Undocked` 独立窗口模式通过 `DevToolsWindowSurface` 仅共享 `Arc<Gpu>`，彻底隔离了 `Surface`、`Swapchain`、`Renderer`、`AtlasSet`、`TextEngine`、`GlyphCache` 与输入路由器 `devtools_undocked_router`（`crates/unbound-app/src/devtools_window.rs:62-78`、`crates/unbound-app/src/devtools_host.rs:1652-1807`）。但**停靠模式（`Right` / `Bottom` / `Left`）**仍将高亮层与面板图元直接追加到宿主同一个 `self.collector` 并送入宿主 `renderer.render_into_swapchain`，与宿主共享图元池和 GPU 提交计时（`crates/unbound-app/src/lib.rs:14181-14248`、`crates/unbound-app/src/window_runner.rs:2782-2828`）。
   - 此外，**F9 性能浮层**目前在 `inspector.build_snapshot` **之前**就注入了 `self.collector`（`crates/unbound-app/src/lib.rs:13910-13983`），导致其自身图元同时污染了 `DevToolsSnapshot.total_primitives`、`glyph_count` 与 GPU 帧统计。
2. **`PerformanceCollector` 与 F9 浮层可见性硬耦合，且多窗与 CPU 分阶段数据存在缺口**：
   - `PerformanceCollector::is_active()` 直接返回 `self.monitor_state.visible`（`crates/unbound-app/src/performance.rs:114-116`），而 `window_runner.rs:2778-2779` 仅凭它控制 GPU 时间戳采集开关 `renderer.set_timing_enabled(...)`。这意味着仅打开 DevTools 或外部 Control Plane 订阅性能时，若未打开 F9 浮层则拿不到 GPU 耗时。
   - `window_runner.rs:2812-2828` 无论监测器是否激活每帧都会调用 `record_frame_telemetry`，但仅填充了 `work_ms: render_ms` 与 `cpu.render_ms`，`cpu.tick_ms` / `view_ms` / `layout_ms` / `upload_ms`、`glyph_count` 与 `glyph_atlas_bytes` 均为 `0`；多窗口宿主 `multi_window.rs:6082-6099` 则完全尚未接入 `set_timing_enabled` 与 `record_frame_telemetry`。
   - `DevToolsState.perf_stats`（`DevToolsPerfStats`）与 `PerformanceCollector.history` 各自维护 120 帧历史与 P95/Avg，存在重复统计与口径分叉（`crates/unbound-widgets/src/devtools/mod.rs:468-558`、`crates/unbound-app/src/lib.rs:14120-14133`）。
3. **Control Plane 采用「后台 HTTP/MCP 网关 + 同步 `mpsc` 桥 + UI 主线程帧前排空」架构，双轨扩展成熟但长时录制须异步化**：
   - 框架内置一等命令（如未来的性能观测与 DevTools UI 联动）需贯通 `protocol.rs` → `bridge.rs`（`BridgeCommand`/`BridgeResponse` + `execute_bridge_command` + 按需 `FacadeControlHost`）→ `server.rs`（REST + `/mcp`）→ `ctl/mod.rs`（CLI）。
   - #855 已合入 `CommandRisk`（`ReadOnly` / `Mutating` / `Destructive`）与 `ControlCommandSpec` 动态投影至 `GET /commands` 与 `/mcp`；#856 正在将纯值协议类型抽离为无条件编译模块、默认切换 UDS/Named Pipe 本地无端口传输并增加 3s TTL 的外部被控微提示徽章。
   - 外部性能观测命令必须遵守三项红线：**不触发无谓 `settle` 重绘（保护静止零功耗）**、**长时 Trace 录制采用两段式非阻塞状态机（`start` / `stop`）而非在 UI 线程内 `sleep`**、**纯值类型放入无条件编译协议层以兼容 #856 拆层与本地 IPC**。

---

## 2. DevTools 现有渲染架构、事件路由与资源边界

### 2.1 四态停靠与视口切分模型

`DevToolsDockSide` 定义了四种停靠模式：`Right`（默认）、`Bottom`、`Left`、`Undocked`（`crates/unbound-widgets/src/devtools/mod.rs:182-192`）。

- **宿主内容视口切分**：`AppRuntime::devtools_content_viewport`（`crates/unbound-app/src/devtools_host.rs:162-170`）仅在 `inspector.is_open() && dock.is_docked()` 时调用 `DevToolsState::content_viewport(self.full_viewport)` 切分宿主可用视口；`Undocked` 模式不切割宿主视口。`sync_devtools_content_viewport`（`devtools_host.rs:180-192`）将切分结果写入 `self.ctx.viewport`，尺寸或原点变化时标 `DirtyFlags::LAYOUT | DirtyFlags::PAINT`。
- **左侧停靠坐标平移**：当处于 `Left` 停靠（`host_offset.x > 0`）时，`AppRuntime` 在渲染帧末把宿主所有 `collector.primitives`、`collector.clips`、`regions`、`scroll_areas`、`collector.backdrops`、`mounted_widgets`、`sub_widget_rects` 统一平移 `+host_offset`（`crates/unbound-app/src/lib.rs:13986-14025`），并在输入阶段通过 `to_host_pointer`（`devtools_host.rs:174-177`）把完整窗口坐标减去 `content_viewport.origin` 还原给宿主应用。
- **面板内部布局切分**：`compute_panel_layout`（`crates/unbound-widgets/src/devtools/emit.rs:196-363`）生成确定性的 `DevToolsPanelLayout`（包含 `panel_rect`、`resize_handle_rect`、`toolbar_rect`、`search_rect`、`tree_rect`、`splitter_rect`、`tab_bar_rect`、`detail_rect`、`breadcrumb_rect`）：
  - `Right` / `Left`：顶部 `toolbar_rect` + `search_rect`，下方按 `split_ratio` 上下分栏为 `tree_rect` 与（`tab_bar_rect` + `detail_rect`），底部为 `breadcrumb_rect`（`emit.rs:214-288`）。
  - `Bottom` / `Undocked`：顶部 `toolbar_rect`，下方按 `split_ratio` 左右分栏为（`search_rect` + `tree_rect`）与（`tab_bar_rect` + `detail_rect`），底部为 `breadcrumb_rect`；其中 `Undocked` 下 `resize_handle_rect` 为 `Rect::ZERO`（`emit.rs:289-361`）。

### 2.2 视图切换与层级现状

当前 DevTools 的图元发射入口是纯函数 Direct-Rect 风格的 `emit_devtools_panel_with_shaper_and_char_measurer`（`crates/unbound-widgets/src/devtools/emit.rs:516-738`），其 Z 序固定规划为：

- 画布高亮叠层（四层盒模型、布局边界、热区线框、违规红框）：`Z 65_000..=65_199`，零热区（`crates/unbound-app/src/lib.rs:14180-14194`）。
- 面板主体：`DEVTOOLS_PANEL_Z_BASE` 起（`Z 65_200..=65_535`），背景 `z_bg`、顶栏/标签栏 `z_chrome = z_bg + 8`、内容 `z_content = z_bg + 20`、拖拽手柄 `z_handle = z_bg + 36`、下拉菜单 `z_handle + 14`、右键菜单 `z_handle + 24`（`emit.rs:548-553, 688-723`）。
- 滚动裁剪：`DevToolsPanelOutput` 返回 `tree_clip_rect` / `detail_clip_rect` 及对应的 `tree_primitive_range` / `detail_primitive_range`（`emit.rs:166-189, 630-675`），由宿主（停靠态 `lib.rs:14204-14248`；独立窗 `devtools_host.rs:1722-1760`）压入 `GpuClipNode` 并回填 `prim.clip_idx`。
- 滚动持久化合规：`DevToolsState::SCROLL_PERSISTENCE` 强制声明为 `ScrollPersistence::Ephemeral`（`devtools/mod.rs:1745-1750, 1785`），并经 `out.scroll_areas` 注册树区与详情区两个瞬态滚动容器（`emit.rs:576-585`），严格符合 ADR-0062。

**关键事实**：现有的 `DevToolsTab`（`devtools/mod.rs:562-593`）仅负责**详情区**的 4 个子标签页（`StylesAndLayout`、`A11y`、`EventsAndHealth`、`Perf`），在 `emit_tab_bar`（`emit.rs:2051-2120`）中渲染并由 `emit_detail_pane`（`emit.rs:2124-2206`）分发。面板顶层并没有 `Elements | Performance` 一级 Tab 栏，因此即使切换到 `DevToolsTab::Perf`，面板仍被强制占用一半面积显示 Elements 树与搜索栏。

### 2.3 输入命中路由与独立/共享资源边界

停靠态与独立窗口态在渲染管线、输入路由与资源边界上的精确对比如下：

| 维度 | 停靠模式（`Right` / `Bottom` / `Left`） | 独立窗口模式（`Undocked`） |
| :--- | :--- | :--- |
| **Vulkan 设备** | 宿主 `Arc<Gpu>` | 复用宿主同一 `Arc<Gpu>`（同 `VkDevice`，`devtools_window.rs:82-106`） |
| **Surface / Swapchain / Renderer** | **共享宿主**（与宿主同帧同 Pass 合并渲染，`lib.rs:14198-14248`） | **完全独立**：`DevToolsWindowSurface` 自持 `Surface`、`Swapchain`、`Renderer::new_shared`（`devtools_window.rs:62-66, 92-113`） |
| **字形图集与文本引擎** | **共享宿主** `self.text_engine`、`self.glyph_cache`、`self.atlases`（`lib.rs:14136-14137`） | **完全独立**：`DevToolsWindowSurface` 自持 `AtlasSet`、`TextEngine`、`GlyphCache`（`devtools_window.rs:67-69, 114-129, 216-220`） |
| **宿主窗口中注入的图元** | 高亮层 + 完整面板图元全部写入宿主 `self.collector`（`lib.rs:14181-14248`） | 宿主仅注入高亮层；面板图元经 `render_undocked_devtools_frame` 输出独立 `DevToolsUndockedFrame`（`devtools_host.rs:1652-1807`） |
| **命中测试路由器** | **共享宿主 `self.router`**，凭 `region.layer == DEBUG_LAYER \|\| is_devtools_key(region.node)` 拦截短路（`devtools_host.rs:279-289`） | **完全独立 `self.devtools_undocked_router`**（`devtools_host.rs:1762-1767, 1863, 1941-1944`） |
| **事件分发入口** | `AppRuntime::pointer_move/down/up/wheel/key/text` 最先调用 `handle_devtools_*` 短路（`lib.rs:12111, 12243, 12481, 12601, 12911, 13104`） | `window_runner.rs:2112-2166` / `multi_window.rs:5023-5082` 按 `WindowId` 拦截后直转 `handle_undocked_devtools_window_event`（`devtools_host.rs:1825-2049`） |
| **独立渲染调度** | 随宿主主循环渲染 | 单窗：`window_runner.rs:2509-2541`；多窗：`multi_window.rs:5610-5645`（独立按 `surf.dirty` 呈现） |

### 2.4 观察者效应（Observer Effect）现状审计与硬隔离接入点

逐行追踪 `crates/unbound-app/src/lib.rs:13910-14280` 与 `crates/unbound-app/src/window_runner.rs:2764-2828` 的帧管线，当前存在**两处明确的观察者效应污染点**：

```mermaid
flowchart TD
    A[宿主 view / layout / SceneCollector] --> B["① F9 浮层注入 self.collector<br/>(lib.rs:13910-13983)"]
    B --> C["host_offset 平移<br/>(lib.rs:13986-14025)"]
    C --> D["inspector.build_snapshot<br/>(lib.rs:14069)<br/>⚠️ 已被 F9 浮层图元污染"]
    D --> E["② DevTools 高亮层与停靠面板注入 self.collector<br/>(lib.rs:14181-14248)"]
    E --> F["window_runner: render_into_swapchain<br/>(window_runner.rs:2784)<br/>⚠️ 统计混入 F9 + 高亮层 + 停靠面板"]
    F --> G["record_frame_telemetry<br/>(window_runner.rs:2813)"]
```

1. **污染点 ①（F9 浮层前置注入）**：`lib.rs:13910-13983` 在 `inspector.build_snapshot`（`14069`）之前就把 F9 浮层图元写入了 `self.collector.primitives` 与 `regions`，导致 `DevToolsSnapshot.total_primitives`、`glyph_count`（`14114-14119`）与 `hit_region_rects`（`14081-14092`）均包含 F9 浮层自身（`MANAGED_PERF_MONITOR_KEY` 不属于 `DEBUG_LAYER` 也不命中 `is_devtools_key`）。
2. **污染点 ②（停靠态面板与宿主合批提交）**：虽然 `build_snapshot` 发生在 DevTools 注入之前（保证了 `DevToolsSnapshot.nodes` 零自污染），但随后的 `highlight_out` 与停靠态 `panel_out` 全部被 `push` 进宿主 `self.collector.primitives` / `payloads` / `clips`（`lib.rs:14186-14248`）。当 `window_runner.rs:2784` 执行 `renderer.render_into_swapchain(&scene, ...)` 时：
   - `gpu_stats.submitted`、`visible_primitives`、`draw_calls`、`bytes_uploaded`、`render_ms` 与 `gpu_timing` 全部把 DevTools 面板（数百个图元与字形）和 F9 浮层计算在了宿主应用头上；
   - 仅在 `Undocked` 模式下，面板图元走独立 `DevToolsWindowSurface::render`（`devtools_window.rs:223-315`），宿主 `SceneUpload` 才天然免受面板图元与字形上传干扰。

**观察者效应硬隔离接入点建议**：
- **顺序修正（CPU 侧计数零污染）**：将 F9 浮层发射块（`lib.rs:13910-13983`）移至 `inspector.build_snapshot` 之后，或在其注入前冻结记录宿主基线计数 `host_primitive_count = self.collector.primitives.len()`、`host_glyph_count`、`host_payload_bytes`，并将 DevTools/F9 发射耗时单独计入 `diagnostics_overhead_ms`，严禁混入宿主 `CpuStageTiming` 与 `work_ms`。
- **图元/热区命名空间隔离**：为 F9 浮层标记 `DEBUG_LAYER` 或独立诊断标志，使其与 DevTools 一样被 `build_snapshot` 与 `hit_region_rects` 自动排除。
- **GPU 侧渲染隔离路径**：
  - **短平快且高保真**：在进入高精度性能录制（Deep/Trace 档）时，优先引导或自动分离为 `Undocked` 独立窗口渲染面板（复用现有 `DevToolsWindowSurface` 零共享隔离架构），同时自动抑制宿主内画布高亮层与 F9 浮层。
  - **停靠态精确拆分**：若停靠态也要统计纯净宿主 GPU/图元数，可在 `SceneData` 显式记录 `host_primitive_end` 边界，至少在 `PerformanceCollector` 上报时将 `submitted_primitives` / `glyph_count` 与 `diagnostics_primitives` 分列；若需连 GPU 时间戳也硬隔离，则需在 `unbound-gpu::Renderer` 中将调试叠加层拆分为独立二次提交或独立时间戳区间（在宿主 Pass 结束写入 `host_gpu_end` timestamp，再绘 `DEBUG_LAYER` 覆盖层）。

### 2.5 顶层多 Tab（`Elements | Performance`）接入点

要在现有架构上平滑升级为 Chrome DevTools 风格的顶层多 Tab（`Elements` | `Performance`），需修改以下清晰边界的接入点：

1. **状态机（`crates/unbound-widgets/src/devtools/mod.rs`）**：
   - 新增顶层面板枚举 `pub enum DevToolsPrimaryTab { Elements, Performance }`（默认 `Elements`），在 `DevToolsState`（`1680` 行）新增 `pub primary_tab: DevToolsPrimaryTab` 字段与独立的性能视图滚动状态（同样须声明 `ScrollPersistence::Ephemeral` 以满足 ADR-0062）。
   - 保留现有 `DevToolsTab` 作为 `Elements` 视图下的详情区子 Tab（`StylesAndLayout` / `A11y` / `EventsAndHealth`，原有 `DevToolsTab::Perf` 可迁移或作为快捷跳转入口）。
   - 在 `DevToolsHitTarget`（`597` 行）与高位键编解码（`encode_devtools_key` / `decode_devtools_key`）新增 `PrimaryTab(DevToolsPrimaryTab)` 及性能面板专属控制按钮热区（如 Record/Stop、Clear、档位切换、导出快照等），在 `DevToolsAction`（`1330` 行）新增 `SelectPrimaryTab(DevToolsPrimaryTab)`。
2. **布局与发射（`crates/unbound-widgets/src/devtools/emit.rs`）**：
   - `compute_panel_layout`（`196-363` 行）根据 `state.primary_tab` 分支：
     - `Elements`：保持现有 `toolbar + search + tree + splitter + tab_bar + detail + breadcrumb` 切分；
     - `Performance`：保留 `resize_handle_rect` 与 `toolbar_rect`（顶栏左侧嵌入 `Elements | Performance` 顶层 Tab 切换条，右侧保留 Dock / Target Window / Close），将剩余全宽全高区域统一分配给性能分析主视口（可复用 `detail_rect` + `detail_clip_rect` 机制，而将 `search_rect` / `tree_rect` / `splitter_rect` / `tab_bar_rect` / `breadcrumb_rect` 置为 `Rect::ZERO`）。
   - 面板输入与事件转发：`devtools_host.rs` 的 `dispatch_devtools_panel_left_click`（`581` 行）、`apply_devtools_wheel_with_layout`（`1351` 行）与 `handle_undocked_devtools_window_event`（`1825` 行）共用同一套 `DevToolsHitTarget` 与 `DevToolsPanelLayout`，因此停靠态与独立窗口态可一次接入双端生效。
3. **快照数据注入（`crates/unbound-app/src/lib.rs` & `inspector.rs`）**：
   - `DevToolsSnapshot`（`devtools/mod.rs:1305`）目前仅携带精简的 `PerfSummary`（5 个字段：`fps` / `frame_ms` / `layout_us` / `node_count` / `primitive_count`）。新增顶层 `Performance` Tab 后，应将统一的 `PerformanceSnapshot`（或带分阶段历史的新快照引用）直通至 `DevToolsSnapshot`，彻底淘汰 `DevToolsPerfStats` 的重复计算。

---

## 3. `PerformanceCollector`（`performance.rs`）采集机制与 F9 浮层耦合分析

### 3.1 当前采集时机与数据流向

`PerformanceCollector` 定义于 `crates/unbound-app/src/performance.rs:57-76`，由 `AppRuntime` 持有为 `self.performance`（`crates/unbound-app/src/lib.rs:11048`）。其当前单帧数据流向如下：

1. **GPU 时间戳开关同步**（渲染前）：`window_runner.rs:2778-2779` 在调用 `renderer.render_into_swapchain` 之前执行：
   ```rust
   let _ = renderer.set_timing_enabled(self.runtime.is_performance_monitor_active());
   ```
   其中 `is_performance_monitor_active()`（`lib.rs:11059-11061`）直接转发 `self.performance.is_active()`，后者仅检查 `self.monitor_state.visible`（`performance.rs:114-116`）。
2. **帧末遥测采样与提交**（`render_into_swapchain` 成功后）：`window_runner.rs:2803-2828` 计算 `render_ms`，读取 `renderer.last_stats()`、`retired_draw_stats()`、`last_retired_gpu_timing()`、`memory_watermark()`，构造 `FrameTelemetryInput` 调用 `self.runtime.record_frame_telemetry(...)`。
3. **采集器内部聚合**（`performance.rs:226-315`）：
   - 先由 `sync_performance_commands_from_ctx`（`lib.rs:11075-11096`）消费 `AppContext` 排队的显隐/停靠角/自定义指标命令；
   - 若 `monitor_state.paused == true` 则仅更新 `last_frame_at_ms` 后早退（`performance.rs:227-230`）；
   - 计算 `interval_ms`，超过 `IDLE_WAKE_THRESHOLD_MS`（`250.0 ms`，`performance.rs:22`）判定为 `is_idle_wake`，避免把按需重绘静止休眠误报为 0.5 FPS 或污染 1% Low / P95；
   - 推入 120 帧滑动窗口 `self.history`（`DEFAULT_PERF_HISTORY_CAP = 120`），逐帧更新 `snapshot.history`（`Vec` 拷贝）和即时指标；数字读数（`fps`、`frame_ms`、`frame_ms_avg`、`frame_ms_p95`、`fps_1_percent_low`）按 `DISPLAY_THROTTLE_MS`（`150.0 ms`，`performance.rs:24`）节流刷新；
   - 同步克隆到 `self.ctx.performance_snapshot`（`lib.rs:11069`），且**明确不标脏或请求重绘**（遵循 ADR-0071 静止零功耗红线）。
4. **消费端**：
   - **F9 托管浮层**：`lib.rs:13910-13983` 在 `managed_overlay && is_active()` 时发射 `PerformanceMonitorDesc::floating(...)`，键盘 `F9` 由 `lib.rs:12904-12910` 路由给 `self.performance.handle_key(&key)`，左键点击由 `lib.rs:12255-12267` 路由给 `self.performance.handle_click(hit.node)`。
   - **DevTools Perf 页签**：`lib.rs:14074` 将 `self.performance.snapshot()` 传入 `inspector.build_snapshot`，但 `lib.rs:14126-14132` 又另行向 `DevToolsState::record_perf_frame` 写入一套独立历史。

### 3.2 现存耦合问题与数据缺口

| 问题类别 | 一手源码定位 | 具体表现与影响 |
| :--- | :--- | :--- |
| **采集激活与 F9 浮层可见性硬耦合** | `performance.rs:114-116`、`lib.rs:11059-11061`、`window_runner.rs:2778-2779` | `is_active()` 等价于 `monitor_state.visible`。注释虽写了“浮层可见或外部显式订阅”，但代码并无外部订阅字段；导致不开 F9 浮层时 `renderer.set_timing_enabled` 恒为 `false`，DevTools 与 Control Plane 无法独立激活 GPU 耗时采集。 |
| **关闭态仍每帧执行全量 `record_frame` 与深拷贝** | `window_runner.rs:2812-2828`、`performance.rs:303-304`、`lib.rs:11069` | 即使 `is_active() == false`，每帧渲染仍会执行 `record_frame`、克隆 120 帧 `history: Vec<PerformanceFrameSample>` 与 `custom_metrics`，再整体克隆一份 `PerformanceSnapshot` 给 `self.ctx.performance_snapshot`。 |
| **CPU 分阶段耗时与字形指标缺失** | `window_runner.rs:2815-2827`、`performance_monitor/mod.rs:104-115` | `CpuStageTiming` 已定义 `tick_ms` / `view_ms` / `layout_ms` / `upload_ms` / `render_ms`，但 `window_runner.rs` 仅填了 `render_ms`，其余 4 项为 `0.0`，且 `glyph_count: 0`、`glyph_atlas_bytes: 0`；实际 `layout_us` 留在 `self.last_layout_stats`（`lib.rs:15777, 15955`）未回填至 `FrameTelemetryInput`。 |
| **多窗口宿主完全未接入遥测采集** | `multi_window.rs:6082, 6099` | 多窗口渲染分支只调用了 `renderer.render_into_swapchain`，既未调用 `set_timing_enabled`，也未调用 `record_frame_telemetry`，导致多窗应用的 `PerformanceSnapshot` 始终停留在初始空值。 |
| **双份历史统计并存** | `devtools/mod.rs:468-558`、`lib.rs:14126-14132` | `DevToolsPerfStats` 与 `PerformanceCollector` 各自维护 120 帧队列并分别计算 P95/Avg，且 `DevToolsPerfStats` 未过滤 `is_idle_wake`。 |

### 3.3 实现“三档按需采集态”的改造点

建议在 `crates/unbound-app/src/performance.rs` 中将采集状态从布尔耦合重构为**多消费者驱动的三档按需状态机**：

1. **定义三档采集模式枚举（`PerfCollectionTier`）与消费者位掩码（`PerfConsumers`）**：
   - **档位 0 — `Off`（静止/无消费者零开销态）**：无任何活跃消费者（F9 浮层隐藏、DevTools Performance Tab 未激活、Control Plane 无活跃订阅/录制）。`renderer.set_timing_enabled(false)`；`window_runner` / `multi_window` 跳过 `record_frame_telemetry`（或仅更新 `last_frame_at_ms`），**零 `Vec` 分配、零 `PerformanceSnapshot` 克隆、零 GPU timestamp query**。
   - **档位 1 — `Standard`（常规实时监测态）**：任一轻量消费者激活（F9 浮层可见、DevTools `Performance` 顶层 Tab 打开、或 Control Plane 开启轻量实时订阅）。开启 `renderer.set_timing_enabled(true)`，每帧收集真实五阶段 `CpuStageTiming`（在 `window_runner.rs:2679-2680` 与 `AppRuntime::frame` 补齐 `tick_ms` / `view_ms` / `layout_ms` / `upload_ms` / `render_ms`）、`glyph_count` / `glyph_atlas_bytes`（排除诊断覆盖层）、GPU 退役耗时与 120 帧滑动窗口；仅当存在 UI 消费者（F9/DevTools）时同步至 `ctx.performance_snapshot`。
   - **档位 2 — `Recording` / `Deep`（深度诊断与录制态）**：由 DevTools Performance Tab 的 Record 按钮或 Control Plane 录制会话显式开启。除 `Standard` 指标外，额外启用可扩展环形/分段录制缓冲（如 1000–3600 帧带时间戳的详细帧记录，含事件触发源、增量 vs. 全量上传标记、脏区数量、内存水位变化曲线与异常卡顿帧尖峰标记），并在停止录制后冻结产出可序列化报告供 DevTools 时间线或 Control Plane 导出。
2. **解耦 F9 浮层与采集器**：
   - 将 `PerformanceCollector::is_active()` 拆分为 `is_overlay_visible()`（仅供 `lib.rs:13910` 决定是否绘制 F9 浮层与 `lib.rs:12257` 热区点击）和 `collection_tier() -> PerfCollectionTier`（供 `window_runner` / `multi_window` 决定 GPU timing 与采样深度）。
   - 在 `multi_window.rs:6080-6118` 补齐与 `window_runner.rs:2778-2828` 对等的 `set_timing_enabled` 与 `record_frame_telemetry` 接入。
   - 废除 `DevToolsState::record_perf_frame` 独立计数，统一以 `PerformanceCollector` 为单一事实来源（Single Source of Truth）。

---

## 4. Control Plane 与 `unbound-agent` 扩展接入机制

### 4.1 整体架构与跨线程同步/异步派发机制

当前仓库存在两层不同定位的控制桥，切勿混淆：

- **`crates/unbound-agent/src/bridge.rs`（`AgentBridge` / `AgentBridgeHandle`）**：轻量级进程内测试桥，仅支持 4 条枚举（`QueryTree` / `Perform` / `Assert` / `ProbeColor`，`crates/unbound-agent/src/bridge.rs:33-45`），供单元测试或嵌入式 `AgentSession` 使用。
- **`crates/unbound-app/src/control_plane/`（`ControlPlaneGateway` + `ControlBridge`）**：生产级跨进程控制面网关，覆盖 GUI 单窗（`window_runner.rs`）、GUI 多窗（`multi_window.rs`）、`unbound-ui` 门面宿主（`FacadeControlHost`）与无头后台宿主（`run_headless_control_host`），并由 `crates/unbound-agent/src/bin/unbound_ctl.rs` 直接转发至 `unbound_app::ctl::run_ctl_cli_from_env`（`unbound_ctl.rs:6-8`、`crates/unbound-app/src/ctl/mod.rs`）。

跨进程请求到 UI 主线程的完整派发链路如下：

```mermaid
sequenceDiagram
    participant Client as 外部 Agent / unbound-ctl / MCP
    participant Server as ControlPlaneGateway 后台线程<br/>(control_plane/server.rs)
    participant Bridge as ControlBridge<br/>(control_plane/bridge.rs)
    participant UI as UI 主线程<br/>(window_runner / multi_window)

    Client->>Server: HTTP/JSON 或 POST /mcp (JSON-RPC 2.0)
    Note over Server: 1. Host 防 DNS Rebinding<br/>2. Origin 防跨站 403<br/>3. 常量时间 Bearer 鉴权<br/>4. Release 测试注入器拦截
    Server->>UI: state.wake() 唤醒静止事件循环 (server.rs:1029)
    Server->>Bridge: entry.bridge.send_and_wait(cmd, timeout) (server.rs:1030)
    Note over Server: 每连接独立 OS 线程同步等待<br/>默认超时 10s (bridge.rs:41, 180)
    UI->>Bridge: 帧前/最小化/零尺寸时 drain_control_plane()<br/>(window_runner.rs:2590, 2597, 2674)
    Bridge->>UI: execute_bridge_command / execute_facade_bridge_command
    UI-->>Bridge: reply.send(BridgeResponse)
    Bridge-->>Server: 返回 BridgeResponse
    Server-->>Client: 200 OK JSON / JSON-RPC result
```

**关键线程与唤醒细节**：
- **连接并发模型**：`spawn_gateway_server`（`control_plane/server.rs:115-141`）使用非阻塞 `accept()` 轮询线程，每个入站连接 `std::thread::spawn` 一个短生命周期处理线程，在工作线程中调用 `entry.bridge.send_and_wait(command, timeout)` 阻塞等待回执（`server.rs:1030`）。
- **零功耗唤醒与最小化排水**：`ControlPlaneGateway::set_waker`（`control_plane/mod.rs:389`）绑定了平台的事件循环唤醒器（`window_runner.rs:643`、`multi_window.rs:1248`）。收到请求时先 `state.wake()`，即使窗口处于节流休眠、最小化或零尺寸，`window_runner.rs:2588-2600` 依然会执行 `self.drain_control_plane()` 排空请求，确保外部调用绝不死锁。
- **帧稳定化（`settle`）副作用**：`execute_bridge_command` 中 `QueryTree` / `FindNodes` / `Inspect` 在无活跃手势时会调用 `settle_runtime(runtime, false)`（`bridge.rs:675-683, 1133-1135`），而 `PerformAction` / `RunCommand` / `CallExtension` 默认 `settle = true` 并调用 `settle_runtime(runtime, true)`（最多推进 `MAX_SETTLE_FRAMES = 8` 帧，`bridge.rs:44`）。

### 4.2 新增命令的双轨注册与定义路径

#### 轨道 A：框架内置一等命令（适合性能观测与 DevTools UI 联动）

新增一组框架原生命令（例如 `/perf/snapshot`、`/perf/recording/start`、`/perf/recording/stop`、`/devtools/state`、`/devtools/open`）需依次接入以下 4 个模块（共 6 个锚点）：

1. **纯值协议层（`crates/unbound-app/src/control_plane/protocol.rs`）**：
   - 新增 `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]` 且 `#[serde(rename_all = "camelCase")]` 的请求/响应结构体（对齐 `InspectJson`、`ControlStatus` 等风格，`protocol.rs:420-440, 866-888`）。
2. **跨线程桥接层（`crates/unbound-app/src/control_plane/bridge.rs`）**：
   - 在 `BridgeCommand`（`47-100` 行）和 `BridgeResponse`（`103-130` 行）新增对应变体；
   - 在 `execute_bridge_command`（`664-1175` 行）中直接读写 `runtime.performance_mut()` 与 `runtime.inspector_mut()`；
   - 若门面应用（`unbound-ui` 的 `RunnerHost`，未持有完整 `AppRuntime`）也需支持，则同步在 `FacadeControlHost` trait（`219-260` 行）添加默认返回 `Err("... not supported")` 的可选方法，并在 `execute_facade_bridge_command`（`465-662` 行）中分发。
3. **网关路由与 MCP 协议层（`crates/unbound-app/src/control_plane/server.rs`）**：
   - 在 `handle_connection`（`375-970` 行）添加 REST 路径（如 `("GET", "/perf")`、`("POST", "/perf/recording")`、`("POST", "/devtools")`）；
   - 在 `execute_on_window`（`1031-1064` 行）将新 `BridgeResponse` 变体序列化为 `serde_json::Value`；
   - 在 `mcp_tools_schema`（`1120-1377` 行）声明工具名、描述、`inputSchema` 以及 MCP `annotations`（`readOnlyHint` / `destructiveHint`），并在 `call_mcp_tool`（`1379-1622` 行）分发至 `mcp_window_call`。
4. **CLI 客户端层（`crates/unbound-app/src/ctl/mod.rs`）**：
   - 在 `run_ctl_cli` 的命令路由表（`167-660` 行）新增对应子命令（如 `perf`、`devtools`），使 `<app> ctl` 与开发期 `unbound-ctl` 同步可用。

#### 轨道 B：应用自定义业务命令与双轨扩展（#855 已合入）

业务应用无需修改框架源码，可通过 `UnboundApp` trait 的四个主线程无锁钩子扩展（`crates/unbound-ui/src/app.rs:639-720`）：

- `control_commands(&self) -> Vec<ControlCommandSpec>`：声明 `app.*` 自定义命令元数据（`name`、`description`、`risk: CommandRisk`、`params_schema: serde_json::Value`，定义于 `protocol.rs:208-242`）。
- `on_control_command(&mut self, method, params)`：在 GUI 主线程执行 `app.*` 业务命令。
- `inspect_controls(&self) -> Vec<CustomControlInfo>` 与 `on_custom_control_action(&mut self, control_id, action, params)`：自动经 `collect_app_control_commands`（`app.rs:673-708`）注册内置的 `app.control.inspect`（`ReadOnly`）与 `app.control.action`（`Mutating`）。
- **自动自省与 MCP 投影**：网关启动时经 `gateway.register_custom_commands(...)`（`app.rs:2303`）注册后，`GET /commands` 会将其拼入返回列表并附带 `source: "extension"`、`risk` 与 `paramsSchema`（`server.rs:983-1003`）；`POST /mcp` 的 `tools/list` 会自动将其投影为原生 MCP 工具，并把 `CommandRisk` 映射为：
  - `description: "[risk: <read_only|mutating|destructive>] <description>"`
  - `annotations.readOnlyHint: spec.risk == CommandRisk::ReadOnly`
  - `annotations.destructiveHint: spec.risk == CommandRisk::Destructive`（`server.rs:1357-1375`）
  - `tools/call` 的 `other` 分支自动剥离外层 `window` / `settle` 包装字段并路由至 `BridgeCommand::CallExtension`（`server.rs:1574-1620`）。

### 4.3 风险分级、安全边界与 #855 / #856 演进约束

在设计性能观测与 DevTools 联动命令时，必须对齐 #855 已合入与 #856 正在推进的架构约束：

1. **风险分级（`CommandRisk`）归类**：
   - `ReadOnly`（`readOnlyHint: true`）：读取当前 `PerformanceSnapshot`、查询录制状态、读取 `DevToolsState`（是否打开、停靠方向、当前 Tab、选中节点摘要）。
   - `Mutating`（`readOnlyHint: false, destructiveHint: false`）：启停性能录制会话、切换采集档位、打开/关闭 DevTools 面板、切换顶层 Tab（`Elements` / `Performance`）、切换停靠模式或高亮开关。
   - **安全与权限边界**：性能只读观测与 DevTools 联动属于诊断能力，**不应归入** `is_test_injector_path`（仅 `/dnd/*` 与 `/clock/*` 在 Release GUI 下被 403 拦截，`server.rs:296-298, 353-364`），但仍受用户级 Kill Switch（`UNBOUND_CONTROL_PLANE=off` / `UNBOUND_CTL=0`，`control_plane/mod.rs:200, 297-304`）、`Host`/`Origin` 校验与 Bearer 令牌保护（`server.rs:309-345`）。
2. **对齐 #856 纯值协议拆层（零漂移）**：
   - 目前 `crates/unbound-ui/src/app.rs:77-140` 在 `#[cfg(not(feature = "control-plane"))]` 下重复定义了 `ControlPlanePolicy`、`CommandRisk`、`ControlCommandSpec`、`CustomControlInfo`。
   - #856 明确要求将这些纯值类型抽离至 `unbound-app` 无条件编译的共享协议模块。**后续新增的性能快照协议 DTO 与 DevTools 控制 DTO 应保持纯值（仅依赖 `serde` / `serde_json` 基础类型，不耦合 `TcpStream` 或 `AppRuntime`）**，直接落入该纯值协议层，避免再次引入 feature-gate 重复定义。
3. **对齐 #856 本地无端口 IPC（UDS / Named Pipe）与微提示徽章**：
   - #856 的本地 IPC 传输层（Unix `0600` UDS / Windows 当前用户 ACL Named Pipe）仍然复用 `server.rs` 的 HTTP/1.1 + JSON + `/mcp` 协议解析与路由。只要新命令挂在 `handle_connection` 与 `/mcp` 路由层，就能无缝兼容 `LocalIpc`、`LoopbackHttp` 与 `Dual` 三种传输栈。
   - #856 计划在外部调用控制面时于窗口右下角绘制 3s TTL 的 `CTL` 微提示徽章。**架构设计须特别注意**：外部性能采集/轮询期间若绘制了 `CTL` 徽章，该徽章图元同样属于诊断/受控指示层，需纳入观察者效应隔离清单（不计入宿主业务图元数，且只读快照查询不应强制触发 `settle` 重绘，以免把静止窗口唤醒成伪 60 FPS）。
4. **同步桥下的长时录制约束（严禁阻塞 UI 线程）**：
   - 现有 `BridgeCommand::WaitCondition` 是在 UI 线程内 `loop { sleep(16ms); tick(); }`（`bridge.rs:723-738`），仅适用于短时测试等待；若用于 GUI 实机录制数秒性能 Trace，会冻结窗口事件循环并彻底破坏真实帧率采样。
   - **正确模式**：采用**两段式非阻塞异步状态机**：
     1. `POST /perf/recording/start`（或 MCP `perf_start_recording`）：同步短请求，仅在 `PerformanceCollector` 中切换到 `Recording` 档位并分配 `session_id`（耗时微秒级），立即返回 `200 OK`；
     2. 应用正常按真实事件/动画节奏运行，逐帧零阻塞写入录制缓冲（或通过独立采样定时器/帧末钩子记录）；
     3. `POST /perf/recording/stop` / `GET /perf/recording/status`：同步短请求，停止录制、降级采集档位（无其他消费者时回落至 `Off`），并序列化返回结构化 Trace 摘要与分帧数据。

---

## 5. 接入点汇总清单

| 目标能力 | 核心改造文件与符号定位 | 关键约束与注意事项 |
| :--- | :--- | :--- |
| **顶层多 Tab（`Elements \| Performance`）** | `crates/unbound-widgets/src/devtools/mod.rs`（`DevToolsState:1680`、`DevToolsHitTarget:597`、`DevToolsAction:1330`）；`emit.rs`（`compute_panel_layout:196`、`emit_toolbar:1139`、`emit_devtools_panel*:516`）；`crates/unbound-app/src/devtools_host.rs`（`dispatch_devtools_panel_left_click:581`、`handle_undocked_devtools_window_event:1825`） | 新增滚动区须声明 `ScrollPersistence::Ephemeral`（ADR-0062）；停靠态与独立窗口共享 `DevToolsHitTarget` 解码路径，一次扩展双端生效。 |
| **观察者效应硬隔离** | `crates/unbound-app/src/lib.rs:13910-14248`（调整 F9 浮层注入顺序、冻结宿主基线图元/字形计数）；`crates/unbound-app/src/window_runner.rs:2778-2828`；`crates/unbound-app/src/devtools_window.rs:62-78`（优先复用 `Undocked` 独立表面隔离 GPU 负载） | 停靠态必须隔离宿主图元与诊断图元计数；高精度 GPU 录制优先切换 `Undocked` 或拆离 `DEBUG_LAYER` 渲染 Pass；同步排除 #856 `CTL` 徽章图元。 |
| **三档按需采集态 & 多窗补齐** | `crates/unbound-app/src/performance.rs`（重构 `is_active:114` 为消费者掩码 + `PerfCollectionTier`）；`crates/unbound-app/src/window_runner.rs:2679-2680, 2778-2828`（补齐 CPU 5 阶段与字形计数）；`crates/unbound-app/src/multi_window.rs:6080-6118`（补齐多窗遥测采集） | 严格遵守 ADR-0071：开启监测或录制绝不标脏/唤醒静止窗口；`Off` 档必须零分配、零快照克隆、关闭 GPU timestamp query。 |
| **Control Plane 性能观测与 DevTools 联动命令** | `crates/unbound-app/src/control_plane/protocol.rs`（纯值 DTO）；`bridge.rs`（`BridgeCommand:47`、`BridgeResponse:103`、`execute_bridge_command:664`、`FacadeControlHost:219`）；`server.rs`（`handle_connection:375`、`execute_on_window:1017`、`mcp_tools_schema:1120`、`call_mcp_tool:1379`）；`ctl/mod.rs` | 纯值 DTO 对齐 #856 无条件编译拆层；只读查询不触发 `settle`；长时 Trace 录制采用 `start`/`stop` 两段式非阻塞状态机；按 `CommandRisk` 正确标注 MCP `readOnlyHint`。 |
