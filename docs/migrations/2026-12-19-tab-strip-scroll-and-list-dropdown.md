---
id: 2026-12-19-tab-strip-scroll-and-list-dropdown
kind: behavioral
crates:
  - unbound-theme
  - unbound-widgets
  - unbound-app
adrs:
  - "0148"
summary: 将默认最小标签宽度由 100.0 提升至 140.0，在水平标签条左端增加常驻搜索/选择标签页下拉按钮（紧凑锚定版 TabActionsFlyout），并在溢出态补齐 Windows Terminal 风格 < / > 横向滚动按钮。
verification:
  - cargo clippy --no-deps -p unbound-theme -p unbound-widgets -p unbound-app --lib --tests -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-theme --lib -E 'test(tab_sizing)'
  - cargo nextest run -p unbound-widgets --lib -E 'test(workspace_chrome) | test(tab_actions_flyout)'
  - cargo nextest run -p unbound-app --test integration_a app_overlay_host_adaptive_contract
  - cargo nextest run -p unbound-app --test integration_b workspace_window_shell
  - cargo nextest run -p unbound-app --test integration_c workspace_acceptance_gates
---

## 变更摘要

- **`unbound-theme` / `unbound-widgets` — 提升默认最小标签宽度**：
  - `DEFAULT_TAB_MIN_WIDTH` 与 `TAB_MIN_WIDTH` 由 `100.0` 提升至 `140.0`，避免在 `ShellChrome` 固定开销（约 `68px`）下将中文标题截断成单字加省略号（如 `应...`）。
- **`unbound-widgets` — 左端常驻标签搜索下拉与溢出态 `<` / `>` 滚动按钮**：
  - 新增 `WORKSPACE_TAB_LIST_BUTTON_WIDTH`、`WORKSPACE_SCROLL_BUTTON_WIDTH`、`workspace_tab_list_node`、`workspace_tab_scroll_left_node` 与 `workspace_tab_scroll_right_node`；保留 `workspace_tab_overflow_node` 作为 `workspace_tab_list_node` 的兼容别名。
  - 水平标签条左端常驻 `FluentIcon::Search` 搜索/选择标签页按钮，与右端 `+ | v`（`FluentIcon::ChevronDown`）物理隔离。
  - 溢出态在可视区两侧渲染紧凑 `24px` `<` / `>` 滚动按钮，点击按 `effective_tab_width` 步进滚动，到达边界时置灰禁用并保留占位防抖动。
  - 修复 `active_reveal_scroll_x` 计算时 `content_left` 误减 `bounds.origin.x` 而非 `viewport_origin_x` 的偏移缺陷。
  - `TabActionsFlyoutState` 新增紧凑列表模式（`open_tab_list_anchored` / `tab_list_only_when_empty`）：空查询时仅显示当前标签组已打开标签，输入后自动展开最近关闭与跨空间检索。
- **`unbound-app` — 壳层点击接线**：
  - `WorkspaceWindowShell` 接线左端标签搜索按钮至紧凑版 `TabActionsFlyout`，并接线 `<` / `>` 滚动按钮至 `tab_scroll_offsets`。

## 迁移步骤

1. **下游应用无需改动业务代码**：直接升级 `unbound-ui` 依赖即可自动获得 `140.0` 默认最小标签宽度、左端常驻标签搜索下拉与溢出态 `<` / `>` 左右滚动按钮。
2. **自定义布局断言请改用新矩形字段**：原 `overflow_button_rect` 恒为 `None`，请改读 `tab_list_button_rect`、`scroll_left_button_rect` 与 `scroll_right_button_rect`。
