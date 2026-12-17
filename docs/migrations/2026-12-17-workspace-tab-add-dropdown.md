---
id: 2026-12-17-workspace-tab-add-dropdown
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
adrs: []
summary: 为 WorkspaceTabStripWidget 与 VerticalTabStripWidget 原生补齐 `+ | v` 尾部下拉按钮原语及 WorkspaceWindowShell 双菜单钩子与工作区切换胶囊显隐开关，彻底移除旧左上角 `v` 标签操作按钮（零兼容层，保留 `Ctrl+Shift+A` 打开 `TabActionsFlyout`）。
verification:
  - cargo clippy --no-deps -p unbound-widgets -p unbound-app --lib --tests -- -D warnings
  - cargo nextest run -p unbound-widgets --lib
  - cargo nextest run -p unbound-app --lib
  - cargo nextest run -p unbound-app --test integration_a vertical_expanded_and_48dp_collapsed_add_dropdown_menu_placement_and_ctrl_shift_a
  - cargo nextest run -p unbound-app --test integration_b horizontal_add_dropdown_hooks_fallback_and_switcher_pill_toggle
---

## 变更摘要

- **`unbound-widgets` — 原生 `+ | v` 下拉按钮原语与旧左上角 `v` 按钮清退（#2118）**：
  - `WorkspaceTabStripWidget` 与 `VerticalTabStripWidget` 新增 `add_dropdown: bool`（配套 `.with_add_dropdown(bool)`）、统一确定性节点键 `workspace_tab_add_dropdown_node(group_key)`、`WORKSPACE_ADD_DROPDOWN_WIDTH`、`add_dropdown_button_rect: Option<Rect>` 以及 `WorkspaceTabStripHit::AddDropdownButton`；
  - 水平融合/嵌入态复用 `emit_tab_strip_divider` + `emit_tab_strip_action_button`（`FluentIcon::ChevronDown`、`4.0px` 圆角、24 态 `stable_shape`），计入 `add_reserve` 与 `occupied_right_x` 保证与 `FusedTitleBarLayout::drag_strip_rect` 零交集；
  - 垂直展开态与悬停亚克力浮层在 `+ New Tab` 行右侧渲染 `| v`，修复 `TabStripAction::TabListDropdown` 与 `NewTab` 的节点键冲突；垂直 `48dp` 折叠态在底部 `+` 正下方紧凑叠放 `28×28` `v` 按钮并共用同一节点键；
  - `ContextMenuState` 与 `ContextMenuService` 新增 `open_anchored(anchor_rect, placement, ...)` 以支持控件矩形锚定与 `Placement::BottomStart` / `Placement::RightStart` 自适应防裁切定位；
  - 彻底删除旧左上角 `v` 按钮相关符号：`show_tab_actions_button`、`workspace_tab_actions_node`、`WORKSPACE_TAB_ACTIONS_BUTTON_WIDTH`、`vertical_tab_workspace_menu_node`、`workspace_menu_button_rect` 与 `WorkspaceWindowShell::window_tab_actions_key`。
- **`unbound-app` — 壳层双菜单钩子与胶囊显隐开关（#2119）**：
  - `WorkspaceShellConfig` 新增 `show_add_dropdown: bool`（默认 `false`）与 `show_workspace_switcher_pill: bool`（默认 `true`；为 `false` 时隐藏左上角工作区切换胶囊并释放融合顶栏左侧保留宽度）；
  - `WorkspaceDelegate` 与 `unbound-app` 顶层导出 `TabAddMenuContext` 及 4 个默认空实现钩子：`add_tab_menu_items` / `on_add_tab_menu_action`（空列表时回退调用 `create_default_content()`）与 `add_dropdown_menu_items` / `on_add_dropdown_action`（复用 `WorkspaceMenuAction`）；
  - `WorkspaceWindowShell` 接线 `+` 与 `+ | v` 点击命中与锚定 `ContextMenu`（水平与垂直展开态 `Placement::BottomStart`，垂直 `48dp` 折叠态 `Placement::RightStart`），并保留 `Ctrl+Shift+A`（`builtin_commands::TAB_SEARCH`）切换 `TabActionsFlyout`。

## 迁移步骤

1. **移除对旧左上角 `v` 按钮符号的引用，改用 `Ctrl+Shift+A` 或新的尾部 `+ | v` 下拉按钮**：

```rust
// Before（已彻底移除）
let actions_node = workspace_tab_actions_node(group_key);
let menu_node = vertical_tab_workspace_menu_node(group_key);
let key = shell.window_tab_actions_key();

// After（统一使用尾部 `+ | v` 确定性节点键）
use unbound_widgets::workspace_tab_add_dropdown_node;
let dropdown_node = workspace_tab_add_dropdown_node(group_key);
```

2. **更新直接调用布局计算函数的调用方，补充 `add_dropdown: bool` 参数**：

```rust
// Before
WorkspaceTabStripLayout::compute(rect, &items, scroll_x, sizing, allow_add, false);
compute_fused_title_bar_layout(rect, &items, scroll_x, sizing, allow_add, left_reserve, caption_w);
VerticalTabStripLayout::compute(rect, &items, scroll_y, allow_add, collapsed, show_top_slot, show_pin);

// After
WorkspaceTabStripLayout::compute(rect, &items, scroll_x, sizing, allow_add, show_add_dropdown, false);
compute_fused_title_bar_layout(rect, &items, scroll_x, sizing, allow_add, show_add_dropdown, left_reserve, caption_w);
VerticalTabStripLayout::compute(rect, &items, scroll_y, allow_add, show_add_dropdown, collapsed, show_top_slot, show_pin);
```

3. **在宿主应用启用 `+ | v` 菜单或隐藏左上角工作区切换胶囊**：

```rust
let config = WorkspaceShellConfig {
    show_add_dropdown: true,
    show_workspace_switcher_pill: false,
    ..WorkspaceShellConfig::default()
};
```

并在 `WorkspaceDelegate` 实现中按需覆写 `add_tab_menu_items` / `on_add_tab_menu_action` 与 `add_dropdown_menu_items` / `on_add_dropdown_action`。
