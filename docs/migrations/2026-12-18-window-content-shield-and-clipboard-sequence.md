---
id: 2026-12-18-window-content-shield-and-clipboard-sequence
kind: new-system
crates:
  - unbound-platform
  - unbound-app
  - unbound-ui
adrs:
  - "0146"
  - "0092"
  - "0062"
summary: 新增通用窗口内容护盾体系（DWMWA_CLOAK 隐身显现 Cloak-Before-Reveal、系统事件同步护盾、多缓冲清零 SwapchainFlushOnShield、DWM_CLOAKED_APP 遮挡区分、纯 CPU Iconic 占位缩略图、MinimizeAfterCleanPresent 与多窗统一门控），并在 unbound-ui 门面层完整透出全部护盾接口与 SystemClipboard::sequence_number() 查询。
verification:
  - cargo fmt --all -- --check
  - just gate-check
  - cargo clippy --no-deps -p unbound-platform -p unbound-app -p unbound-ui -p showcase --all-targets -- -D warnings
  - cargo nextest run -p unbound-platform -p unbound-ui
  - cargo nextest run -p unbound-app --lib --test integration_a
---

## 变更摘要

- **`unbound-platform` — Win32 DWM Cloak、遮挡位掩码区分与纯 CPU Iconic 占位缩略图原语（#2193）**：
  - 新增 `unbound_platform::content_shield` 模块，导出 `WindowContentShieldPolicy`（默认全 `false`）、`ContentShieldTrigger`、`ContentShieldSyncDecision`、`DwmCloakState`、`WIN32_DWM_CLOAKED_APP` / `WIN32_DWM_CLOAKED_SHELL` / `WIN32_DWM_CLOAKED_INHERITED`、`is_dwm_cloak_occluding_target`、`IconicPlaceholderSpec`、`IconicPlaceholderEmblem`（`None` / `ShieldOutline` / `PadlockOutline`）、`IconicPlaceholderBitmap`、`IconicPlaceholderCache`、`WindowContentShieldControl` 与 DWM/Iconic 辅助函数；非 Windows 平台安全降级为空操作。
  - 升级 `overlay_host` 遮挡检测（`probe_hwnd_occluded` / `OcclusionMonitor::evaluate_occlusion_with_cloak_bits`），显式区分自设 `DWM_CLOAKED_APP` 与外部 `DWM_CLOAKED_SHELL` / `DWM_CLOAKED_INHERITED`，杜绝自设 Cloak 误触发渲染挂起死锁。
  - `PlatformEvent` 新增 `MinimizeRequested`（配合 `intercept_nc_minimize_button` 收口无边框 `HTMINBUTTON`）；`WndProc` 在 `WM_SIZE(SIZE_MINIMIZED)`、`WM_WTSSESSION_CHANGE(WTS_SESSION_LOCK)`、`WM_POWERBROADCAST(PBT_APMSUSPEND)` 回调内对启用策略窗口同步 Cloak 并失效 Iconic 位图，处理 `WM_DWMSENDICONICTHUMBNAIL` 与 `WM_DWMSENDICONICLIVEPREVIEWBITMAP`。
- **`unbound-app` — `Cloak-Before-Reveal`、多缓冲清零与全窗口统一护盾门控（#2194）**：
  - 新增 `WindowContentShieldState`、`SwapchainFlushMode`、`ShieldRevealFallbackOutcome`、`DeferredHideTarget`、`PendingShieldLiveSync` 及 `DEFAULT_SHIELD_REVEAL_TIMEOUT_MS`（`160ms`）、`DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS`（`80ms`）。
  - 扩展 `DeferredRevealState`（护盾态禁用 `fallback_reveal` 直接放行旧帧，异常或超时先提交纯主题色清屏帧再解除 Cloak）与 `DeferredHideState`（对称支持 `MinimizeAfterCleanPresent`）。
  - `WindowCommand` 新增 8 个内容护盾变体（`MinimizeAfterCleanPresent`、`HideAfterImmediateCloak`、`HideTargetAfterImmediateCloak`、`SetContentShieldPolicy`、`SetContentShieldActive`、`SetContentShieldIconicSpec`、`SetTargetContentShieldPolicy`、`SetTargetContentShieldActive`），`AppContext` 与 `MultiWindowCoordinator` 补齐同名便捷方法；单窗与多窗（主窗、副窗、浮窗、`WindowRole::Ghost` 幽灵窗）统一收口至护盾显现/瞬隐门控。
- **`unbound-ui` — 门面层全量透出与剪贴板序列号查询（#2195）**：
  - 在 `unbound_ui` 根模块重导出全部 `unbound-platform` / `unbound-app` 内容护盾公开类型、常量、函数、`WindowCommand`、`WindowId`、`MultiWindowCoordinator` 以及 `SystemClipboard`（含 `SystemClipboard::sequence_number()`）、`ClipboardProvider`、`ClipboardError`、`MemoryClipboard`。
  - 门面 `AppContext` 新增 `hide_window_after_present`、`minimize_window_after_present`、`hide_window_after_immediate_cloak`、`set_content_shield_policy`、`set_content_shield_active`、`set_content_shield_iconic_spec`、`hide_target_window_after_immediate_cloak`、`set_target_content_shield_policy`、`set_target_content_shield_active` 与 `clipboard_sequence_number()`。

## 迁移步骤

1. **默认 100% 向后兼容，普通未护盾应用零改动**：`WindowContentShieldPolicy::default()` 全部开关为 `false`，未启用护盾的窗口不触发 `DWMWA_CLOAK` 也不接管 Iconic 缩略图，零额外帧延迟。
2. **需要接入零旧帧闪现内容护盾的下游桌面应用**：
   - 在窗口初始化或状态切换时，通过 `ctx.set_content_shield_policy(WindowContentShieldPolicy { ... })` 声明系统事件自动同步护盾策略（最小化 / 锁屏 / 休眠 / 拦截非客户区最小化按钮 / 触发时自动开启 Iconic 占位）；
   - 进入或退出受保护视图时，调用 `ctx.set_content_shield_active(active, Some(IconicPlaceholderSpec::new(bg, fg, emblem)))`，框架自动处理 `Cloak-Before-Reveal`、多缓冲清零（`SwapchainFlushOnShield`）与 Iconic 缩略图切换/恢复；
   - 需要净帧最小化时调用 `ctx.minimize_window_after_present()`；需要零延迟瞬隐时调用 `ctx.hide_window_after_immediate_cloak()`（或多窗目标版 `hide_target_window_after_immediate_cloak`）；
   - 如需轻量检测系统剪贴板变更，可直接调用 `unbound_ui::SystemClipboard::sequence_number()` 或 `ctx.clipboard_sequence_number()`。
3. **直接穷举匹配 `PlatformEvent` 或 `WindowCommand` 的底层宿主（仅限扩展层）**：需为 `PlatformEvent::MinimizeRequested` 及上述 8 个 `WindowCommand` 新变体补齐分支处理。
