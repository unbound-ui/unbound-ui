# ADR 0136：双预算动态帧率节拍、低延迟主动交互调度与透明设置页

- **Status**: accepted
- **关联议题**：#1945（初始 Spec）、#1946–#1949（初始实现）；#2047（无上限主动交互与消除 60fps 隐式锁帧修订 Spec）、#2048（`Auto` 优先 `MAILBOX` 与 Windows 窗口化回退及三缓冲）、#2049（默认 `Unlimited`、8000 FPS 遥测 clamp 与全输入分类）、#2050（悬停非空脏标自动升级与多窗单 `FramePacer` 事实源）、#2051（`unbound-settings` 默认无上限预设、ADR-0136、术语表与迁移账本）
- **演进关系**：承接并扩展 `ADR-0030`（可见性驱动节流与呈现配置）、`ADR-0103`（性能监测遥测与呈现耗时口径）与 `ADR-0107`（Tier 2 装饰动画保活与 0-FPS 休眠）。

## Context

在桌面高回报率外设（1000 Hz+ 鼠标）与多显示器异构刷新率（如 60 Hz 副屏与 144/240 Hz 主屏并存）场景下，既有渲染与事件调度链路存在四重叠加缺陷：

1. **非阻塞呈现回退与缺乏同步策略分级**：驱动未暴露 `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT` 时，交换链无条件回退至非阻塞 `VK_PRESENT_MODE_MAILBOX_KHR` 且显式关闭 `VK_KHR_present_wait`，无法按场景区分无撕裂自动步调、严格硬件 VSync 与极致低延迟允许撕裂。
2. **输入事件无条件击穿节拍器与空白悬停过绘制**：输入派发层对所有指针移动无条件调用 `pacer.request_immediate(now)` 与 `window.request_redraw()`；`AppRuntime::pointer_move()` 在命中目标、悬停态、光标样式与悬停光效均未变化时仍无条件标脏 `DirtyFlags::PAINT`，导致鼠标在空白区域空晃即可将呈现帧率推高至 500–1000+ FPS。
3. **跨平台事件循环门控缺口与忙等短路**：Win32 主循环缺少 `pacer.should_render(now)` 门控，尾部 `if any_redraw { continue; }` 直接绕过休眠造成忙等；Wayland / X11 允许重绘标记或离散应用唤醒独立绕过节拍器；`runtime.frame(dt)` 返回 `SceneDiff::Identical` 时仍继续执行无效交换链提交。
4. **每窗口多屏刷新率探测失真与设置透明度缺失**：窗口默认硬编码 `120 Hz`，Win32 仅查主屏 `GetDeviceCaps(VREFRESH)`，X11 硬编码 `60 Hz`，建窗与切屏时不向窗口专属 `FramePacer` 同步刷新率；同时框架缺少面向应用与用户的统一运行期配置、实时遥测与原生设置界面。

## Decision

### 1. 呈现同步策略与零重建切换（`unbound-gpu`）

引入三档 `PresentSyncMode` 枚举并收口至 `PresentConfig` 构造与交换链重建判定：

| 策略 | 首选与回退呈现模式 | `VK_KHR_present_wait` | 典型语义 |
| :--- | :--- | :--- | :--- |
| **`Auto`（默认）** | 全平台优先 `Mailbox`；不支持时 Windows 窗口化（非独占全屏）回退 `Immediate → FifoLatestReady → Fifo`，Linux Wayland / X11 与独占全屏跳过 `Immediate` 回退 `FifoLatestReady → Fifo` | 否 | 无撕裂、非阻塞 `vkAcquireNextImageKHR`；常规与交互预算切换**零 Swapchain 重建**，上限由 CPU `FramePacer` 守住 |
| **`StrictVSync`** | 强制 `VK_PRESENT_MODE_FIFO_KHR` | 支持时启用 | 硬件垂直同步强制钳制有效帧率 `<= display_refresh_hz`，并在设置页透明提示 |
| **`LowLatencyTearing`** | `Immediate → Mailbox → Fifo` | 否 | 面向极致低延迟场景显式开启允许撕裂呈现 |

- **真三缓冲与能力钳制保障**：当交换链实际选用 `VK_PRESENT_MODE_MAILBOX_KHR` 时，图像数强制按 `(capabilities.min_image_count + 1).max(3)` 计算，并在 `capabilities.max_image_count > 0` 时钳制不超过 `max_image_count`，确保至少 1 张扫描 + 1 张等待替换槽 + 1 张渲染中。
- 仅当 `PresentSyncMode` 本身发生变化时，于下一帧触发干净的 Swapchain 重建；同模式下的帧率预算切换严格零重建。

### 2. 双预算动态帧率节拍器、3 级优先级矩阵与防丢尾帧（`unbound-platform`）

直接演进公共配置与遥测类型（不保留废弃兼容包装壳）：

- **双预算配置模型（`FramePacingConfig`）**：
  - **常规与动画上限（`base_cap: FrameRateCap`）**：`MatchDisplay`（默认，自动对齐窗口当前所在屏幕刷新率）、`Fixed(u32)`、`Unlimited`。
  - **主动交互预算（`low_latency_interaction: bool` + `interactive_cap: InteractiveFrameRateCap`）**：默认开启、默认 **`InteractiveFrameRateCap::Unlimited`**（保留 `FollowInputWithCap(u32)` 与 `MatchDisplay` 供核显/笔记本节能用户自选）、短尾衰减 `interactive_tail_ms = 150 ms`。平台层自动将 `MouseInput`、`MouseWheel`、拖拽/指针捕获期间 `CursorMoved`、`PointerRaw`、含长按重复的 `KeyInput`（`repeat == true`）、`Ime` 与 `FileHover` / `FileDrop` 纳入 `note_interaction(now)`；无按键悬停 `CursorMoved` 在平台层维持仅 `note_activity(now)`，于 `unbound-app` 分发 `runtime.pointer_move()` 后**仅当本帧产生非空脏标（命中目标、悬停态、光标或悬停光效变化）**时自动升级触发交互加速，空白区空晃零标脏则不重绘、不加速。`AppContext::notify_interactive()` 保留公开 API，降级为无 OS 输入事件驱动的合成惯性帧（如松手阻尼滑行首段）或特殊异步驱动的低频逃生口。
- **严格 3 级框架调度优先级矩阵**：
  1. **Level 1（最高）可见性挂起（ADR-0030）**：不可见、最小化或完全遮挡且启用挂起 → `Suspended`（`0 FPS`）。
  2. **Level 2 失焦空闲降帧**：`!focused && idle_grace_elapsed && unfocused_idle_fps.is_some()` → 锁定至 `unfocused_idle_fps`（覆盖常规与交互预算）。
  3. **Level 3 活跃态有效上限**：先按 `base_cap` 解析 `base_hz`；交互窗口活跃且启用低延迟交互时再与 `interactive_cap` 取 **`max(base_hz, interactive_hz)`**（不变量：交互加速永不低于常规上限）；若 `present_sync_mode == StrictVSync`，最终上限再与 `display_refresh_hz` 取 `min`。
- **尾帧必达、跨帧输入合并、自适应自旋与相位重置**：
  - 新增显式 `pending_frame: bool`（由 `note_dirty` / `note_interaction` / `request_frame` 置 `true`，`on_present` 置 `false`），`next_deadline(now)` 活跃条件扩展为 `animating || pending_frame`，彻底杜绝节流合并丢失尾帧；静止且无 `pending_frame` 时维持 0-FPS 休眠（ADR-0107），休眠唤醒且距上次呈现已满有效间隔时首帧零延迟出帧。
  - 高分辨率定时器可用时自适应自旋提前量取 `min(400 µs, interval / 10)`（不可用回退 `1200 µs`；`interval <= 2 ms` 或 `Unlimited` 禁用自旋）。
  - 有效帧间隔跳变时 `on_present` 平滑重置相位基准（`last_present = Some(now)`），避免跨模式累加旧相位。
- **只读遥测快照（`FramePacingTelemetry`）**：暴露探测刷新率、当前生效上限、节流状态、请求与实际呈现模式、交互加速激活态及基于真实呈现间隔 EMA 平滑的实测呈现 FPS；`FramePacer::on_present` 瞬时 FPS 遥测 clamp 放宽至 **`8000.0`**，覆盖 1000–8000 Hz 高回报率外设与显示器刷新率叠加而无截断失真。

### 3. 每窗口多屏实时刷新率探测与全平台事件循环权威收口（`unbound-platform` / `unbound-app`）

- **跨平台每屏刷新率探测**：Win32 升级为 `MonitorFromWindow` + `GetMonitorInfoW(MONITORINFOEXW)` + `EnumDisplaySettingsW(ENUM_CURRENT_SETTINGS)`（兜底 `GetDeviceCaps(VREFRESH)` → `60.0 Hz`）；Wayland 按窗口所在 `wl_output` 读取；X11 通过 RandR CRTC/Mode 查询窗口所在输出刷新率；全部平台统一钳制至合法区间 `24.0..=1000.0 Hz`，防范虚拟/远程驱动异常返回 `0` 或 `1 Hz`。
- **事件循环统一门控**：Win32 / Wayland / X11 主循环统一在渲染前受 `FramePacer::should_render(now)` 硬门控，移除 Win32 尾部无条件重绘忙等短路；多窗口全局休眠时长取所有非挂起窗口 `pacer.next_wake(now)` 与 `app.next_wake()` 的最小值，唤醒后逐窗独立评估。
- **运行时收口与控制面**：
  - `AppRuntime::pointer_move()` 仅在命中目标、悬停态、光标样式或悬停光效实际变化时标脏 `DirtyFlags::PAINT`。
  - `WindowedRunner` 与 `MultiWindowCoordinator` 在建窗完成、`MonitorChanged` 与 `DisplayTopologyChanged` 时自动查询并同步该窗刷新率至专属 `FramePacer`。
  - 离散定时唤醒 `app_wake_due` 仅推进状态并标脏，绝不绕过 `should_render` 直接触发 GPU 呈现；`runtime.frame(dt)` 返回 `SceneDiff::Identical` 且无强制重绘/Swapchain 重建标记时短路跳过 `acquire → render → present`。
  - **多窗口单 `FramePacer` 事实源**：`MultiWindowCoordinator` 彻底移除窗口上下文侧重复持有的 `FramePacer` 实例，仅在建窗前暂存轻量 `FramePacingConfig`（及必要初始可见/焦点值），建窗后所有调度门控、交互标记与遥测读取均统一直连平台侧每窗 `state.pacer`，消除双状态机同步与 `last_interaction` 漂移；`AppContext::set_frame_pacing_config` 保持单窗作用域。
  - `AppConfig`、`AppContext::set_frame_pacing_config`、`AppContext::notify_interactive`（低频逃生口）与 `AppContext::frame_pacing_telemetry` 构成框架唯一公开控制与观测入口。

### 4. `unbound-settings` 原生透明设置卡片（`crates/unbound-settings`）

- 在 `DisplaySettings` 下原生承载 `frame_pacing: FramePacingConfig`（含边界清洗与缺省兼容序列化）、`SettingsEvent::FramePacingChanged`、`apply_settings_to_context` 热同步、五语种 i18n 词条与多语种全局搜索索引。
- 严格遵循 Win11 设置界面设计规范：使用标准 `SettingsExpander` + 显式单色 `SettingsIconSlot::fluent(FluentIcon::Pulse)`，透明展示当前显示器探测刷新率、生效上限、实际呈现模式、实测呈现 FPS 与交互加速状态；提供常规/动画帧率上限、主动交互低延迟开关与频率上限（默认 `Unlimited` 且置预设首位，保留 `120 / 240 / 360 / MatchDisplay` 档位；`MAX_FRAME_PACING_FPS_CAP` 维持 `1000`；旧版配置中显式保存的 `FollowInputWithCap(240)` 向后兼容反序列化不被静默覆写，缺省字段默认落 `Unlimited`）、呈现同步模式与后台失焦降帧策略控件，并在 `StrictVSync` 下以 `AlertDesc(Severity::Info)` 透明告知有效帧率受当前显示器刷新率硬件钳制。

## Rejected Alternatives

1. **单预算强制锁定显示器刷新率**：无法在 60 Hz 等常规刷新率显示器上为主动拖拽与画布交互提供低延迟高刷最新帧覆写体验。
2. **所有指针移动（含空白区悬停）均触发交互加速**：高回报率鼠标在空白区域空晃会持续冲至 240 Hz 并叠加无谓功耗。
3. **默认强制 `FIFO` 并在交互起手时动态重建 Swapchain 切换 `Mailbox`**：拖拽首帧触发 Swapchain 重建会引入 10–30 ms 明显卡顿。
4. **仅在运行器入口早退而保留 Win32 尾部 `any_redraw` 忙等短路**：重绘标记绕过休眠会导致主线程单核 100% 忙等。
5. **保留单屏 `GetDeviceCaps(VREFRESH)` 探测与裸 `active_fps: u32` 兼容壳**：多屏异构刷新率拖窗即失准，且裸整型容易静默覆盖「对齐显示器刷新率」意图。

## Consequences

- **正面收益**：
  - 常规渲染与动画默认自动对齐所在显示器刷新率，跨屏拖动实时跟进；空白悬停零重绘、静止维持 0-FPS 休眠，显著降低高回报率外设与多屏场景下的 CPU/GPU 无效功耗。
  - 主动拖拽、滚动与缩放操作通过双预算短尾窗口与跨帧输入合并兼顾跟手度与稳定功耗，且默认 `Auto` 模式下常规/交互切换零 Swapchain 重建。
  - 应用与用户通过统一 `AppContext` API 与 `unbound-settings` 透明设置卡片获得可观测、可热切换的帧率与呈现同步控制体验。
- **权衡与后续**：
  - 本架构聚焦框架当前支持的 Win32 / Wayland / X11 三端后端，暂不引入 macOS 原生窗口后端；外部应用仅需通过 `AppContext` 与 `unbound-settings` 接入持久化与运行期叠加策略即可无损复用全部能力。

## 修订记录（2026-12-17，Spec #2047）

针对 60 Hz 显示器搭配高回报率外设在默认设置下拖拽画布与分隔条被隐式锁定在 60fps / 240fps 的实测问题，原地修订以下四项决策：

1. **呈现模式解析链与三缓冲（#2048）**：`PresentSyncMode::Auto` 将 `VK_PRESENT_MODE_MAILBOX_KHR` 提升至全平台第一顺位并强制 `(min_image_count + 1).max(3)` 三缓冲（受 `max_image_count` 钳制）；不支持 `MAILBOX_KHR` 时仅 Windows 窗口化（非独占全屏）回退经 DWM 合成无撕裂的 `IMMEDIATE_KHR`，Linux Wayland / X11 与独占全屏严格跳过 `IMMEDIATE_KHR` 回退 `FIFO_LATEST_READY_EXT → FIFO_KHR`。
2. **默认 `Unlimited` 与 8000 FPS 遥测（#2049 / #2051）**：`InteractiveFrameRateCap::default()`、`FramePacingConfig::default()` 与 `unbound-settings` 默认值统一升级为 `Unlimited` 并置预设首位，保留有界档位与旧版显式 `240` 配置向后兼容；`FramePacer::on_present` 瞬时 FPS 遥测 clamp 从 `2000.0` 放宽至 `8000.0`。
3. **框架层自动输入分类与有效悬停升级（#2049 / #2050）**：平台层自动纳入长按重复 `KeyInput(repeat == true)` 与 `FileHover` / `FileDrop`；运行时在 `pointer_move()` 分发产生非空脏标时自动升级调用 `note_interaction(now)`，空白区空晃零标脏保持零重绘零加速；`AppContext::notify_interactive()` 明确降级为合成惯性/异步帧低频逃生口。
4. **多窗口单 `FramePacer` 事实源（#2050）**：移除 `MultiWindowCoordinator` 窗口上下文侧重复持有的 `FramePacer`，统一直连平台侧每窗 `state.pacer`，消除门控与遥测状态分裂。
