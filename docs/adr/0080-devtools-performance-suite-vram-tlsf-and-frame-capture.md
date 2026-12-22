# ADR 0080: DevTools Performance 套件、TLSF 显存拓扑与语义级单帧渲染解剖

## 状态

已采纳（2026-12-07）；决策 1、5、6 已由 ADR-0116 修订升级（2026-12-14）

## 背景

在独立 `PerformanceMonitor` 浮层（ADR-0071）与 Chrome 风格 UI DevTools（ADR-0074、ADR-0075、ADR-0077）落地之后，框架虽具备基础的帧率 HUD 与元素检查能力，但在面向重型工作台与 AI Agent 自动化性能诊断时仍存在六项结构性缺口：

1. **DevTools 仅有单顶层面板且与性能诊断割裂**：`F12` DevTools 长期锁定为 `Elements` 单视图，开发者只能在狭窄的详情子 Tab 内查看粗糙帧耗时，缺少与 Chrome DevTools 对齐的顶层 `Performance` 剖析面板（时间线、内存与显存拓扑、单帧渲染解剖）。
2. **二元开关无法承载多消费者与录制会话**：旧版性能采集器仅以 F9 浮层可见性作为唯一开关，无法在 `F9` 浮层、DevTools `Performance` 面板与 Control Plane / Agent 三个消费者之间独立启停，也缺少面向长周期剖析的显式 `Recording` 录制态。
3. **观察者效应污染宿主统计基线**：开启停靠 DevTools 或 F9 浮层后，诊断覆盖层自身会发射大量 UI 图元与字形；若未在覆盖层注入前冻结宿主场景基线，性能面板与单帧捕获将把调试 UI 自身算入宿主图元数与字形数，导致诊断结论失真。
4. **缺少块级显存可视化与跨平台内存真相**：`TlsfStats` 仅提供标量汇总，无法定位持久化缓冲池的空洞分布与 Epoch 隔离积压；同时缺少零重依赖的跨平台进程 RAM 账本，以及在无头环境、软光栅（Lavapipe / SwiftShader）或缺失 `VK_EXT_memory_budget` 扩展时的显式降级语义。
5. **缺少内嵌单帧渲染解剖能力**：面对高图元数或局部过度绘制（Overdraw）场景，开发者缺少无需外挂 RenderDoc 即可在引擎内一键检视 Pass 汇总、图元明细、源码位置反解与 Overdraw 热力图的能力。
6. **Control Plane 缺少非阻塞性能观测与基线回归闭环**：外部 CLI 与 AI Agent 无法在不干扰按需重绘静止零功耗的前提下查询实时性能、显存拓扑、发起两段式录制、捕获单帧或执行命名基线 Diff，也无法远程联动 DevTools 面板切换与图元高亮。

## 决策

### 1. DevTools 顶层多 Tab 注册表与 F9 轻浮层共存（ADR-0116 修订）

- DevTools 顶层一级面板体系已演进为 5 Tab 注册表（`DevToolsPanel::ALL = [Elements, Console, Performance, Frame, Vram]`，详见 ADR-0116）：原寄生于 `Performance` 下的 `PerformanceSubView::FrameCapture` 已正式删除并升格为独立顶层 `Frame`（中文 `帧调试`）面板，`Performance` 面板保留 `Timeline`、`MemoryVram` 二级子视图及「Capture Frame →」快捷跳转按钮。
- `F9` 独立轻量性能浮层（`PerformanceMonitor`）与 `F12` / `Ctrl+Shift+I` DevTools 保持热键与生命周期完全正交：二者共享同一份运行时采集数据，但互不抢占显隐状态；仅打开 DevTools 的 `Elements`、`Console`、`Frame` 或 `Vram` 面板时绝不激活 `TelemetryConsumer::DevToolsPerf` 持续性能采集。

### 2. 三档按需采集契约（`Off` / `Live` / `Recording`）与多消费者位掩码解耦

- `PerformanceCollector` 以三档状态机 `TelemetryMode` 与独立消费者位掩码 `TelemetryConsumers`（`F9_HUD` / `DEVTOOLS_PERF` / `CONTROL_PLANE`）驱动采集：
  - **`Off`**：无任何活跃消费者且未在录制时，关闭 GPU 时间戳写入、跳过每帧快照深拷贝与 OS 内存探测，仅记录极轻量帧时间戳，维持空闲零功耗与零自激重绘。
  - **`Live`**：任一消费者激活（如打开 F9、切至 DevTools `Performance` 页签或通过 Control Plane 订阅）即自动进入，开启非阻塞 GPU 时间戳、CPU 五阶段耗时汇总与 `>= 250 ms` 节流 RAM/VRAM 水位探测；当所有消费者退出且未在录制时自动回落 `Off`。
  - **`Recording`**：由显式 `start_recording()` 进入，在 `Live` 基础上累加区间帧样本（有界上限防 OOM）、掉帧尖峰、峰值 RAM/VRAM 水位，并自动登记按需 TLSF 拓扑与单帧解剖快照请求。

### 3. 观察者效应硬隔离（Observer-Effect Isolation）

- `AppRuntime::frame()` 在注入 DevTools 高亮、停靠面板与 F9 性能浮层之前，强制冻结纯宿主图元数量（`host_primitive_count`）、纯宿主图元切片（`host_primitives()`）与纯宿主字形计数（`host_glyph_count`）。
- 性能快照、单帧渲染解剖（`FrameCaptureSnapshot`）与 DevTools 自身诊断快照一律只消费冻结后的宿主基线，确保调试界面自身发射的图元与字形永不污染业务性能指标。

### 4. TLSF 物理块三态拓扑快照与显式 `Unavailable` 降级

- `unbound-gpu` 扩展 `TlsfTopologySnapshot`，按物理地址递增导出每个块的 `Allocated` / `Quarantined`（Epoch 隔离待退役）/ `Free` 三态段，并提供 `O(segments + buckets)` 的 `u128` 精确整数投影方法 `project_buckets(bucket_count)`，稳定映射至 DevTools 固定宽度显存格子图。
- 跨平台 RAM 账本（`RamLedger` + `sample_process_ram()`）严守零重依赖与无全局分配器侵入红线：Windows 经 `GetProcessMemoryInfo`（`PROCESS_MEMORY_COUNTERS_EX`）、Linux 经 `/proc/self/status`（严禁读取高开销 `smaps`）采样；框架不声明 `#[global_allocator]`，仅通过可选 `AllocatorStatsProvider` trait 允许宿主按需注入堆分配器统计。
- 所有驱动或平台相关指标统一使用 `MetricAvailability::{Available, Unavailable { reason }}` 显式表达可用性：无头环境、CPU 软光栅（Lavapipe / SwiftShader）、缺少 `VK_EXT_memory_budget` 扩展或未注入分配器时，必须显式返回 `Unavailable { reason }`，绝不将不可用静默伪造为 `0` 或 `Available`。

### 5. GPU 真实观测内核与语义穿透混合架构（ADR-0116 取代原纯 CPU 估算）

- 原基于纯 CPU 图元占比线性估算的 `FrameCaptureSnapshot`（`frame_capture.rs`）已由 **ADR-0116** 正式取代并清退：不再伪造 GPU Pass 耗时与 DrawCall，而是在引擎原生渲染管线内落地 `DynamicTimestampPool` + RAII `PassScope`、Indirect 256B 实发数异步回读、混合 RT 截存（硬顶 1080p `<= 64 MiB` / 4K `<= 96 MiB`）、冻结 `SceneUpload` 离屏按需重放、偶对齐 `2×2` Scissor 像素历史与 6 种懒加载诊断视图，同时保留从 Draw/Pixel 语义穿透反查 `UiWorld` 节点源码位置与跨面板跳转的能力。
- 在无 GPU 的 L2 无头环境或不支持时间戳硬件上，GPU 耗时等硬件字段继续严守决策 4 诚实返回 `MetricAvailability::Unavailable` / `None`，绝不回退为 CPU 线性估算伪造值。

### 6. Control Plane 纯值非阻塞两段式录制、基线 Diff 与 DevTools 双向联动

- Control Plane（HTTP / MCP / `ctl` CLI）保留 `PerfSnapshot`、`PerfMemory`、`PerfRecordStart`、`PerfRecordStop`、`PerfDiff` 与 `DevToolsNavigate`；原 `PerfCaptureFrame` 三端入口已由 ADR-0116 整删并升级为 8 个一等公民 `render_*` 两阶段下钻工具，同时 `DevToolsNavigate` 升级支持 `panel: "frame"` 及 `captureId`/`eventId`/`pixel` 联动定位。
- 只读查询（`PerfSnapshot` / `PerfMemory`）严禁调用 `settle_runtime` 以防打破按需重绘静止态；性能录制采用非阻塞两段式（`start` -> 异步运行业务负载 -> `stop` 汇总），避免长阻塞 HTTP 请求卡死 UI 主线程。
- `PerfDiff` 支持保存命名性能基线并执行确定性全量指标增量对比；`DevToolsNavigate` 直接同步 `DevToolsState` 的显隐、顶层面板、性能子视图与节点/图元高亮，打通 Agent 诊断与人工可视化审阅的双向闭环。

## 备选方案对比

- **方案 A：仅保留 F9 浮层并将所有显存/单帧视图塞入浮动 HUD**
  - 否决原因：浮层空间受限且缺乏树形/列表交互与停靠布局能力，强行塞入 TLSF 格子图与图元明细表会严重遮挡宿主画布并违背 Chrome DevTools 统一入口心智。
- **方案 B：集成底层 Vulkan Layer / GPU 像素读回实现类似 RenderDoc 的抓帧**
  - 否决原因：需要驱动层拦截与同步管线停顿（`vkDeviceWaitIdle` / 图像回读），不仅在 L2 无头环境下完全不可用，还会引入显著的运行时复杂度与跨驱动兼容风险；UI 框架绝大多数性能瓶颈集中在图元数、Pass 切分、Overdraw 与布局重绘，语义级纯 CPU 解剖已能以近零开销定位核心根因。
- **方案 C：单次阻塞式 `POST /perf/record?duration=5s` 接口**
  - 否决原因：长阻塞控制面请求容易触碰网关超时阈值，且在录制期间无法交错执行其他 Control Plane 交互动作（如滚动、切页、触发手势）以构造真实压测场景；两段式 `start`/`stop` 天然支持与任意测试剧本并发组合。
- **方案 D：在框架内声明 `#[global_allocator]` 强绑 `mimalloc` 获取堆分配统计**
  - 否决原因：作为可嵌入的 UI 框架库，侵入全局分配器会与下游宿主二进制自身的内存治理策略冲突；改为可选 trait 注入 + 显式 `Unavailable` 降级是唯一无侵入边界。

## 权衡与后果

- **正面**：
  - 未打开性能消费端时严格维持 `Off` 零开销，开启多个观测面时互不干扰且可独立关闭。
  - 宿主性能统计与单帧捕获完全免疫 DevTools 与 F9 浮层带来的观察者效应。
  - 跨平台内存与显存状态在无头、软光栅与缺扩展环境下诚实降级，消除误导性零值。
  - 人类开发者（DevTools UI）与 AI Agent（Control Plane / MCP）共享同一份采集器、单帧快照、TLSF 拓扑与基线 Diff 引擎，杜绝双套口径。
- **约束**：
  - 语义级单帧渲染解剖不提供逐片元着色器反汇编或 GPU 寄存器级调试；涉及底层驱动或自定义 3D 着色器微调时仍应配合外部 RenderDoc 使用。
  - `FrameCaptureSnapshot` 图元明细与 `RecordingSession` 帧样本均设有硬上限（默认 `2048` 图元与 `7200` 帧），超限时按截断策略保护内存不被诊断工具自身撑爆。

## 2026-12-22 修订注记（轻量块式子分配器与多窗口 `VramBudgetSummary` 口径，#2727）

1. **轻量块式显存子分配器（`SubAllocator`）**：`unbound-gpu` 对小到中型 `Buffer`、托管 `external_texture` 及单实例共享 `DepthAttachment` 引入按 `(memory_type_index, device_address, resource_class)` 分桶的块式子分配器（初始块 `4 MiB`，按需倍增至 `16 MiB`），全空闲块自动归还驱动 `free_memory`，消除逐资源 `vkAllocateMemory` 带来的 WDDM 页对齐放大。
2. **`VramBudgetSummary::uncategorized_delta_bytes` 口径修正**：改为扣除 `tracked_total_bytes + pipeline_internal_bytes`（`compute_uncategorized_delta_bytes`），避免宿主自身深度、排序与补丁等管线内部缓冲被误计为驱动未分类差值。
3. **同 `VkDevice` 多窗口账本聚合**：通过 `aggregate_vram_inventory_snapshots` 与 `Renderer::vram_inventory_snapshot_aggregated` 汇总同一 `Arc<Gpu>` 下多窗口（如宿主主窗 + DevTools 独立窗口）的显存账本与交换链估算，对共享 `Arc<AtlasSet>` 按指针去重且仅取单次设备级 `driver_usage_bytes` / `driver_budget_bytes`。
