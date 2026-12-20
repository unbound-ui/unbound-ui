# 通用窗口内容护盾、Cloak-Before-Reveal 与 Iconic 占位缩略图（承接 ADR-0092 / ADR-0062）

- **Status**: accepted

既有净帧隐藏机制（ADR-0092）仅覆盖应用主动触发的隐藏路径。在桌面应用承载敏感或受保护视图内容时，窗口在六类原生生命周期场景中仍会出现历史交换链画面或桌面合成器缓存帧短暂闪现的问题：

1. **系统级不可拦截最小化**：快捷键最小化、任务栏点击等路径到达事件队列时窗口已呈 `0x0` 最小化态，无法在隐藏前补绘净帧；应用内最小化也缺少对称的净帧最小化命令与非客户区最小化按钮（`HTMINBUTTON`）受控收口；
2. **系统锁屏与电源休眠**：`WTS_SESSION_LOCK` 与 `PBT_APMSUSPEND` 会立即触发窗口遮挡或进程冻结，交换链中 `2–3` 个历史缓冲在解锁或唤醒瞬间直接回显，且会话事件仅记录活跃而未立即唤醒渲染或绕过挂起门控；
3. **后台/遮挡态视图切换**：窗口处于后台或完全被遮挡期间收到内容切换指令时，渲染循环处于挂起态跳过绘制，交换链仍残留旧内容，切回前台时闪现；
4. **瞬隐路径缺口**：要求零延迟立即隐藏的场景若跳过净帧隐藏直接隐藏窗口，下次恢复时旧帧仍暴露；
5. **多窗与兜底路径绕过**：副窗口、浮窗与 `WindowRole::Ghost` 幽灵窗及部分外部唤醒路径绕过延迟显现门控，且 `DeferredRevealState` 在异常兜底时会直接放行未重绘脏帧；
6. **任务栏与 `Alt+Tab` 缩略图泄露**：缺少 DWM 隐身属性与自定义 Iconic 占位缩略图原语，无法在保持有效客户区尺寸的前提下不可见地完成首帧呈像，也无法在护盾态替换系统实时缩略图。

## 关键架构裁决

1. **`unbound-platform` 通用内容护盾原语与系统事件同步 Cloak**：
   - 新增严格业务中立、纯内存零磁盘 I/O 的内容护盾控制模块 `unbound_platform::content_shield`，提供 `WindowContentShieldPolicy`（默认全部为 `false`，零侵入）、`ContentShieldTrigger`、`ContentShieldSyncDecision`、`WindowContentShieldControl` 与 `evaluate_content_shield_trigger`。
   - 封装 Win32 `DWMWA_CLOAK`（`set_window_dwm_cloaked` / `query_window_dwm_cloak_state`）与 Iconic 位图属性（`DWMWA_FORCE_ICONIC_REPRESENTATION` / `DWMWA_HAS_ICONIC_BITMAP` / `DwmInvalidateIconicBitmaps`），非 Windows 平台安全降级为无副作用空操作。
   - 在 Windows `WndProc` 中，对显式启用自动护盾策略的窗口于 `WM_SIZE(SIZE_MINIMIZED)`、`WM_WTSSESSION_CHANGE(WTS_SESSION_LOCK)`、`WM_POWERBROADCAST(PBT_APMSUSPEND)` 回调内同步施加 `DWMWA_CLOAK = TRUE`、置位 `needs_clean_present_before_uncloak = true`，并按策略启用且失效 Iconic 位图；对开启 `intercept_nc_minimize_button` 的无边框窗口，将 `WM_NCLBUTTONUP(HTMINBUTTON)` 收口为 `PlatformEvent::MinimizeRequested`。

2. **`DWM_CLOAKED_APP` 与外部遮挡位掩码区分（防自设 Cloak 渲染挂起死锁）**：
   - `DwmCloakState` 与 `is_dwm_cloak_occluding_target` 显式区分 `WIN32_DWM_CLOAKED_APP`（应用自设隐身）与 `WIN32_DWM_CLOAKED_SHELL` / `WIN32_DWM_CLOAKED_INHERITED`（虚拟桌面等外部系统隐身）。
   - `probe_hwnd_occluded` 与 `OcclusionMonitor::evaluate_occlusion_with_cloak_bits` 仅将外部 Cloak 视作遮挡，自设 `DWM_CLOAKED_APP` 不触发渲染挂起，从根源消除“等待首帧净帧才能解除 Cloak，但因被判遮挡永不渲染”的死锁。

3. **轻量纯 CPU Iconic 占位缩略图契约（遵循 ADR-0062 零磁盘 I/O）**：
   - 新增 `IconicPlaceholderSpec`、`IconicPlaceholderEmblem`（`None` / `ShieldOutline` / `PadlockOutline`）、`IconicPlaceholderBitmap` 与有界内存缓存 `IconicPlaceholderCache`（上限 `MAX_ICONIC_CACHE_ENTRIES`）。
   - 处理 `WM_DWMSENDICONICTHUMBNAIL`（按 Win32 `HIWORD=max_width / LOWORD=max_height` 解码并限幅）与 `WM_DWMSENDICONICLIVEPREVIEWBITMAP`，由纯 CPU 抗锯齿 BGRA 绘制管线生成顶向下 32-bit DIB 位图提交 DWM 后立即 `DeleteObject` 释放 GDI 句柄，严禁同步磁盘 I/O。
   - 仅在护盾激活态或待净帧/隐身过渡期开启并维持 `DWMWA_FORCE_ICONIC_REPRESENTATION`，解除护盾时严格遵守三条硬不变量：
     1. **待净帧/隐身过渡期延迟撤除**：当窗口仍处于 `needs_clean_present_before_uncloak`、`is_dwm_cloaked` 或 `requires_cloak_before_reveal` 过渡期时，停用护盾仅更新 `active = false`，不得提前关闭 Iconic 占位，必须延迟至干净帧呈像（或极端清屏兜底帧呈像）并解除 Cloak 时由单窗与多窗显现收口路径自动关闭；
     2. **不可见/遮挡/挂起态失活自动补挂净帧门控**：当护盾从激活态（或已启用 Iconic 占位态）切换为停用态且窗口处于不可见、最小化、遮挡或渲染挂起态时，自动同步施加 `DWMWA_CLOAK = TRUE` 与 `needs_clean_present_before_uncloak = true`（非最小化遮挡路径武装 `SwapchainFlushOnShield` 多缓冲清零，最小化/隐藏路径武装单帧净帧门控）并保持 Iconic 占位（必要时触发 `DwmInvalidateIconicBitmaps`），直至窗口恢复完成干净帧呈像并解除 Cloak 后再自动撤除；
     3. **前台正常可见失活与普通窗口零介入**：当窗口前台正常可见、未最小化、未遮挡、未 Cloak 且无待净帧门控时，停用护盾立即关闭 Iconic 占位并请求重绘以恢复系统原生实时缩略图；未启用护盾的普通窗口保持零 Cloak、零 Iconic 接管与零额外延迟。

4. **`Cloak-Before-Reveal`、多缓冲清零（`SwapchainFlushOnShield`）与纯色清屏兜底**：
   - `unbound-app` 新增 `WindowContentShieldState`、`SwapchainFlushMode`、`ShieldRevealFallbackOutcome` 及 `DEFAULT_SHIELD_REVEAL_TIMEOUT_MS`（`160ms`）、`DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS`（`80ms`），并扩展 `DeferredRevealState` 与 `DeferredHideState`（`DeferredHideTarget::{Hide, Minimize}`）。
   - **Cloak-Before-Reveal**：护盾激活窗口恢复显示时，先保持 `DWMWA_CLOAK = TRUE` 与 `WS_VISIBLE`（确保有效客户区尺寸与正常渲染驱动），绕过 `pacer.is_suspended()` 高优先级重绘通道完成干净帧 `present` 后再解除 Cloak。
   - **SwapchainFlushOnShield**：针对未经历最小化的锁屏、休眠或后台内容切换恢复路径，强制标记交换链重建或连续完成 `Surface::image_count()`（双缓冲/三缓冲全槽位）净帧 `present` 后才允许解除 Cloak，物理消除历史缓冲残帧回显。
   - **零脏帧回退与纯色清屏兜底**：护盾激活态严禁 `DeferredRevealState::fallback_reveal` 放行未重绘旧帧；当遇 `DeviceLost`、零尺寸异常或超过兜底时限时，先经 `try_present_solid_clear_color_frame` 向交换链提交纯主题色 `ClearColor` 清屏帧覆写缓冲，再解除 Cloak 显现，兼顾零泄帧与防永久隐身卡死。

5. **全窗口统一门控与 `unbound-ui` 门面透出**：
   - 新增 `WindowCommand::MinimizeAfterCleanPresent`、`HideAfterImmediateCloak`、`HideTargetAfterImmediateCloak`、`SetContentShieldPolicy`、`SetContentShieldActive`、`SetContentShieldIconicSpec`、`SetTargetContentShieldPolicy`、`SetTargetContentShieldActive` 及 `AppContext` / `MultiWindowCoordinator` 对应便捷接口。
   - 单窗运行器与多窗协调器（主窗、副窗 `set_target_window_visible` / `activate_target_window`、浮窗与 `WindowRole::Ghost` 幽灵窗）统一接入同一套护盾门控，废除护盾态直接显窗捷径；未启用护盾的普通窗口保持零 Cloak、零 Iconic 接管与零额外帧延迟。
   - `unbound-ui` 门面层完整透出全部护盾类型、常量、命令、`AppContext` 便捷方法、`MultiWindowCoordinator` 及 `SystemClipboard::sequence_number()`（同步提供 `AppContext::clipboard_sequence_number()` 只读查询）。

## Considered Options

- **仅扩展 `HideAfterCleanPresent` / `MinimizeAfterCleanPresent`，不引入 `DWMWA_CLOAK`**：系统级不可拦截最小化到达 `WM_SIZE` 时窗口已为 `0x0`，锁屏/休眠时操作系统亦不给予渲染时间窗口，无法仅靠隐藏前呈像根治旧帧闪现。
- **非最小化恢复仅抢占渲染单帧而不重建/满冲刷交换链**：`MAILBOX` 等模式使用多缓冲，单帧冲刷无法物理保证所有历史交换链槽位清零。
- **对所有窗口全天候启用 `DWMWA_FORCE_ICONIC_REPRESENTATION`**：会破坏普通未护盾窗口的原生任务栏与 `Alt+Tab` 实时缩略图体验。
- **瞬隐场景强制等待净帧隐藏完成后再隐藏**：会引入可感知的视觉滞留，不如先同步 `DWMWA_CLOAK = TRUE` 实现零延迟瞬隐并标记下次显现前强制净帧呈像。

## Consequences

- 上层桌面应用可通过声明式 `WindowContentShieldPolicy`、护盾命令与纯 CPU `IconicPlaceholderSpec` 实现端到端零旧帧闪现保护，且无需接触底层 Win32 DWM/GDI 细节或引入磁盘 I/O。
- 普通未启用内容护盾的窗口 100% 保持既有行为、零额外延迟与原生缩略图体验。
- 单窗与多窗（主窗/副窗/幽灵窗）及剪贴板序列号查询全部在 `unbound-ui` 门面层统一可用，且核心状态机与位图管线具备全离线无头单测与契约测试覆盖。
- 关联架构基线：承接 ADR-0092（净帧隐藏机制）与 ADR-0062（状态持久化零磁盘 I/O 红线）；与 `ADR-0156`（Win32 DirectComposition 后端）保持正交：DComp Visual Opacity 与 `DWMWA_CLOAK` 相互独立，不干扰 `DWM_CLOAKED_APP` 与外部遮挡区分，也不阻塞 Cloak-Before-Reveal 净帧呈现。
