---
id: 2026-12-28-row-cursor-default-and-splitpane-idle-visible
kind: breaking
crates:
  - unbound-widgets
summary: 将 11 类树/列表/表格/网格控件的行本体默认光标统一调整为 `CursorKind::Default`（保留直接动作子控件 `Pointer` 与显式覆写），并为 `SplitPaneDesc` / `SplitPane` 暴露 `.with_idle_visible(bool)`（默认 `true`）。
verification:
  - cargo nextest run -p unbound-widgets --test integration -E 'test(row_widgets_default_to_default_cursor) | test(split_pane_idle_visible)'
---

## 变更摘要

- **行类控件默认光标调整为 `CursorKind::Default`**：
  - 将 `TreeView`（行本体）、`ListBox`、`ItemsView`、`GridView`、`Table`（行本体）、`DataGrid`、`TreeTable`、`VirtualGrid`（单元格）、`VirtualMasonry`、`DagTable`（行本体）、`GenericDataTable` 的默认行/容器光标从 `CursorKind::Pointer` 改为 `CursorKind::Default`。
  - 保留 `TreeView` 分支展开按钮、行尾动作按钮及 `Table` 可点击列头的 `CursorKind::Pointer`，保留分隔条/调整列宽手柄的 `CursorKind::ResizeEastWest` / `ResizeNorthSouth`，且不改动全局兜底默认值与调用方显式 `.with_cursor(...)` 覆写。
- **`SplitPane` 静息可见性开关**：
  - 为 `SplitPaneDesc` 新增 `pub idle_visible: bool`（默认 `true`），并在 `SplitPaneDesc` 与 `SplitPane` 上新增 `.with_idle_visible(bool)` 构建方法。
  - `draw_split_pane_with_gutter` 将 `desc.idle_visible` 透传至内部 `SplitterBarDesc::with_idle_visible`；设为 `false` 时静息态轨道与手柄均为 `Token::NONE`（悬停/拖拽态显现），同时保留交互热区、调整光标与 `Role::Splitter` 无障碍标签。

## 迁移步骤

- **常规调用方**：无需修改；`SplitPane` 默认维持 `idle_visible = true`，行类控件自动切换为 `CursorKind::Default`。
- **需要静息隐藏分隔线的 `SplitPane`**：在构造 `SplitPane` 或 `SplitPaneDesc` 时链式调用 `.with_idle_visible(false)`。
- **需要行本体保持小手光标的调用方**：在调用点显式声明 `.with_cursor(CursorKind::Pointer)` 覆写。
