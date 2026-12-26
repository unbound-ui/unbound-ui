---
id: 2026-12-26-host-profile-explicit-entry-and-hotkey-migration
kind: breaking
crates:
  - unbound-platform
  - unbound-input
  - unbound-app
  - unbound-devtools
  - unbound-ui
adrs:
  - ADR-0172
summary: 引入 HostProfile/HostCapabilities 唯一宿主能力事实源、移除隐式默认 DesktopApp 的单窗/多窗启动重载、将性能浮层默认快捷键由 F9 迁移至 Ctrl+Shift+O，并全局移除 Exploded View 默认热键。
verification:
  - cargo check -p unbound-app --examples --tests
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-app --lib --tests -E 'test(host_profile) | test(host_capabilities) | test(devtools_host_gating)'
  - python3 scripts/check_migration_snippets.py
---

# 显式宿主能力边界（`HostProfile` / `HostCapabilities`）与调试默认热键迁移指南

> 生效日期：2026-12-26
> 关联 ADR：[ADR-0172](../adr/0172-host-profile-capability-boundary-and-input-arbitration.md)（父 Spec `#2910`）

## 1. 变更摘要

本次 Wave 1 收口完成了桌面应用与裸表面宿主能力的彻底解耦，包含以下破坏性变更与新增能力：

1. **移除隐式默认 `DesktopApp` 的单窗/多窗启动入口（Breaking）**：
   - 单窗移除：`run_windowed`、`run_windowed_with_hwnd`、`run_windowed_with_frame_callback`、`run_windowed_with_hooks`、`run_windowed_with_before_render_context`。
   - 多窗移除：`run_multi_window`、`MultiWindowConfig::new`、`Default for MultiWindowConfig`。
   - 改为编译期显式要求传入 `HostProfile` / `HostCapabilities`（均不实现 `Default`），且单窗/多窗运行器不再无条件覆写调用方 `WindowConfig::decorations`。
2. **性能浮层默认快捷键由 `F9` 迁移至 `Ctrl+Shift+O` 并淘汰旧旁路（Breaking）**：
   - `builtin_commands::PERF_MONITOR_TOGGLE` 默认热键由 `F9` 改为 `Ctrl+Shift+O`（消除与传统快速读档键冲突）。
   - 淘汰性能浮层旧的单键旁路配置字段 `managed_hotkey`，统一收口至 `CommandRegistry`。
   - `BareSurface` 下性能浮层默认关闭，显式开启后默认鼠标穿透（不抢焦点与 `F6` 地标）。
3. **UI 3D 爆炸视图全局移除默认快捷键（Breaking）**：
   - `builtin_commands::EXPLODED_VIEW_TOGGLE` 默认不再绑定任何快捷键（原默认热键已移除），仅通过 DevTools 界面按钮或命令面板触发，用户可在快捷键管理器中自行绑定。
   - 受 `HostCapabilities::devtools` 总开关门控，激活期间指针事件完全隔离，按 `Esc` 退出。
4. **新增裸表面与混合宿主能力（New System）**：
   - `unbound_platform::WindowConfig` 新增 `enable_file_drop` 与 `enable_a11y` 显式开关。
   - `unbound_app::host_capabilities::{HostProfile, HostCapabilities}`（同步重导出于 `unbound_ui` 顶层与 `unbound_app::prelude`）。
   - `unbound_input::commands::BuiltinCommandGroup::{WidgetContext, DesktopShell}` 与 `CommandRegistry::with_builtin_groups`。
   - DevTools 审查拦截模式（Inspect Intercept Lock），在 `BareSurface` 显式开启 DevTools 时禁用 `F12`、改用 `Ctrl+Shift+I` / `Ctrl+Shift+C`。
   - 局部输入直通域：`FocusScope::with_input_passthrough(true)` / `ViewBuilder::input_passthrough_scope`，供 `DesktopApp` 编辑器内嵌视口使用。
   - `CrashPreset::BareSurface` 裸表面崩溃治理档位（关闭交互弹窗、剪贴板覆盖、全内存转储与主线程看门狗，保留原生硬件崩溃守卫与无锁帧飞行记录仪）。

## 2. 迁移步骤

### 2.1 单窗口启动入口迁移

```rust
// Before
use unbound_app::prelude::*;

run_windowed(my_app, config)?;
run_windowed_with_hooks(my_app, config, on_hwnd, on_frame)?;
```

```rust
// After
use unbound_app::prelude::*;

// 1) 桌面应用一键入口
run_windowed_with_host(HostProfile::DesktopApp, my_app, config)?;

// 2) 需要回调钩子或覆写单字段宿主能力时使用 WindowedRunOptions
let options = WindowedRunOptions::new(HostProfile::DesktopApp, config, my_app)
    .with_hwnd_callback(on_hwnd)
    .with_frame_callback(on_frame);
run_windowed_with_options(options)?;
```

### 2.2 多窗口启动入口与 `MultiWindowConfig` 迁移

```rust
// Before
use unbound_app::{MultiWindowConfig, run_multi_window, run_multi_window_with_config};

run_multi_window(primary_config, factory)?;

let mw_config = MultiWindowConfig::new(primary_config);
run_multi_window_with_config(mw_config, factory)?;
```

```rust
// After
use unbound_app::{
    HostProfile, MultiWindowConfig, run_multi_window_with_host,
    run_multi_window_with_host_config,
};

// 1) 简洁入口
run_multi_window_with_host(HostProfile::DesktopApp, primary_config, factory)?;

// 2) 完整配置入口（按单窗口粒度配置主窗宿主能力）
let mw_config = MultiWindowConfig::with_host(HostProfile::DesktopApp, primary_config);
run_multi_window_with_host_config(mw_config, factory)?;
```

### 2.3 裸表面 / 实时渲染宿主推荐接入（如 `unbound-engine`）

```rust
use unbound_app::control_plane_types::ControlPlanePolicy;
use unbound_app::crash::{CrashPreset, CrashRuntime};
use unbound_app::host_capabilities::{HostCapabilities, HostProfile};
use unbound_app::window_runner::{WindowedRunOptions, run_windowed_with_options};

// 1) 崩溃治理使用 BareSurface 档位（无阻塞弹窗、无看门狗、保留原生守卫与黑匣子）
let _crash = CrashRuntime::memory_only("my-render-host")
    .preset(CrashPreset::BareSurface)
    .install();

// 2) 宿主能力默认零桌面泄漏，按需显式开启 DevTools 或锁定控制面
let caps = HostCapabilities::from_profile(HostProfile::BareSurface)
    .with_devtools(false)
    .with_control_plane_policy(ControlPlanePolicy::Auto);

let options = WindowedRunOptions::with_capabilities(caps, window_config, app);
run_windowed_with_options(options)?;
```

### 2.4 性能浮层与爆炸视图快捷键适配

1. **移除对 `F9` 与 `managed_hotkey` 的引用**：
   - 将文档、提示文案与自动化测试中的性能浮层触发快捷键由 `F9` 更新为 `Ctrl+Shift+O`（对应 `builtin_commands::PERF_MONITOR_TOGGLE`）。
   - 删除所有对旧 `managed_hotkey` 字段的读取或赋值。
2. **适配爆炸视图无默认热键**：
   - 自动化测试或工具脚本触发 UI 3D 爆炸视图时，请通过 DevTools 按钮、命令面板或显式调用 `builtin_commands::EXPLODED_VIEW_TOGGLE` 命令，或在 `KeymapOverrides` 中为测试显式绑定热键，不要再依赖内置默认快捷键。
3. **嵌入式编辑器视口输入隔离**：
   - 整窗继续使用 `HostProfile::DesktopApp`，仅在 3D/实时视口子树外层包裹 `ui.input_passthrough_scope(scope_id, |ui| { ... })`，即可在视口聚焦/命中时自动套用 `BareSurface` 放行规则，焦点移回编辑器面板时自动恢复桌面交互。
