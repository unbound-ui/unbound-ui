# 0096：框架极速启动、磁盘管线缓存与全链路冷启瘦身架构（承接 ADR-0070）

- **Status**: accepted

桌面应用与自举展台在冷启动与日常热启动阶段曾长期存在五类结构性瓶颈：缺乏以操作系统进程真实创建时刻为零点的端到端启动里程碑可观测能力与物理下限基线；文本子系统在主线程同步执行全盘系统字体扫描并在多窗口/控件局部引擎间重复实例化；图形子系统以空 `VkPipelineCache` 串行全量编译全部计算与图形管线、在首帧前多次触发中间队列空闲同步并预分配超过 `130 MiB` 显存缓冲池；默认栈强制施加 `360 ms` 启动画面延迟且在不透明覆盖期仍执行底层整帧布局；图形设备初始化、窗口创建、核心字体加载及非关键平台能力注册严格串行。

本 ADR 固化 `unbound-ui` 框架极速启动性能架构的全部核心契约与实证基线（注：原规划草案编号为 `0092`，因并行演进已占用 `0092`–`0095`，正式顺延归档为 `0096`）。

## 关键架构裁决

1. **物理理论极限测算方法与 CI 热机双态基准（`unbound-gpu` / `scripts/bench_startup.py`）**：
   - **最小化物理下限探针**：在 `crates/unbound-gpu/examples/startup_floor_probe.rs` 提供仅包含「操作系统进程创建 → 原生窗口/无头表面 → Vulkan 物理/逻辑设备与交换链 → 首帧清屏 Present」的零业务空壳探针，用以度量目标运行环境的硬件/驱动物理下限。
   - **双态自动化基准（Cold / Warm P50 & P95）**：通过跨平台脚本 `scripts/bench_startup.py` 在云端热机池分别采集空壳探针与自举展台（`showcase`）在 **Cold Cache**（清空磁盘管线缓存的首次启动观测基线）与 **Warm Cache**（命中磁盘持久化管线缓存的日常双击主追速门禁）下的 P50 / P95 里程碑数据。
   - **云端热机实测基线（引用工单 `#1321` / PR `#1379`，Ubuntu 24.04，Release，`--headless --software` Lavapipe，`n=5, warmup=1`）**：

     | Target | Cache Mode | GPU Ready P50 | Text Ready P50 | First Frame CPU P50 | First Present P50 | First Present P95 | Pipeline Cache Hit |
     | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
     | `probe` | Cold | 31.37 ms | 31.37 ms | 31.39 ms | 32.87 ms | 41.58 ms | 0.0% |
     | `probe` | Warm | 19.21 ms | 19.21 ms | 19.23 ms | 20.79 ms | 29.22 ms | 0.0% |
     | `showcase` | Cold | 50.78 ms | 50.78 ms | 58.62 ms | 1489.00 ms | 1527.67 ms | 0.0% |
     | `showcase` | Warm | 31.31 ms | 31.31 ms | 42.27 ms | 227.87 ms | 238.56 ms | 100.0% |

     实测表明：Warm Cache 下 `showcase` 的 `TextReady` 相对 `GpuReady` 增量仅 `0.002 ms`（完全被并发重叠隐藏），首帧 CPU 仅 `10.96 ms`，软件光栅化下 `FirstPresent` P50 由 `1489.00 ms` 降至 `227.87 ms`（**6.53× 加速**，管线缓存命中率 **100.0%**）。

2. **零侵入 `StartupTrace` 可观测契约（`unbound-app::startup_trace`）**：
   - **受控开关与禁用态零开销**：由环境变量 `UNBOUND_STARTUP_TRACE=1`、`UNBOUND_EXIT_AFTER_FIRST_PRESENT=1` 及 CLI 旗标 `--startup-trace`、`--exit-after-first-present`（CLI 严格覆盖环境变量，遇 `--` 停止解析）控制；未启用时不构造活跃追踪态、不查询操作系统进程时间、不执行堆分配或输出写入。
   - **OS 进程创建零点与单调 8 字段 JSON 契约**：时间零点 `t=0` 锚定操作系统真实进程创建时间（Windows 通过 `GetProcessTimes` + `GetSystemTimeAsFileTime`，Linux 通过 `/proc/self/stat` 第 22 字段与 `/proc/uptime` + `sysconf(_SC_CLK_TCK)` 换算），确保覆盖 OS loader 到 `main` 的真实开销。首帧呈现与交互就绪后以幂等单行 JSON 输出 8 项必选字段：`main_entry_ms`、`window_created_ms`、`gpu_ready_ms`、`text_ready_ms`、`first_frame_cpu_ms`、`first_present_ms`、`interactive_ready_ms`、`pipeline_cache_hit`，所有时间字段严格满足有限非负与单调非递减不变量。
   - **无头与控制面正交兼容**：`StartupTrace` 与 `--headless`（`HeadlessUi` / `HeadlessService` / `HeadlessSmoke`）及 `ControlPlaneGateway` 完全正交共存，支持无头基准采集且不破坏任何控制面 IPC 协议或业务参数透传。

3. **进程级共享字体库、核心 UI 字体直通冷启与精准增量重排（`unbound-text::shared_font_db`）**：
   - **进程级共享（`SharedFontDb`）**：通过 `SharedFontDb::global()` 维护进程级共享 `fontdb::Database` 快照，多个窗口与 `TextEngine::new()` 实例仅做微秒级内存快照克隆，彻底消除重复全盘扫盘与控件层私有重复加载。
   - **核心 UI 字体直通冷启（目标 `< 5 ms`）**：冷启同步路径禁止全盘系统字体枚举，改为按平台已知系统路径直读 3–5 个核心 UI 字体（Windows 覆盖系统可变体/常规 UI 字体、简体中文字体、系统符号字体、等宽与彩色表情字体；Linux 覆盖核心 Sans / CJK / Mono / Emoji 字体）；仅在极端缺失环境下安全回退全盘扫描。
   - **无长锁后台补全与精准增量重排**：首帧呈现后由低优先级后台线程幂等执行全量系统字体枚举（`trigger_background_full_load`），扫描全程不持有读写锁，仅在最终交换快照时短暂持写锁并严格保持既有核心字体的 `fontdb::ID` 不变。`TextEngine::sync_shared_fonts()` 同步代际时仅精准逐出首帧曾触发缺字回退的段落缓存，常规命中核心字体的段落保持 100% 缓存命中、零无意义全量重排。

4. **磁盘 `VkPipelineCache`、Tier 0/1 分层懒编译、合并上传与动态显存池（`unbound-gpu`）**：
   - **磁盘 `VkPipelineCache` 持久化与五元组失效键**：`GpuConfig::pipeline_cache_path` 允许调用方注入缓存路径；未指定时默认落盘至框架中立的 OS 本地缓存目录（`unbound-ui/pipeline_cache.bin`）。磁盘封装头绑定五元组失效键：`vendor_id`、`device_id`、`driver_version`、`pipeline_cache_uuid` 与编译期全部内嵌 SPIR-V 模块的 `spirv_sha256` 聚合指纹，辅以载荷长度与载荷 SHA-256 校验；落盘采用「同目录临时文件 + 刷盘 + 原子重命名」，读取遇魔数/版本/五元组失配、文件截断或比特损坏时静默丢弃并重建空缓存。
   - **Tier 0 / Tier 1 管线分层懒编译**：Tier 0 仅按实际交换链表面格式批量编译首帧必需的最小 2D UI Compute + Graphics 管线集；Tier 1（模糊计算、视频预转换、MTSDF 打包与非首帧混合模式图形管线）延迟至首次使用按需编译，并在首帧呈现后通过 `spawn_tier1_warmup` 触发并发后台空闲预热；首次使用与多路预热之间以线程安全同步原语与共享 `VkPipelineCache` 去重，确保每组管线严格仅编译一次。
   - **首帧上传合并（`StartupUploadBatch`）**：将占位纹理、图集首页与首帧初始字形/图标上传合并至单次命令缓冲提交，消除首帧前多次中间 `queue_wait_idle` 停顿。
   - **轻量起步与安全倍增动态显存池**：帧资源缓冲池从 `> 130 MiB` 缩减至默认 `8 MiB` 持久池与 `64K`（`65,536`）初始图元排序缓冲；运行期超出容量时按 2× 安全倍增扩容，退役旧 `VkBuffer` 经延迟销毁队列在全部 `frames_in_flight` 完成后才回收（销毁渲染器时先 `wait_idle` 清空队列），确保零 Use-After-Free 与零 Vulkan Validation 报错。

5. **启动并发重叠、后置非关键能力与可执行入口分配器（`unbound-platform` / `unbound-app` / `unbound-ui` / `showcase`）**：
   - 窗口事件循环启动前后台预热核心 UI 字体（Windows 同时并行执行 `Gpu::new`），与原生建窗完全重叠；
   - 默认启动契约演进为「零白屏延迟显窗 + 首帧直出真实主壳」，`SplashConfig` 转为显式 opt-in，且不透明 `SplashPhase::Showing` 期间跳过底层 `runtime.frame(0.0)`（详见 ADR-0070）；
   - `AppIcon::framework_default()` 按当前生效深浅主题按需懒解码 PNG；
   - Win32 OLE 拖放注册、Tier 1 管线空闲预热与全量 `fontdb` 后台扫描统一后置至 First Present 之后触发；**Win32 AccessKit UIA（`PlatformA11y::for_win32` / `SubclassingAdapter`）显式豁免此延迟列表，必须在 `ShowWindow` 之前完成轻量子类化挂载**（窗口可见后 `IsWindowVisible(hwnd)` 为真会导致 `WM_GETOBJECT` 拦截永久失效，而显窗前轻量子类化依托惰性激活在无辅助技术接入时几乎零启动开销，详见 ADR-0107）；
   - 在自举展台可执行入口（`apps/showcase/src/main.rs`）声明 `mimalloc` 为 `#[global_allocator]`（仅接管 Rust 堆分配，不劫持 C/C++ CRT，严禁在库 crate 内部强制安装全局分配器）。

## Considered Options

- **保留默认 `360 ms` 强制启动画面**：固定时长动画直接吞噬全部瞬开预算，与逼近硬件理论下限目标根本冲突。
- **首期彻底废弃 `fontdb` 并重写 DirectWrite / fontconfig 原生按需查表**：需深度重构跨平台字体回退与塑形链路，排版回归风险远高于核心字体直通加后台无长锁补全方案。
- **仅持久化 `VkPipelineCache` 而不做 Tier 1 懒编译与显存池动态扩容**：无法消除冷启动阶段非首帧管线的串行编译惩罚，也无法削减首帧前 `> 130 MiB` 显存页表与分配开销。
- **仅以普通日志打点而非 `StartupTrace` 结构化 JSON + 空壳探针**：无法以 OS 进程创建为零点精准归因，也无法在 CI 热机上建立可复现的 Cold/Warm P50/P95 自动化回归门禁。

## Consequences

- `unbound-ui` 框架与自举展台具备可量化、可复现的端到端极速启动基线，热启动首帧呈现耗时在云端热机上显著逼近最小 Vulkan 空壳物理下限，且消除冷启动白屏与空壳闪烁。
- 磁盘管线缓存、Tier 1 并发预热、动态显存池延迟回收、进程级共享字体库增量重排与 `StartupTrace` 均由覆盖 L1/L2/L3 的独立回归测试套件守护，确保驱动升级、缓存截断、高图元峰值与生僻字补全路径长期零回归。
- 全套机制严格保持框架中立与单向隔离，默认缓存路径与接口契约不绑定任何外部业务应用。
