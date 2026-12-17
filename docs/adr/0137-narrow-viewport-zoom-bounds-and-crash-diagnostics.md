# ADR 0137：窄视口高缩放安全边界统一、FFI 零展开防护与无锁崩溃黑匣子架构

- **Status**: accepted
- **关联议题**：#2009（主 Spec）、#2010（安全钳制与文本层加固）、#2011（Win32 FFI 全量防展开与可选底层崩溃原语）、#2012（原子 GPU 阶段面包屑与 `DeviceLostReport`）、#2013（运行时缩放上限统一、无锁黑匣子集成、回归测试与架构沉淀）
- **演进关系**：承接 `ADR-0062`（状态持久化与框架层零隐式磁盘 I/O 红线）、`ADR-0068`（Opt-in 崩溃诊断与纯内存面包屑）与 `ADR-0069`（非 Panic 运行期故障与 `DeviceLost` 熔断器）；为所有外部桌面宿主应用提供经 `unbound-ui` Facade 统一导出的零堆分配黑匣子与平台崩溃诊断原语。

## Context

在 Windows 高 DPI 显示环境下，当用户连续放大界面（如 `Ctrl+滚轮` 或高倍 `ui_scale`）或开启 DevTools 并拖拽缩窄窗口/分隔条时，逻辑视口急剧萎缩，暴露出两类叠加系统性风险：

1. **窄视口与高缩放下的确定性 panic 及文本图集退化**：
   - 多处控件、DevTools 性能面板与启动页在窄逻辑尺寸下直接调用 `f32::clamp(min, max)`，当计算出的 `max < min`（或外部配置注入非有限/反转边界）时在 Release 构建中直接触发 `panic`；
   - `unbound-app` 与 `unbound-ui` Facade 两套运行时的 `effective_scale` 上限割裂（`6.0` 与 `4.0`），且 Facade 逻辑视口缺少 `.max(1.0)` 下限保底；
   - Facade `TextSystem` 未每帧推进 `GlyphCache::begin_frame()`，导致 `atlas_clock` 恒为 `0`，高缩放切档时触发图集帧内抖动；DirectWrite 光栅化与全局 `IDWriteTextFormat` 缓存亦缺少尺寸上限、乘法溢出保护与有界淘汰策略。
2. **Win32 FFI 边界裸露与极端崩溃现场盲区**：
   - `unbound-platform` 中全部 10 处 Win32 `extern "system"` 回调未包裹 `catch_unwind`，一旦模态缩放等系统回调期间发生 Rust panic 并展开至 FFI 边界，进程即触发 `panic_cannot_unwind` → `__fastfail(0xC0000409)` 静默暴毙，绕过全部常规异常钩子；
   - 框架缺少固定布局的无锁黑匣子快照、可选 Windows 底层异常捕获原语以及原子 GPU 阶段面包屑，宿主应用在栈溢出、硬件异常或 `VK_ERROR_DEVICE_LOST` 发生时无法零分配提取完整运行现场。

## Decision

### 1. 无 Panic 安全钳制与高缩放文本层加固（`unbound-math` / `unbound-widgets` / `unbound-devtools` / `unbound-text` / `unbound-app`）

- 在基础数学 crate `crates/unbound-math` 提供无 panic 原语 `clamp_safe(val, min, max)` 与 `clamp_safe_f64`：当 `min > max` 时收敛至可用上限 `max`，遇到 `NaN` / `±Inf` 时回落至有效有限边界或 `0.0`，绝不触发 `f32::clamp` panic。
- 定向清零全部实证高危 `.clamp()` 必崩点（`perf_emit.rs`、`vertical_tab_strip.rs`、`tooltip.rs`、`ergonomics.rs` 与 `splash.rs`），不机械重写全仓已确认安全的 `.clamp()` 调用。
- `crates/unbound-text` 新增跨平台 `directwrite_guard` 模块，为 DirectWrite 单字形光栅化建立 `MAX_GLYPH_RASTER_DIM = 1024` 尺寸上限与 `checked_mul` 溢出防护，并将全局 `IDWriteTextFormat` 缓存升级为容量 `256` 的有界 LRU 缓存（`#[cfg(all(windows, feature = "backend-directwrite"))]` 严格隔离）。

### 2. 两套运行时缩放上限与逻辑视口不变量统一（`unbound-app` / `unbound-ui`）

- 将 `unbound-app`（`AppContext::effective_scale` 与 `WorkspaceWindowShell::set_window_scale_factor`）与 `unbound-ui` Facade（`AppContext::effective_scale`）的总缩放比统一对齐至 **`[0.5, 4.0]`**，清理过时注释。
- 两套运行时的物理到逻辑视口换算均强制执行 **`.max(1.0)`** 保底，杜绝极小物理窗口叠加高缩放时出现零或亚像素退化逻辑视口。
- 修复 `unbound-ui::TextSystem` 新增 `begin_frame(frame: u64)` 与 `atlas_clock()`，在 Facade 全部 4 处帧入口与 `icon_atlas.begin_frame` 同步推进 `GlyphCache::begin_frame(frame)`，并将实时 `atlas_clock` 透传至 `TextCtx`。

### 3. Win32 FFI 全量防展开闸门与可选底层崩溃原语（`unbound-platform::crash_guard`）

- **FFI 边界零展开不变量**：`unbound-platform` 全部 10/10 处 Win32 `extern "system"` 回调统一包裹 `guard_ffi_callback`，热路径零堆分配；捕获 panic 后保留首个根因 payload 至线程局部槽位、通知可选观察者，并由主消息循环在 `DispatchMessageW` 返回后调用 `propagate_pending_ffi_panic()` 安全恢复展开或上报。
- **Windows 可选底层崩溃原语（严格 `#[cfg(windows)]` 隔离）**：
  - First-Chance VEH（`AddVectoredExceptionHandler(1, ...)`），精准拦截 5 类致命硬件异常（`0xC00000FD`、`0xC0000005`、`0xC000001D`、`0xC0000094`、`0xC0000374`），放行 C++/CLR/调试器非致命异常；
  - 预创建 1 MiB 独立栈 Dump 辅助线程，通过 Win32 Event 唤醒并在未受损栈上执行预加载 `dbghelp.dll!MiniDumpWriteDump`；
  - CRT 钩子（`SIGABRT`、`_set_invalid_parameter_handler`、`_set_purecall_handler`）与 `ensure_thread_stack_guarantee`（封装 `SetThreadStackGuarantee(65_536)`）；
  - 崩溃路径严格遵守零堆分配与 `CrashReentrancyGate`（`AtomicBool` 一次性重入闸门）。

### 4. 无锁黑匣子快照、GPU 阶段面包屑与 Facade 统一导出（`unbound-gpu` / `unbound-app::crash` / `unbound-ui`）

- **原子 GPU 阶段面包屑（`unbound-gpu`）**：新增 `GpuPhaseBreadcrumb`、`DevToolsWindowState`、`AtomicGpuPhaseTracker`（全局 `GLOBAL_GPU_PHASE_TRACKER`）与 `#[repr(C)]` `DeviceLostReport`，在 Swapchain 重建/获取/呈现、Atlas 上传、CommandBuffer 提交前后零分配更新，并随 `GpuError::DeviceLost` 输出 `extent`、`effective_scale` 与 DevTools 窗口状态。
- **无锁帧飞行记录仪（`unbound-app::crash`）**：新增 `FrameFlightRecorder`（全局 `GLOBAL_FLIGHT_RECORDER`）与固定 320 字节、零隐式填充的 `#[repr(C)]` `FrameFlightSnapshot`（携带魔数 `FLIGHT_RECORDER_MAGIC`、版本号、Seqlock 偶数序列号、`FlightFramePhase`、帧号、缩放三元组、逻辑/物理视口、DevTools 开关与停靠态、GPU 阶段/元数据及 FFI panic 计数与回调名）。读写路径全原子、零堆分配、有界重试防死锁，提供 `to_le_bytes` / `from_le_bytes` 供宿主直接同步至跨进程共享内存，并提供 `export_breadcrumbs_for_host()` 供宿主崩溃复盘系统一键合并。
- **Facade 唯一入口重导出（`crates/unbound-ui`）**：统一重导出 `crash_guard`、`crash`、`FrameFlightRecorder`、`FrameFlightSnapshot`、`FlightFramePhase`、`GLOBAL_FLIGHT_RECORDER`、`capture_flight_snapshot`、`export_breadcrumbs_for_host`、`DeviceLostReport`、`DevToolsWindowState`、`GpuPhaseBreadcrumb` 与 `clamp_safe`，确保外部宿主严格通过 Facade 消费框架崩溃诊断能力。

## Rejected Alternatives

1. **仅修复已知 `.clamp()` 必崩点，不统一缩放上限与文本层**：会保留 `unbound-app`（`6.0`）与 Facade（`4.0`）行为分裂、Facade `atlas_clock == 0` 图集抖动以及 DirectWrite 无界分配风险。
2. **全仓机械替换全部 550+ 处 `.clamp()` 调用**：审查噪音过高且容易掩盖真实布局几何缺陷。
3. **将 VEH / 独立 Dump 线程 / CRT 钩子下沉至单一业务宿主**：违背框架复用原则，且导致上游无法在框架层做跨平台回归验收。
4. **使用 `Mutex` 保护 `FrameFlightRecorder`**：在 First-Chance VEH 或栈溢出/异常线程采样时存在死锁风险，因此必须采用全原子 + 有界重试 Seqlock。

## Consequences

- **正面收益**：
  - 极端窄视口（`64×64dp` / `160×120dp` / `320×180dp`）× 高缩放（`3.5x` UI / `4.0x` effective）× DevTools 停靠/独立切换/Resize 全面防崩溃且具备确定性回归门禁；
  - Win32 模态回调 panic 不再静默触发 `__fastfail(0xC0000409)`，外部宿主可通过 Facade 零样板接入 First-Chance VEH、独立 Dump 线程、无锁 320 字节黑匣子快照与 `export_breadcrumbs_for_host()`。
- **权衡与后续**：
  - `effective_scale` 上限从 `6.0` 收敛至 `4.0` 后，高 DPI 显示器（如 `2.0x` OS 缩放）配合 `3.5x` UI 缩放时总缩放比稳定封顶于 `4.0x`，防止单字形与交换链显存指数级膨胀；
  - 下游宿主应用在推进子模块指针后，可直接调用 `unbound_ui::crash_guard::install_crash_guard` 与 `unbound_ui::capture_flight_snapshot().to_le_bytes()` 对接进程外看门狗共享内存与崩溃复盘流程。
