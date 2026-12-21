---
id: 2026-12-21-panel-stack-chevron-visibility-and-tree-view-reorder
kind: new-system
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0008
  - ADR-0024
  - ADR-0125
  - ADR-0141
summary: 新增 PanelStack 的 ChevronVisibility opt-in 折叠箭头按需显现原语（默认 Always）以及 TreeView 顶层根节点无抓手直拖排序能力（allow_reorder 默认 false、REORDER_MOVE_* 键盘重排、is_reordering() 与 hydrate/export/reset 持久化接口）。
verification:
  - cargo nextest run -p unbound-widgets --lib panel_stack
  - cargo nextest run -p unbound-widgets --lib tree_view
---

## 变更摘要

- **`PanelStack` 折叠箭头可见性（`#2582`）**：
  - 新增 `ChevronVisibility` 枚举（`Always` 默认、`OnHoverWhenExpanded`），命名与既有 `DragHandleVisibility` 语义一致；
  - 将 `chevron_visibility` 挂载至 `PanelStackHeaderWidget`（提供 builder）与托管层 `PanelStackConfig`（默认 `Always`），并经统一导出对外可用；
  - 在 `emit_panel_stack_header` 仅调节既有折叠箭头图元透明度（`!collapsible => 0.0`、`Always => 1.0`、`OnHoverWhenExpanded` 下折叠/悬停/按下/拖拽为 `1.0`、展开静息为 `0.0`），严格保持 24 态 Stable Shape 图元数恒定。
- **`TreeView` 顶层根节点无抓手直拖排序（`#2583`）**：
  - `TreeViewDesc` 新增 `pub allow_reorder: bool`（默认 `false`）与 `.with_allow_reorder(bool)`；
  - `TreeViewEvent` 新增 `Reordered { occurrence_key, from_index, to_index }`；
  - `TreeViewState` 接入 `LinearOrderOverlay`、`ReorderDragSession`（`ReorderAxis::Vertical`、无抓手、`2px Token::PRIMARY` 插入指示线、`Esc` 零脏标取消）与 `reconcile_linear` 无损调和，**严格仅作用于顶层根节点集合**（非顶层子节点不参与排序、禁止跨层投放，完整保留既有节点拖入子目录与外部文件拖放路径）；
  - 新增公开接口：`is_reordering()`、`reorder_drop_target()`、`projected_root_ids(roots)`、`hydrate_reorder_layout`、`export_reorder_layout`、`reset_reorder_layout`、`is_persisted_reorder_dirty`、`take_persisted_reorder_dirty`、`persisted_reorder_revision`、`reorder_commit_revision`、`cancel_reorder_drag`、`reorder_insertion_line_rect`、`handle_reorder_pointer_event`、`handle_reorder_command`（响应 `REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}` 且焦点跟随）。

## 下游消费方迁移指南

1. **默认 100% 向后兼容，零强制改动**：`ChevronVisibility` 默认为 `Always`，`TreeViewDesc::allow_reorder` 默认为 `false`；直接升级依赖即可维持既有渲染、布局与交互零变化。
2. **启用 `PanelStack` 展开静息隐藏折叠箭头**：在 `PanelStackHeaderWidget` 或 `PanelStackConfig` 上配置 `ChevronVisibility::OnHoverWhenExpanded`。
3. **启用 `TreeView` 顶层直拖排序**：在 `TreeViewDesc` 上链式调用 `.with_allow_reorder(true)`，将指针与键盘命令分别转发至 `handle_reorder_pointer_event` 与 `handle_reorder_command`，并在外层 `PanelStack` 拖拽仲裁中查询 `tree_state.is_reordering()` 实现互斥。
4. **持久化对接**：通过 `export_reorder_layout(&roots)` / `hydrate_reorder_layout(&layout)` / `reset_reorder_layout()` 与 `take_persisted_reorder_dirty()` 接入宿主配置存储（水合与 `Esc` 取消均不置脏标）。
5. **事件匹配检查**：若下游对 `TreeViewEvent` 进行穷举 `match` 且无通配分支，需补齐 `TreeViewEvent::Reordered { .. }`。
