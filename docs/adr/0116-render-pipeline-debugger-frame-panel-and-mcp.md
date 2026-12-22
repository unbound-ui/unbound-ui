# ADR-0116：内置 RenderDoc 级渲染管线帧调试器、F12 `Frame` 工作台与一等公民 Agent/MCP 协议

- **状态**：已采纳（2026-12-14）
- **关联工单**：`unbound-ui/unbound-ui#1496`、`#1497`、`#1498`、`#1499`、`#1500`、`#1501`、`#1502`、`#1503`（上游裁决 `#1399`、`#1453`–`#1460`）
- **关联 ADR**：ADR-0062、ADR-0080（修订决策 1、5、6）、ADR-0083（限定修订决策 3）、ADR-0090、ADR-0093、ADR-0102、ADR-0103

## 背景

在 ADR-0080 与 ADR-0083 落地后，框架虽具备基础性能监控与显存盘点能力，但单帧渲染诊断仍停留在 `Performance` 面板二级子视图与纯 CPU 占比线性估算路径，与 `record_frame` 真实的复杂多段 Vulkan 管线（上传、Scatter、`CustomViewportPass`、Canvas、多段 `split_z` UI、Dual-Kawase 模糊金字塔与 2-Pass 亚克力合成）存在四项结构性断层：

1. **观测口径失真且覆盖不全**：固定 6 槽时间戳环无法覆盖多段 `split_z`、模糊金字塔与外部 3D 视口耗时；旧单帧抓帧按 CPU 图元占比线性推算 GPU 耗时与 DrawCall，与真实 GPU 行为脱节。
2. **缺少真实中间目标、像素历史与诊断视图**：排查黑屏、裁剪异常、Early-Z 剔除或亚克力预乘穿帮时，无法原地检视真实 Color/Depth/Blur 纹理、按物理像素 `(x, y)` 回溯混合前后 RGBA 或热切 Overdraw/Wireframe/ClipBounds 诊断视图。
3. **F12 信息架构与交互存在瓶颈**：单帧调试寄生在 `Performance` 二级页签下，缺少宽屏三栏与 Docked 窄幅响应式工作台；`TextureInspector` 未从 `Vram` 抽取复用；主视口元素拾取与像素拾取缺乏全局互斥模态，且既有 `Elements` 键盘处理缺少面板守卫。
4. **Agent / MCP 缺少一等公民渲染调试闭环**：旧 `perf_capture_frame` 仅返回 CPU 估算值，缺少面向 Token 预算的两阶段下钻协议、像素统计与安全 PNG 读回、像素历史、跨帧管线 Diff 及人机联动，且空闲零重绘（ADR-0103）与双层 GPU 生命周期防线尚未贯通抓帧全链路。

## 决策

### 1. GPU 真实观测内核、混合 RT 截存与按需离屏重放（`unbound-gpu`）

- **单一 `DynamicTimestampPool` + RAII `PassScope`**：
  - 以按 `frames_in_flight` 隔离、`MAX_QUERIES_PER_FRAME = 128` 的 `DynamicTimestampPool` 彻底取代固定 6 槽 `TimestampRing`；每帧严格追踪实际写入的 `used_marks`，重置与无 `WAIT` 标志的 `VK_QUERY_RESULT_64_BIT` 读回仅覆盖 `0..used_marks`，补齐 `timestamp_valid_bits` 校验与回绕掩码。
  - 超过 128 槽时安全截断剩余 GPU 时间戳并置 `timestamps_truncated = true`，完整保留逻辑事件树而不 panic。`Off` 态下 `PassScope` 单分支零开销短路；开启态从同一棵事件树同源派生 F9 `FrameTiming`。
- **Indirect 实发数异步回读**：
  - 为 `indirect.comp` 输出缓冲追加 `TRANSFER_SRC`，懒分配 4 KiB `HostVisible` 回读缓冲并在既有屏障后执行 `cmd_copy_buffer` 拷出 256B `draw_count`/`draw_args`，待围栏退役后零阻塞直读。
- **`Off` / `Timing-Only` / `Inspect` 三态隔离与混合 RT 截存**：
  - `Timing-Only` 仅启用时间戳与 256B Indirect 回读，严禁任何 RT 图像拷贝。
  - `Inspect` 单帧仅截存不可重放或高价值锚点 RT（活跃 `CustomViewport` 离屏结果、最终合成 Color + 末段 `D32_SFLOAT` Depth、存在 `Backdrop` 时的关键合成前锚点），严守单帧显存硬顶 **1080p `<= 64 MiB`、4K `<= 96 MiB`（`<= 3` 张全分辨率）**，热路径严禁 4K 半分辨率 Blit。
  - 中间 `split_z` UI 分段、Dual-Kawase 模糊金字塔中间层与 Pass 内第 `k` 图元单步，一律基于冻结 `SceneUpload` 四数组（primitives / clips / transforms / backdrops）与外部纹理句柄及 `generation`/`content_generation` 快照离屏按需重放并缓存；检测到跨帧外部图集或视频表面代次变更时，在元数据返回 `stale_resources` 告警而不深拷贝图集。
- **内部瞬态 RT `TRANSFER_SRC` 限定修订与 Swapchain 镜像兜底**：
  - 业务纹理、图集页与外部/视频纹理继续严格遵守 ADR-0083 零改动运行时 `ImageUsageFlags`。
  - 显式限定修订 ADR-0083 决策 3：仅对引擎内部 3 类瞬态目标（`DepthAttachment`、`CustomViewport` 深度图、`BlurTargets`）追加 `VK_IMAGE_USAGE_TRANSFER_SRC_BIT`，且仅在 `Inspect` 抓帧单帧的对应 Pass `end_rendering` 后即时截存；当平台 Swapchain 缺少 `TRANSFER_SRC` 时，仅在 `Inspect` 单帧将主渲染目标临时路由至同尺寸离屏 Color 镜像并于帧末 `cmd_blit_image` 呈现。
- **`CustomViewportPass` 零签名变更封口**：
  - 在 `CustomViewportManager` 录制入口内部传入 `Option<&mut CaptureSink>`（关闭态 `None` 零分配），由宿主外壳自动录制父事件与 `pre_render` / `record_pass` 子时间戳并在 `post_barriers` 后按需截存 `resolve_image`（及可选深度图）。`CustomViewportPass` 公开 trait 零方法增删、零签名变更，严守 ADR-0090 与 ADR-0093。
- **三类确定性 Pixel History 与 6 种懒编译诊断视图**：
  - `(px, py)` Pixel History 统一输出三类贡献：`UiPrimitive`（CPU 依据剔除/不透明核/裁剪粗筛候选图元并反查源码位置，在单个离屏 CB 内设偶对齐 `2×2` Scissor 复用 `uber_normal` 逐条重放回读 `before_rgba`/`after_rgba` 与剔除原因）、`BackdropComposite`（采样对应段模糊输出）与 `CustomViewportOpaque`（采样截存 `resolve_image`，标明 `viewport_id` 与 `debug_label` 且不穿透外部 3D DrawCall）。
  - 在 `Pipelines` 内新增懒编译 `Option<DiagnosticPipelines>`（常规 19 个着色器零字节修改），提供 6 种 `DiagnosticViewMode`：`Normal`、`Overdraw`（`ONE/ONE` 加法片元）、`Wireframe`（片元 `v_local`/`fwidth` 描边）、`ClipBounds`（读取 `pc.clips_bda`）、`OpaqueCore`（复用 `opaque_core` 解锁颜色写掩码）与 `PassIsolation`（仅录制指定 `pass_index`），支持冻结画布与实时主视口双作用面。
- **双预览槽位与无停顿解绑**：
  - 扩展 `Renderer` 预览绑定、`DevToolsWindowSurface`、`DevToolsPanelOutput` 与合并输出为 `[Option<PreviewSlotBinding>; 2]`；解绑与强作废统一沿用 `wait_all_in_flight_and_unbind_preview`，严禁 `vkDeviceWaitIdle`。

### 2. 每窗 `RenderCaptureStore`、ADR-0103 非阻塞状态机与双层 Epoch 防线（`unbound-app`）

- **零兼容债清退与每窗独占仓库**：
  - 彻底删除旧纯 CPU 估算模块 `frame_capture.rs` 与 `PerformanceCollector` 旧抓帧单槽；在无 GPU 的 L2 环境或不支持时间戳硬件上，GPU 指标诚实返回 `MetricAvailability::Unavailable` / `None`。
  - 在每窗口 `AppRuntime` 内部落地独占写的 `RenderCaptureStore`（F12 与 MCP 同源只读，独立于 `TelemetryMode::Off`），严守 `MAX_CAPTURES = 4`、`MAX_BYTES = 128 MiB`、`TTL = 300s`；F12 选中态 `pin` 仅豁免 300s TTL，**绝不豁免 128 MiB 硬顶**（按“先最旧非选中帧、次最旧帧”驱逐，保证 `<= 96 MiB` 新帧必可落库不死锁）。
- **ADR-0103 非阻塞单帧唤醒状态机**：
  - 状态机严格流转 `Idle → Armed → Capturing → WaitingReadback → Idle`。收到抓帧请求后延迟回执不阻塞 UI 主线程，正常可渲染窗仅发出一次性 `request_redraw()`（严禁修改 `TelemetryMode` 或置 `keep_animating`），提交后以 `4–8 ms` 短定时非阻塞轮询围栏，受硬超时 `min(timeoutMs, 5000ms)` 约束。
  - 同帧多请求合流，且 `timing_only` 与 `inspect` 并发时自动升级为 `inspect`；不可渲染窗（`minimized` / `0x0` / `Suspended` 且非 `--offscreen`）立即快败返回 `WINDOW_NOT_RENDERABLE`。
- **双层 `(device_epoch, surface_epoch)` 分级失效**：
  - `device_epoch` 递增（ADR-0102 `DeviceLost` 恢复）或窗口关闭时强作废：解绑预览、取消在飞读回并清空 Store，返回 `CAPTURE_ABORTED_DEVICE_LOST`。
  - `surface_epoch` 递增（Resize / Swapchain 重建）仅取消在飞任务并返回可重试的 `CAPTURE_ABORTED_RESIZE`，完整保留已落库历史 `capture_id` 及离屏快照，并打标 `viewport_resized_since_capture: true` 供 UI 展示非阻断告警。
- **宿主叠层硬隔离与私有落盘目录**：
  - 默认 `includeDevtools = false` 时透传 `host_primitive_count` 至 `Renderer`，宿主图元绘制完毕立即封口 `CaptureSink` 与 Color RT，随后再向 Swapchain 绘制 DevTools 高亮/停靠面板与 F9 浮层；在 Docked DevTools 存在叠层时，`render_frame_with_capture_isolation` 按扣除面板占用区后的宿主内容区物理尺寸 `host_extent` 与对应 `camera` / `host_offset` 偏移执行离屏裁剪捕获，使 `FinalColor`/`FinalDepth`、`frozen_scene`、`TextureInspector` 预览与 `render_pixel_history` 统一至 `(0..host_w, 0..host_h)` 宿主物理像素坐标系；仅 `test_injectors_enabled()` 或 Debug 模式允许 `includeDevtools: true`。
  - 读回 PNG 统一落盘于用户私有运行时目录 `<runtime_base>/render-captures/<pid>/`（目录 `0700`、文件 `0600`，严禁客户端传入路径，条目淘汰与进程退出自动清理），并同步迁移既有 `vram_export_dir`。

### 3. F12 第 5 顶层 `Frame` 工作台、共享 `TextureInspector` 与交互联动（`unbound-devtools` + `unbound-app`）

- **5 Tab 顶层导航与独立守卫**：
  - `DevToolsPanel::ALL` 扩展为 `[Elements, Console, Performance, Frame, Vram]`（双语 `"Frame"` / `"帧调试"`，`show_tab_icons` 折叠阈值由 `360px` 提至 `440px`），彻底删除 `PerformanceSubView::FrameCapture`（`Performance` 顶栏仅保留「Capture Frame →」快捷跳转）。
  - `TelemetryConsumer::DevToolsPerf` 严格保持仅 `Performance` 激活；`Frame` 使用独立 `frame_panel_active` 守卫，切入 `Frame` 绝不触发空闲持续采样。
- **共享 `TextureInspector` 与双路径对称透传**：
  - 从 `Vram` 面板抽取共享 `TextureInspector`（经 `TextureInspectorCaps` 裁剪显隐，保证 `Vram` 零回归），支持 7 通道过滤、锚定缩放平移、棋盘格、PNG 导出、`D32_SFLOAT` 值域重映射与参数条、HDR ToneMap 与 EV/Gamma 调节、显式 A/B 槽位卷帘对比（Wipe Compare，Docked 与 Undocked 双路径统一按 `full_tex_rect` 归一化拖拽比例）与像素十字准星；窄/中宽画布下溢出工具收敛进「更多」菜单而非静默跳过，诊断作用面文案统一使用 `Target: Canvas` / `Target: Live`（避免与画面冻结混淆），并在 Docked 与 Undocked 两条路径对称补齐 `GpuInspectorParams`、双预览槽透传与 `F6` 三栏地标 / Undocked 无障碍语义角色。
- **三档响应式断点与 ADR-0062 滚动治理**：
  - `>= 960px` 三栏（事件树 | 画布 | 右侧 3 Tab `Pipeline`/`Resources`/`Pixel` + 双拖拽分割条）；`640..960px` 两栏（事件树 | 上画布 + 下 3 Tab）；`< 640px` 顶部步进条 + 抓帧 + 一键 Undock、中部常驻画布（通道条 `< 420px` 自动折叠为下拉）+ 底部 4 Tab 抽屉（`Events`/`Pipeline`/`Resources`/`Pixel`）。
  - 裁剪统一走 `output.clips`，DevTools 滚动区扩为 8 区（新增 `frame_events_scroll`、`frame_inspector_scroll`）且全部显式声明 `ScrollPersistence::Ephemeral`（ADR-0062）。
- **全局互斥拾取、双向锚定与键盘守卫修复**：
  - 拾取状态升格为全局互斥 `DevToolsPickMode::{Off, Element, Pixel}`，与 `65_000..=65_199` 高亮层互斥（`65_016..=65_019` 选中 Draw/Scissor 框，`65_024..=65_029` 十字准星与坐标标牌）；画布顶栏非阻断展示 `viewport_resized_since_capture` / `stale_resources` / `timestamps_truncated` 告警徽标。
  - 实现 `Frame → Elements`、`Frame → Vram` 与 `Elements → Frame`（右键菜单）双向锚定跳转，目标已卸载时以 Toast 非阻断提示；同步修复既有 `Elements` 键盘处理缺失 `active_panel == Elements` 守卫的泄漏缺陷，并落实 `Frame` 键盘流（`Up/Down`、`Left/Right`、`[`/`]`、`P`、分层 `Escape`）。

### 4. 一等公民 Agent/MCP `render_*` 两阶段下钻协议（`unbound-mcp` + `unbound-app`）

- **8 工具三端对等矩阵（MCP / REST `/render/*` / CLI `ctl render <subcmd>`）**：
  1. `render_capture`：返回 `<= 8 KiB` 摘要、`captureId`、Pass 概览与顶层告警（严禁内联全量树/图元/Base64）；
  2. `render_list_captures`：列出当前存活 `captureId`、模式、显存占用、TTL、`pinned` 与 Epoch 状态；
  3. `render_list_events`：分页事件树（硬上限 `200` 条/页），含录制序 `event_id: u32`、耗时、Indirect 实发数与语义锚点；
  4. `render_inspect_event`：返回指定事件管线状态、资源元信息、合并诊断告警块与可选图元分页（`<= 50` 条/页）；
  5. `render_pixel_history`：使用宿主内容物理像素坐标系（自动扣除 `last_host_offset` 并校验越界，硬上限 `128` 条）；
  6. `render_readback_target`：默认 `format: "png_path"` 返回像素统计（`min`/`max`/`mean`/`nonZeroRatio`/`nanInfCount`/`sha256`）与私有落盘路径；`inline_png` 限 `maxDim <= 512`；另支持 `stats_only`；
  7. `render_diff_captures`：双 `captureId` Pass 结构、耗时、图元与 Indirect 增量对比（与 `perf_diff` 解耦）；
  8. `render_set_diagnostic_mode`：切换窗口实时主视口诊断叠加视图。
- **整删旧入口、多窗路由与权限防线**：
  - 全链路删除旧 `perf_capture_frame`（MCP / REST / CLI / 协议与桥接命令）；升级 `devtools_navigate` 支持 `panel: "frame"`、删除 `perfView: "frameCapture"` 并追加 `captureId`/`eventId`/`pixel`。
  - `GatewayState` 维护轻量 `capture_id -> window_id` 索引（全局单调 `capture_id: u64`），跨窗误用返回 `CAPTURE_WINDOW_MISMATCH`，过期返回 `CAPTURE_EXPIRED` 并附存活 `activeCaptureIds`（严禁静默回退最新帧）；Undocked DevTools 窗不注册进窗口表，`window: "focused"` 自动回退绑定宿主窗。
  - 全部 `render_*` 工具统一归入 `McpCapabilityTier::UiControl` 并标注 `ToolAnnotations`；`CrossDeviceHttp` 模式默认禁用 `png_path`（返回 `PNG_PATH_DISABLED_CROSS_DEVICE`），强制使用 `stats_only` 或 `inline_png`。
  - 在 `RenderFrameCapture` 零成本预留 `schema_version: u32 = 1` 与 `trigger: CaptureTrigger::Manual`，供 P1 瞬态条件抓帧与 `.ubcap` 离线包扩展。

### 5. Lavapipe CI 断言分层与量化基线

- **实测基线（`#1457`，Ubuntu 24.04 Mesa Lavapipe 25.2.8）**：
  - `DynamicTimestampPool` 围栏退役后无 `WAIT` 读回 0 次 `VK_NOT_READY`、100% 单调；16 槽读回中位 `0.41 ms`，固定 128 槽读回 `4.23 ms`（确立按 `used_marks` 动态读回铁律）。
  - `Timing-Only` 相对 `Off` 偏差仅 `+0.79%`；`Inspect` 4K 5 阶段全截存达 `158.20 MiB`（击穿 128 MiB 硬顶），4K 半分辨率 Blit 耗时 `7.42 ms`（纯拷贝 `1.17 ms` 的 `6.3×`，确立混合 RT 截存 + 离屏按需重放策略）。
  - Indirect 256B 回读 `21.07 µs` 全位精确；`D32_SFLOAT` 回读精确；`2×2` Scissor Pixel History 在 `K = 30` 时仅 `0.041 ms` / `480 B` 全步精确。
- **CI 断言分层规范**：
  - **确定性精确强断言**：Indirect 256B `draw_count`、`D32_SFLOAT` Reverse-Z 深度值、`2×2` Scissor 三类 Pixel History RGBA 序列、6 种诊断视图渲染像素、超 128 槽安全截断、`RenderCaptureStore` 4 槽/128 MiB/300s 驱逐、双层 Epoch 失效与 5 类错误码。
  - **软光栅时间戳宽松断言**：结合 `is_software_rasterizer()`，在 Lavapipe 上不对绝对毫秒数做脆弱阈值断言，仅断言非零、单调递增、常规场景 `timestamps_truncated == false`、Pass 事件树覆盖完整及与 F9 `FrameTiming` 同源一致。

## 备选方案对比

- **方案 A：保留 6 槽 `TimestampRing` 与旧 `frame_capture.rs` / `PerformanceSubView::FrameCapture` / `perf_capture_frame` 兼容壳**
  - 否决原因：导致 F9 与 F12 观测口径长期分裂，且违背零兼容债原则。
- **方案 B：固定按 128 槽上限执行 `vkGetQueryPoolResults`，或抓帧期全阶段 RT 截存 + 4K 半分辨率 Blit**
  - 否决原因：Lavapipe 实测 128 槽固定读回劣化至 `4.23 ms`；4K 5 阶段截存达 `158.20 MiB` 击穿 128 MiB 硬顶，4K Blit 耗时 `7.42 ms` 且无法支持 Pass 内第 `k` 图元单步。
- **方案 C：修改 19 个常规着色器插入诊断/Pixel History 分支，或开启 `PolygonMode::LINE`**
  - 否决原因：破坏 `opaque_core` Early-Z 优化并引发管线变体爆炸，且设备未开启 `fill_mode_non_solid`。
- **方案 D：`surface_epoch` 递增（Resize）时清空历史帧，或允许 F12 `pin` 绝对豁免 128 MiB 硬顶**
  - 否决原因：前者在 Docked 拖拽面板宽度时瞬间销毁已抓帧；后者在 4K 单帧 `96 MiB` 下会导致后续抓帧死锁。
- **方案 E：将 `render_diff_captures` 并入 `perf_diff`，或新增第 7 档 `McpCapabilityTier`**
  - 否决原因：污染时序基线 Diff 语义，且破坏下游 `McpSettingsConfig` 枚举反序列化兼容性。

## 权衡与后果

- **正面**：
  - 人类开发者（F12 `Frame`）与 AI Coding Agent（`render_*`）严格共享同一份真实 GPU 事件树、混合 RT 快照、Pixel History 与诊断视图，彻底消除假数据误导。
  - 常态未抓帧严格遵守 ADR-0103 零查询、零拷贝与零空闲重绘红线；常规 19 个着色器与 `CustomViewportPass` 外部契约零侵入。
  - 两阶段下钻协议将首跳摘要控制在 `<= 8 KiB`，在保护 Agent Token 预算的同时支持按需像素级取证与人机界面联动。
- **约束与后续范围**：
  - `CustomViewportOpaque` 仅记录外部视口整体耗时与 `resolve_image` 采样，不穿透外部 3D 渲染器内部 DrawCall；着色器反汇编与 GPU 寄存器级调试仍交由外部专用图形调试器处理。
  - P1 瞬态条件自动抓帧与 `.ubcap` 离线抓帧包移出本期，已在领域模型预留 `schema_version = 1` 与 `CaptureTrigger::Manual` 扩展位。

## 2026-12-22 修订注记（`DepthAttachment` 按需 `TRANSFER_SRC`）

- 修订决策 1 中「内部瞬态 RT `TRANSFER_SRC` 限定修订」条款：`DepthAttachment` 改为单实例共享 `D32_SFLOAT` 且**默认不挂** `VK_IMAGE_USAGE_TRANSFER_SRC_BIT`，仅在 DevTools `Inspect` 抓帧激活时按需重建/切换带 `TRANSFER_SRC` 的附件，退出后恢复默认并异步延迟销毁旧附件；常态帧保持零 `TRANSFER_SRC` 开销。
- 同步对齐 `DEFAULT_MIN_RESIDENT_BYTES = 256 KiB`，严格维持 `staging_breakdown.total_bytes() == ledger.staging_bytes` 恒等式。
