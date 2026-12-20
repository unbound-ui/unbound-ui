---
id: 2026-12-20-window-focus-backdrop-and-remove-lock-mica
kind: breaking-api
crates:
  - unbound-backdrop
  - unbound-platform
  - unbound-app
  - unbound-ui
adrs:
  - "0014"
  - "0112"
summary: 移除 lock_mica 失焦锁定机制并恢复 WM_NCACTIVATE 真实透传；新增顶层窗口激活态（window_active / PlatformEvent::ActiveChanged）驱动双路径失焦退化。
verification:
  - cargo nextest run -p unbound-backdrop --lib --tests
  - cargo nextest run -p unbound-platform --lib
  - cargo nextest run -p unbound-app --lib --tests
  - cargo nextest run -p unbound-ui --lib
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`unbound-platform`（`#2494` / `#2495`）**：
  - 移除 `FrameHitMetrics::lock_mica_active`、`FrameHitMetrics::set_lock_mica_active` 与 `win32::is_mica_active_locked`（零兼容层）。
  - `WM_NCACTIVATE`（直连 `WndProc` 与 `win32_frame` 子类路径）保留 `IsIconic(hwnd)` 早退与临时摘除 `WS_CAPTION` + `LPARAM(-1)`，取消对 `wparam` 的 `WPARAM(1)` 篡改，恒透传真实 `wparam`。
  - **破坏性枚举变更**：`PlatformEvent` 新增穷举变体 `ActiveChanged(bool)`。Win32 仅由 `WM_ACTIVATE`（`!= WA_INACTIVE`）驱动，`WM_KILLFOCUS` 在 `child_focus_yielded == true` 时不会误触发顶层失活；Wayland 与 X11 同步发射 `ActiveChanged`。
- **`unbound-backdrop`（`#2495`）**：
  - **结构体字段新增**：`BackdropInputs` 新增 `pub window_active: bool`（`Default` 为 `true`）。
  - `BackdropPlan::derive` 在 `!inputs.window_active` 时：
    - `BackdropSource::SelfDrawn`：置 `self_drawn_opacity = 0.0`、`root_background_transparent = false`、`clear_alpha = 1.0`（零交换链重建、零 CPU 模糊重算）；
    - `BackdropSource::Native` + `MaterialChannel::AccentPolicy`（`AcrylicTint`）：保留系统通道不变（零闪烁），置 `clear_alpha = 1.0`；
    - 原生 DWM 通道（`Mica` / `Tabbed` / `Acrylic`）：不强写 `clear_alpha`，交由 Win11 DWM 原生响应 `WM_NCACTIVATE(0)`。
- **`unbound-app`（`#2494` / `#2495`）**：
  - **破坏性签名变更**：
    - 移除 `AppearanceDiff::lock_mica` 与 `WindowAppearance::applied_lock_mica`；
    - `backdrop_channel_request` 返回值从 `(BackdropChannel, bool)` 收敛为 `BackdropChannel`；
    - 移除 `apply_appearance_diff_to_platform` 与 `apply_appearance_diff_to_window` 中不再使用的 `metrics: Option<&FrameHitMetrics>` 参数。
  - **新增公开 API**：`AppContext::window_active: bool`（默认 `true`）、`AppRuntime::window_active(&self) -> bool`、`AppRuntime::set_window_active(&mut self, active: bool) -> DirtyFlags`、`WindowAppearance::set_window_active` / `window_active`、`WindowBackdropController::set_window_active` / `window_active`。
  - `window_runner` 与 `multi_window`（对 `no_activate` 浮窗强制 `false`）处理 `PlatformEvent::ActiveChanged` 并触发重绘。
- **`unbound-ui`（`#2495`）**：
  - `AppContext` 新增 `window_active: bool`（默认 `true`）与 `is_active(&self) -> bool`；Facade 事件循环处理 `PlatformEvent::ActiveChanged`。
  - `resolve_facade_backdrop_clear_alpha` / `resolve_facade_backdrop_clear_alpha_for_build` 透传 `window_active` 至 `BackdropInputs`。

## 宿主应用迁移指南

1. 在匹配 `PlatformEvent` 的 `match` 分支中新增 `PlatformEvent::ActiveChanged(active)`，仅更新顶层窗口激活态（不要与键盘焦点 `Focused` 混用，也不要在收到时清空输入法/编辑器焦点）。
2. 移除对 `FrameHitMetrics::lock_mica_active` / `set_lock_mica_active`、`AppearanceDiff::lock_mica` 与 `win32::is_mica_active_locked` 的引用。
3. 更新 `backdrop_channel_request(...)` 调用方，直接接收 `BackdropChannel` 而非元组。
4. 更新 `apply_appearance_diff_to_platform(diff, hwnd)` 与 `apply_appearance_diff_to_window(diff, window)` 调用方，移除第 3 个 `metrics` 参数。
5. 直接构造 `BackdropInputs { ... }` 的调用方补充 `window_active: true`（或使用 `..BackdropInputs::default()`）。
