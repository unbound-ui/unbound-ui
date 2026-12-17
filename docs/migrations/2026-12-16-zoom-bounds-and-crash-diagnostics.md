---
id: 2026-12-16-zoom-bounds-and-crash-diagnostics
kind: new-system
crates:
  - unbound-math
  - unbound-text
  - unbound-platform
  - unbound-gpu
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0136
summary: 统一运行时 effective_scale 上限至 [0.5, 4.0] 与逻辑视口 >= 1.0dp 保底，新增安全钳制原语 clamp_safe、Win32 FFI 全量防展开与可选 crash_guard、原子 GPU 阶段面包屑及无锁 FrameFlightRecorder 黑匣子并经 unbound-ui 门面统一导出。
verification:
  - cargo check --workspace
  - 确认宿主未假设 effective_scale 可超过 4.0，且高缩放切档下文本清晰无闪烁。
  - 若宿主接入崩溃诊断，验证可通过 unbound_ui::crash_guard、capture_flight_snapshot 与 export_breadcrumbs_for_host 编译并获取有效快照。
---

## 变更摘要

- **窄视口高缩放防崩溃与统一边界**：
  - `unbound-math` 新增无 panic 安全钳制原语 `clamp_safe` / `clamp_safe_f64`（并经 `unbound-ui` 根重导出），清零 `unbound-widgets`、`unbound-devtools` 与 `unbound-app::splash` 中实证 `min > max` 必崩点。
  - `unbound-app`（`AppContext::effective_scale`、`WorkspaceWindowShell::set_window_scale_factor`）与 `unbound-ui` Facade 统一将 `effective_scale` 上限对齐至 **`[0.5, 4.0]`**，两处逻辑视口均强制 **`.max(1.0)`** 保底。
  - 修复 `unbound-ui::TextSystem` 新增 `begin_frame(frame: u64)` / `atlas_clock()` 并在 Facade 全部帧入口每帧推进 `GlyphCache::begin_frame()`；`unbound-text` DirectWrite 后端新增单字形光栅化尺寸上限、`checked_mul` 溢出防护与有界 LRU `IDWriteTextFormat` 缓存。
- **Win32 FFI 防展开与可选底层崩溃原语（`unbound-platform::crash_guard`）**：
  - 全部 10/10 处 Win32 `extern "system"` 回调接入 `guard_ffi_callback` 防展开闸门并在主消息循环安全回传 panic。
  - 新增宿主可选启用的 Windows First-Chance VEH、独立栈 Dump 辅助线程、CRT 异常钩子与 `ensure_thread_stack_guarantee`（严格 `#[cfg(windows)]` 隔离）。
- **GPU 阶段面包屑与无锁黑匣子（`unbound-gpu` / `unbound-app::crash` / `unbound-ui`）**：
  - `unbound-gpu` 新增原子 `GpuPhaseBreadcrumb`、`DevToolsWindowState` 与 `#[repr(C)]` `DeviceLostReport`，随 `GpuError::DeviceLost` 输出上下文。
  - `unbound-app::crash` 新增固定 320 字节 `#[repr(C)]` + Seqlock 原子序列号的无锁 `FrameFlightRecorder` / `FrameFlightSnapshot`（含 `to_le_bytes` / `from_le_bytes`）、`capture_flight_snapshot()` 与 `export_breadcrumbs_for_host()`，并接入主循环与 FFI panic 观察者。
  - `unbound-ui` Facade 统一重导出 `crash_guard`、`crash`、`FrameFlightRecorder`、`FrameFlightSnapshot`、`export_breadcrumbs_for_host` 与 `DeviceLostReport`。

## 迁移步骤

1. **检查缩放上限假设**：若下游宿主存在期望 `effective_scale > 4.0` 的断言或配置，请对齐至 `[0.5, 4.0]`。
2. **可选接入底层崩溃原语与黑匣子快照（推荐经 `unbound-ui` 门面调用）**：

```rust
use unbound_ui::{
    capture_flight_snapshot, crash_guard, export_breadcrumbs_for_host,
    install_ffi_panic_flight_observer,
};

// 启动早期启用 FFI panic 观察者与可选 Windows 底层崩溃原语
install_ffi_panic_flight_observer();
let _ = crash_guard::ensure_default_thread_stack_guarantee();

// 零堆分配读取固定 320 字节黑匣子快照（可直接写入跨进程共享内存）
let snap = capture_flight_snapshot();
let raw_bytes = snap.to_le_bytes();

// 崩溃复盘或 Panic 回调中合并框架面包屑与 GPU 阶段报告
let host_export = export_breadcrumbs_for_host();
let markdown_section = host_export.to_markdown();
```

## 验证要点

- 执行 `cargo check --workspace` 验证所有下游调用方编译通过。
- 在高缩放（`3.5x` UI / `4.0x` effective）配合极窄视口与 DevTools 停靠/独立切换下验证无 panic 且 `capture_flight_snapshot().is_consistent()` 为 `true`。
