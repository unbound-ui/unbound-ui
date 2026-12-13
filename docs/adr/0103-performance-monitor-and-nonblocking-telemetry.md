# 独立性能监测器与非阻塞帧遥测边界

Status: accepted

为了给所有下游应用与 Showcase 提供开箱即用、真实可信的实时性能观测能力，我们将性能监测收口为跨 `unbound-gpu`、`unbound-app` 与 `unbound-widgets` 的单向分层架构：

- **非阻塞按需 GPU 计时（`unbound-gpu`）**：`TimestampScope` 按 `frames_in_flight` 槽位轮转，仅在性能监测器激活时写入时间戳，并在后续复用同一退役槽位（围栏已完成）时零阻塞读回；硬件不支持时间戳时降级为 `None`（界面显示 `N/A`），监测关闭时零 GPU query 开销。
- **运行时自动采集与只读快照（`unbound-app`）**：`WindowRunner` 与 `AppRuntime` 自动汇总帧节奏、CPU 分阶段耗时、GPU `FrameStats`/`FrameTiming` 及缓冲池/图集水位，通过 `ViewContext` 暴露只读 `PerformanceSnapshot`，并允许下游应用注册自定义指标槽；同时提供可配置热键（默认 `F12`）的窗口级浮层托管开关。
- **纯展示独立组件（`unbound-widgets`）**：`PerformanceMonitor` 仅消费 `PerformanceSnapshot` 与纯值配置，不反向依赖 `unbound-app`，统一支持 Compact 胶囊、Standard 浮层卡片（应用内亚克力底板、四角停靠与可选鼠标穿透）以及 Expanded 嵌入式面板，并与帧率上限控制栏解耦。
- **按需重绘统计口径与零自激重绘**：严格区分“单帧实际工作耗时”与“呈现间隔”，超过空闲休眠阈值（`> 250 ms`）的唤醒间隔不计入卡顿尖峰或 1% Low，静止态标注 `Idle`；开启监测器本身绝不触发空闲空转重绘，曲线逐帧推进、数字读数按 `150 ms` 节流防抖。

## Considered Options

- **仅做 `unbound-widgets` 纯手动喂数组件**：会迫使每个下游项目在主循环重复实现帧计时、EMA/P95 统计与 GPU 统计桥接，易出现像 Showcase 旧版那样的硬编码与合成假曲线。
- **常驻开启 GPU 时间戳或沿用阻塞式 `read_gpu_ms()`**：前者在未打开监测器时仍持续消耗 GPU query，后者会在渲染热路径引入 `wait_for_fences` 气泡。
- **第一版内置 OS 进程 RSS 内存采集**：需要引入跨平台 `unsafe` 系统调用，本期优先复用引擎内零成本的 `PoolStats` / `TlsfStats` 与图集水位，进程级内存可由下游通过自定义指标槽按需注入。

## Consequences

- `unbound-widgets` 保持零运行时依赖，支持在无头测试与 `WidgetCatalogId::PerformanceMonitor` 目录页直接渲染与断言。
- Showcase 的旧 `draw_hud`、`Telemetry` 专页手写卡片及 `main.rs` 手写 EMA 将整体替换为 `PerformanceMonitor`，仅保留 Telemetry 页独立的帧率上限控制栏。
