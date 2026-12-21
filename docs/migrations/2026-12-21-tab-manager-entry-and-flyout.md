---
id: 2026-12-21-tab-manager-entry-and-flyout
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - "0148"
summary: 水平与垂直标签栏统一升级为 ChevronDown 综合 Tab 管理器入口，新增 WorkspaceShellConfig::show_tab_list_button（默认 true）与布局 compute 签名参数，并彻底移除 tab_list_only_when_empty 紧凑模式。
verification:
  - cargo clippy --no-deps -p unbound-widgets -p unbound-app --lib --tests -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-widgets --lib -E 'test(workspace_chrome) | test(vertical_tab_strip) | test(tab_actions_flyout)'
  - cargo nextest run -p unbound-widgets --test integration -E 'test(narrow_viewport_clamp_2010) | test(splitter_bar_contract)'
  - cargo nextest run -p unbound-app --lib -E 'test(tab_actions_flyout) | test(tab_manager_)'
  - cargo nextest run -p unbound-app --test integration_b workspace_window_shell
  - cargo nextest run -p unbound-app --test integration_d workspace_live_drag
---

## 变更摘要

- **`unbound-widgets` — 水平与垂直标签栏入口统一与可隐藏布局**：
  - `WorkspaceTabStripLayout::compute`、`compute_fused_title_bar_layout`、`compute_fused_title_bar_layout_with_inline_slot` 与 `VerticalTabStripLayout::compute` 新增 `show_tab_list_button: bool` 参数；为 `false` 时释放入口按钮槽位。
  - `WorkspaceTabStripWidget` 与 `VerticalTabStripWidget` 新增 `show_tab_list_button: bool`（默认 `true`）及 `.with_show_tab_list_button(bool)` builder 方法。
  - 新增 `vertical_tab_list_node(group_key)` 与 `VerticalTabStripLayout::tab_list_button_rect`；展开态置于顶槽左侧与图钉钮对称，`48dp` 折叠态置于顶部居中。
  - 入口图标由 `FluentIcon::Search` 统一升级为 `FluentIcon::ChevronDown`。
- **`unbound-widgets` — `TabActionsFlyout` 完整综合面板升级与紧凑模式移除**：
  - **破坏性变更**：移除 `TabActionsFlyoutState::tab_list_only_when_empty` 字段及空查询隐藏分支；`open_tab_list_anchored` 收敛为打开完整综合面板。
  - **破坏性变更**：`TabFlyoutRowKind::SectionHeader(String)` 变更为结构体变体 `TabFlyoutRowKind::SectionHeader { section, title, collapsed }`。
  - 新增可折叠分组节点与解析函数（`TabFlyoutSection`、`tab_actions_flyout_section_node`、`resolve_tab_actions_flyout_section_node`）、非固定 `OpenTab` 行内关闭按钮（`tab_actions_flyout_item_close_node`、`resolve_tab_actions_flyout_item_close_index`）、动态快捷键提示（`resolve_tab_search_shortcut_label`）、相对时间纯函数（`format_relative_closed_time`、`format_recently_closed_subtitle`）以及键盘激活（`TabActionsFlyoutState::handle_row_activation_key`、`TabFlyoutKeyActivation`）。
- **`unbound-app` — `WorkspaceShellConfig` 与双端壳层接线**：
  - `WorkspaceShellConfig` 新增 `pub show_tab_list_button: bool`（`Default` 为 `true`），并透传至水平/垂直标签栏布局与组件；设为 `false` 时仅隐藏 UI 入口按钮，保留 `Ctrl+Shift+A`（`builtin_commands::TAB_SEARCH`）快捷键呼出。
  - 接线 `vertical_tab_list_node` 点击锚定（含折叠态 `locked_by_overlay = true`）、分组标题点击与键盘 `Enter`/`Space` 折叠切换、非固定标签行内 `×` 关闭（保持浮层打开并即时刷新列表）。

## 迁移步骤

1. **更新 `WorkspaceShellConfig` struct literal**：凡未使用 `..Default::default()` / `..WorkspaceShellConfig::default()` 的下游构造点，请补齐 `show_tab_list_button: true`（或改为 `..Default::default()`）。
2. **更新布局 `compute` 调用点**：
   - `WorkspaceTabStripLayout::compute(..., fused_style, show_tab_list_button)`
   - `compute_fused_title_bar_layout(..., add_dropdown, show_tab_list_button, left_reserved_width, caption_buttons_width)`
   - `compute_fused_title_bar_layout_with_inline_slot(..., add_dropdown, show_tab_list_button, left_reserved_width, caption_buttons_width, inline_slot_spec)`
   - `VerticalTabStripLayout::compute(..., show_pin_toggle, show_tab_list_button)`
3. **移除 `tab_list_only_when_empty` 引用**：所有入口现已统一打开完整综合 `TabActionsFlyout`，请删除对该字段的读写。
4. **更新 `TabFlyoutRowKind::SectionHeader` 模式匹配**：将 `TabFlyoutRowKind::SectionHeader(_)` 改为 `TabFlyoutRowKind::SectionHeader { .. }`（或解构 `section` / `title` / `collapsed`）。
