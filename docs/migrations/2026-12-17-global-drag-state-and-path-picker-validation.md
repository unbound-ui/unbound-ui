---
id: 2026-12-17-global-drag-state-and-path-picker-validation
kind: breaking
crates:
  - unbound-workspace
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0051
  - ADR-0062
  - ADR-0095
  - ADR-0140
  - ADR-0142
summary: 移除 PathPickerExternalDragContext 并收敛 ExternalPathKind 为 DragEntryKind，新增单源 GlobalDragState 与应用内数据拖拽生命周期 API，并将 PathPicker 静态校验默认开启绝对路径结构检查（提供 with_allow_relative(true) 显式放行）。
verification:
  - cargo check -p unbound-workspace -p unbound-widgets -p unbound-app -p unbound-ui -p showcase --bin showcase
  - cargo nextest run -p unbound-workspace -p unbound-widgets --lib --tests
  - cargo nextest run -p unbound-app --lib --tests
  - cargo nextest run -p showcase --lib --tests
  - python3 scripts/check_drag_guard_hygiene.py
---

## 变更摘要

- **单源全局拖拽状态上下文（`ADR-0142`）**：
  - 在 `unbound-workspace` 新增 `GlobalDragState`、`DragPayloadSummary`、`DragPathEntry`、`DragEntryKind` 与 `DropAcceptance`，统一承载 OS 外部拖入与进程内数据拖拽的只读状态快照。
  - 在 `unbound_app::AppContext` 与 `unbound_ui::AppContext` 新增 `global_drag_state()`、`begin_data_drag(...)`、`update_data_drag(...)`、`end_data_drag()`、`cancel_data_drag()`；在 `ViewBuilder` 新增 `global_drag_state()`；`ViewContext` 保持 `Copy`，仅新增 `active_drag_kind` 与 `drag_generation` 并纳入 `MemoContextStamp`。
  - **破坏性移除** `PathPickerExternalDragContext`；将 `unbound_app::external_drag_probe::ExternalPathKind` 收敛并重导出为 `unbound_workspace::DragEntryKind`。
- **`PathPicker` 静态校验默认要求绝对路径（零磁盘 I/O）**：
  - `validate_path_with_options` / `PathValidationOptions` 新增 `IncompleteDrivePath`、`IncompleteUncPath`、`NotAbsolute`、`TrailingSeparatorForFile`、`UnsupportedExtension` 五类静态错误；
  - `PathPickerDesc` 默认 `require_absolute: true`（接受 `X:\`、`X:/`、`/`、`~/`、`\\server\share`），拦截 `"asdfgh"` 等裸乱码与无前缀相对路径；确需相对路径的表单须显式调用 `.with_allow_relative(true)`。
  - 聚焦错误态下保留 2px 底部错误强调条、输入框尾部单色状态图标，并在未预留内联辅助槽时通过 `POINTER_THROUGH` 轻浮层锚定输入框正下方展示错误气泡（严守 `0×0px` 零布局偏移）。

## 迁移步骤

1. **移除对 `PathPickerExternalDragContext` 的引用，改读单源 `GlobalDragState`**：

```rust
// Before
// 通过私有外部拖入上下文手动传递 OS 拖入态

// After
let drag = view.global_drag_state();
if drag.is_data_drag() {
    if let Some(payload) = drag.payload.as_ref() {
        // 使用 payload.has_custom_namespace(...) / payload.matches_extension(...) 等辅助方法
    }
}
```

2. **将 `ExternalPathKind` 迁移为 `DragEntryKind`**：

```rust
// Before
use unbound_app::ExternalPathKind;

// After
use unbound_workspace::DragEntryKind;
```

3. **发起应用内数据拖拽以自动激活 `PathPicker` / `FileDrop` 阶段 1 `Standby` 引导与安全回填**：

```rust
use unbound_workspace::{DragPathEntry, DragPayloadSummary};

// 起拖时零 I/O 声明精确条目类型与路径
let summary = DragPayloadSummary::from_directory("/workspace/assets/references")
    .with_primary_label("references/");
let _ = ctx.begin_data_drag(summary);

// 拖动期间更新光标坐标
let _ = ctx.update_data_drag(None, Some(cursor_pos), None);

// 松手时交由 AppRuntime + DragGuardSession 签发 DropCommitGrant 后回填
let _ = ctx.end_data_drag();
```

4. **允许相对路径的 `PathPicker` 表单显式开启 `.with_allow_relative(true)`**：

```rust
// 默认要求绝对路径（拦截裸乱码与相对路径）
let strict = PathPickerDesc::directory(state.library_dir.clone());

// 确需相对路径的表单显式放行
let relative = PathPickerDesc::directory(state.relative_subdir.clone())
    .with_allow_relative(true);
```
