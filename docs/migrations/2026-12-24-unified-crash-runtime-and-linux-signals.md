---
id: 2026-12-24-unified-crash-runtime-and-linux-signals
kind: new-system
crates:
  - unbound-platform
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0062
  - ADR-0068
  - ADR-0069
  - ADR-0137
summary: 统一崩溃运行时门面 CrashRuntime / CrashPreset（顶层导出 unbound_ui::crash）并落地 Linux POSIX 致命信号捕获（sigaltstack + sigaction + 零堆分配黑匣子落盘）。
verification:
  - cargo test -p unbound-platform -- crash_guard
  - cargo test -p unbound-app --lib -- crash::tests
  - cargo test -p unbound-ui --lib
  - cargo check -p showcase --bin showcase
---

# 统一崩溃运行时（`CrashRuntime`）与 Linux 原生致命信号捕获迁移指南

> 生效日期：2026-12-24
> 关联 ADR：ADR-0062（严禁隐式磁盘 I/O 与全局钩子劫持）、ADR-0068（Opt-in 崩溃诊断报告）、ADR-0069（非 Panic 运行期故障）、ADR-0137（无锁帧飞行记录仪）

## 1. 背景与变更摘要

此前 `unbound-ui` 提供了分散的底层原语（`install_panic_hook`、`install_runtime_fault_handler`、`install_crash_guard`、`install_ffi_panic_flight_observer`、`CrashRecordStore`、`MainThreadWatchdog`），且 `install_crash_guard` 仅在 Windows 上生效，Linux 侧为 no-op。

本次升级提供：

1. **统一门面 `unbound_ui::crash::CrashRuntime` / `CrashPreset`**（同步导出于 `unbound_app::crash`）：
   - 通过 `CrashRuntime::builder(app_name, crash_dir)`（带显式目录持久化）或 `CrashRuntime::memory_only(app_name)`（纯内存、零磁盘 I/O）一键装配 Panic 钩子、运行期故障钩子、FFI Panic 飞行记录仪观察者、零堆分配崩溃诊断摘要写入器、平台原生崩溃守卫及可选主线程看门狗。
   - 内置三档预设：`CrashPreset::DesktopApp`、`CrashPreset::SilentTool`、`CrashPreset::DebuggerHost`。
   - 保持 100% 向后兼容：原有 `install_panic_hook`、`install_runtime_fault_handler`、`install_crash_guard` 等低层 API 全部保留。
2. **Linux 原生致命信号捕获（`unbound_platform::crash_guard`）**：
   - 使用 `mmap` + `sigaltstack` 为当前线程配置独立替代信号栈（`ensure_thread_stack_guarantee` / `ensure_default_thread_stack_guarantee`）。
   - 使用 `sigaction(SA_SIGINFO | SA_ONSTACK | SA_RESETHAND)` 拦截 `SIGSEGV`、`SIGABRT`、`SIGBUS`、`SIGFPE`、`SIGILL`、`SIGSYS`。
   - 触发后在信号处理器中零堆分配、async-signal-safe 地使用 `open`/`write`/`close` 将信号编号、故障地址、线程 ID 以及 `set_crash_diagnostic_writer` 提供的黑匣子帧快照落盘为 `<dump_dir>/<prefix>-<pid>-<SIGNAME>.crash.txt`，并恢复 `SIG_DFL` + `SIG_UNBLOCK` + `raise(sig)` 保留操作系统原生退出信号与 core dump 语义。

## 2. 下游仓库推荐接入方式

### 桌面 GUI 应用（如 `dunting`、`unbound-3d`、`unbound-showcase`）

```rust
let crash_runtime = unbound_ui::crash::CrashRuntime::builder("my-app", crash_dir)
    .app_version(env!("CARGO_PKG_VERSION"))
    .preset(unbound_ui::crash::CrashPreset::DesktopApp)
    .issue_url("https://github.com/org/repo/issues/new")
    .install();
```

### 静默工具 / 安装器 / 更新器 / CLI（如 `unbound-installer`、`unbound-updater`、`cha-script`）

```rust
let crash_runtime = unbound_ui::crash::CrashRuntime::builder("my-tool", crash_dir)
    .app_version(env!("CARGO_PKG_VERSION"))
    .preset(unbound_ui::crash::CrashPreset::SilentTool)
    .install();
```

### 调试器宿主 + 外置只读崩溃提供者（如 `chahu-render-debugger`）

```rust
let crash_runtime = unbound_ui::crash::CrashRuntime::builder("crd", crash_dir)
    .app_version(env!("CARGO_PKG_VERSION"))
    .preset(unbound_ui::crash::CrashPreset::DebuggerHost)
    .external_provider(Arc::new(dll_crash_provider))
    .install();
```

### 纯内存模式（严禁落盘的场景，遵守 ADR-0062）

```rust
let _crash_runtime = unbound_ui::crash::CrashRuntime::memory_only("my-ephemeral-app")
    .preset(unbound_ui::crash::CrashPreset::SilentTool)
    .install();
```
