---
id: 2026-12-28-window-cursor-dblclick-panel-stack-hoveronly
kind: breaking
crates:
  - unbound-app
summary: 修正新窗口默认光标为 `CursorKind::Default`，修复跨子节点 `DoubleClick` 误吞，`PanelStack` 关闭静态分隔线时静息隐藏内部 `SplitterBar`，并将 `PanelHeaderVisibility::HoverOnly` 解耦为透明占位零抖动。
verification:
  - cargo nextest run -p unbound-app --lib --tests -E 'test(window_initial_cursor_is_default) | test(cross_child_double_click) | test(hover_only_header_reserves_height)'
---

## 变更摘要

- **新窗口初始光标**：`crates/unbound-app/src/context/window.rs` 将默认 `cursor` 字段从 `CursorKind::Pointer` 调整为 `CursorKind::Default`；未改动 `view_builder/widgets.rs` 的全局动作控件光标兜底。
- **跨子节点双击冒泡**：`crates/unbound-app/src/runtime/input.rs` 在 `PointerEvent::DoubleClick` 分发中不再因 `last_click_consumed_target` 或 `last_pointer_down_stopped_node` 不在次击祖先路径上而直接返回 `DirtyFlags::NONE`；仅在显式隔离双击控件（`isolated_double_click_control_owner`）或活跃手势吸收（`pointer_gesture_absorption`）命中时截断或抑制。
- **`PanelStack` 分隔条静息隐藏**：`crates/unbound-app/src/view_builder/widgets.rs` 将内部 `SplitterBar` 的 `.with_idle_visible(...)` 绑定至 `show_dividers`，当 `show_dividers == false` 时静息不可见，同时保留 8px 命中热区、调整光标与悬停/拖拽指示线。
- **`PanelHeaderVisibility::HoverOnly` 零抖动**：`HoverOnly` 不再复用 `Hidden` 的卸载归零逻辑，始终保留 `header_height` 占位；未悬停且非拖拽源时以 `container_with_opacity(0.0)` 视觉隐藏并通过 `NodeFlags::POINTER_THROUGH` 禁用命中与聚焦，悬停或拖拽时恢复 `1.0` 与交互。

## 迁移步骤

- 下游无需额外代码改造；若依赖旧版 `HoverOnly` 未悬停时高度归零的行为，请改用 `PanelHeaderVisibility::Hidden`。
