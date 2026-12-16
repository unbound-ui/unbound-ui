---
id: 2026-12-16-external-dnd-and-path-picker-dropzone
kind: new-system
crates:
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0095
  - ADR-0126
summary: 补齐外部拖拽预览语义图标、双轨载体路由（DragHudCarrier）与 32 条有界异步探盘，并打通 PathPicker 外部拖放两级激活、零抖动 DropZone 与 Z 序优先消费。
verification:
  - cargo check --workspace
  - 确认接入外部拖放与 PathPicker 的窗口无需手写探盘线程或自绘拖放边框，直接复用框架托管能力。
---

## 变更摘要

- **外部拖拽预览与有界异步探盘（PR #1944）**：
  - `unbound-widgets` / `unbound-app` 新增 `DragHudCarrier` 与 `resolve_drag_hud_carrier` 双轨载体路由，补齐拖拽预览语义图标与 `emit_drag_feedback_hud_with_surface_override` / `emit_drag_composite_with_surface_override`。
  - `ExternalDragProbeCoordinator` 将外部拖入路径探测收敛为有界异步探盘（单次上限 `EXTERNAL_DRAG_PROBE_MAX_ITEMS = 32`），避免大批量文件拖入时阻塞 UI 主线程。
- **`PathPicker` 外部拖放两级激活与零抖动 DropZone（PR #1967）**：
  - 新增 `PathPickerStandbyOutlineDesc`（`emit_path_picker_standby_outline`）、`PathPickerDropTargetSnapshot` 与 `PATH_PICKER_DROP_TWO_LINE_MIN_HEIGHT`，实现「进入窗口轻量待命轮廓 → 悬停目标零抖动 `PathPickerDropZoneDesc` 激活」两级反馈。
  - 运行时按浮层/节点 Z 序优先消费 `PathPicker` 落点，防止被下层通用拖放区误抢。

## 迁移步骤

1. **复用框架托管的外部拖放 HUD 与异步探盘**：

```rust
// 在拖拽 HUD 渲染路径通过 resolve_drag_hud_carrier 选择合适载体，
// 外部文件拖入直接交由 ExternalDragProbeCoordinator 进行 <= 32 条有界异步探测。
let carrier = resolve_drag_hud_carrier(has_floating_host, &hud_ctx);
```

2. **为路径选择输入区启用标准 `PathPicker` 拖放注册**：直接使用 `PathPickerDesc` 与框架 `PathPickerDropTargetsHandle` 挂载路径选择器，自动获得两级待命/悬停视觉反馈与 Z 序优先落点消费，无需在应用层手写全局 `FileDrop` 矩形命中胶水。

## 验证要点

- 执行 `cargo check --workspace`。
- 从系统文件管理器拖入单个文件、文件夹及 >32 个文件至窗口与 `PathPicker`，确认主线程无卡顿、两级激活无抖动且浮层内 `PathPicker` 优先消费落点。
