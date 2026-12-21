---
id: 2026-12-21-tab-group-drag-ux
kind: breaking
crates:
  - unbound-workspace
  - unbound-widgets
  - unbound-app
adrs:
  - "0072"
summary: 标签组慢拖成组预览升级为同时高亮被拖与目标双标签，拖入已有组与拖出组免除 400ms dwell，收敛 LiveTabDragSession 为唯一提交权威，补齐 Edge 组菜单 5 项动作与双环 9 色选色器、外点关闭、整组移窗与矢量折叠箭头。
verification:
  - cargo clippy --no-deps -p unbound-workspace -p unbound-widgets -p unbound-app --all-targets -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-workspace --no-fail-fast
  - cargo nextest run -p unbound-widgets --no-fail-fast
  - cargo nextest run -p unbound-app --lib --tests --no-fail-fast
---

# 标签组慢拖双 Tab 预览与 Edge 组菜单契约更新

- Date: 2026-12-21
- Scope: `unbound-workspace`、`unbound-widgets`、`unbound-app`
- Issues: `#2591`、`#2592`、`#2593`、`#2594`

## Breaking

- `unbound-widgets`：`WorkspaceTabStripWidget::group_merge_preview` 与 `VerticalTabStripWidget::group_merge_preview` 由 `Option<(u64, [u8; 4])>` 升级为 `Option<WorkspaceGroupMergePreview>`（携带 `dragged_slot_id`、`target_slot_id`、`rgba`），以同时高亮框住被拖与目标双标签。
- `unbound-workspace`：`SnapshotLayoutMetrics` 新增 `left_controls_reserve_dp`（带 `#[serde(default)]` 保持历史快照反序列化兼容）。
- `unbound-app`：`NewWindowMenuRequest` 新增 `color_group_id: Option<ColorGroupId>` 与 `group_slot_ids: Vec<SlotId>`，支持整组移动到新窗口不拆散分组。

## New System

- `unbound-workspace`：新增 `GroupMergePreview` 与 `LiveTabDragSession` 查询方法（`slow_drag_group_preview`、`slow_drag_remaining_dwell_ms`、`last_slow_drag_outcome`、`last_created_color_group_id`）；拖入已有组与拖出组免 `400ms` dwell。
- `unbound-widgets`：新增 `ColorGroupEditorAction`（`NewTabInGroup`、`Ungroup`、`CloseGroupTabs`、`MoveGroupToNewWindow`、`DeleteGroup`）及对应节点键导出；色盘函数统一委托 `TabGroupColor::rgba` 单一事实源。

## Deprecation

- 移除 `WorkspaceShell` 中重复的第二份 `slow_drag_group_sm` 与双轨提交路径，统一以 `LiveTabDragSession` 为唯一提交权威。
