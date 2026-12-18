---
id: 2026-12-18-context-menu-footer-and-shortcut-popover
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0085
  - ADR-0134
summary: 为右键菜单新增可选页脚 MenuFooter 与右下角快捷键悬停弹窗 ShortcutHintPopover（复用 InputDropdownFooter 语义与 NestedHoverPopoverState 桥接走廊/120ms 宽限期），PanelStackLabels 新增 6 个快捷键提示文案字段并覆盖 7 语种，PanelStack 右键菜单默认挂载快捷键页脚并在 unbound-ui 顶层门面重导出新增公共 API。
verification:
  - cargo fmt --all -- --check
  - cargo clippy -p unbound-widgets -p unbound-app -p unbound-ui -p showcase --all-targets -- -D warnings
  - cargo nextest run -p unbound-app --lib --tests -E 'test(context_menu) | test(overlay_escape) | test(panel_stack)'
  - just gate-check
---

## 变更摘要

- **`unbound-widgets` — 右键菜单可选页脚 `MenuFooter` 与嵌入式 `ShortcutHintPopover`（#2183）**：
  - `menu` 模块新增 `pub type MenuFooter = InputDropdownFooter`、`MENU_FOOTER_*` 尺寸常量及 `menu_footer_keyboard_node` / `menu_footer_shortcut_popover_key` 派生键；`InputDropdownFooter` 新增公开字段 `shortcut_trigger_accessible_name: Option<String>`，`MenuDesc` 新增默认 `None` 的公开字段 `footer: Option<MenuFooter>`（两者均非 `#[non_exhaustive]`）与 `.with_footer(...)` / `.with_footer_opt(...)`、`footer_height()`、`footer_divider_rect()`、`footer_rect()`、`footer_keyboard_rect()`、`list_viewport_rect()`、`list_content_height()` 几何辅助方法，将滚动视口与点击命中裁剪在页脚分隔线之上；
  - `shortcut_hint_popover` 模块新增 `emit_shortcut_hint_popover_into_output_with_text_ctx`，`menu` 新增 `emit_menu_with_quick_actions_and_footer_text_ctx`（旧发射签名透传 `None` 零破坏兼容，无页脚菜单保持 0 额外图元）；
  - `ContextMenuService` 新增 `footer()`、`set_footer(...)` 与 `open_with_footer(...)`，并在 `patch_items` / `patch_submenu` 期间保活页脚、`dismiss` 时同步清空；
  - **`PanelStackLabels` 新增 6 个公开文案字段**（`shortcut_popover_title`、`shortcut_popover_description`、`shortcut_solo_invert`、`shortcut_toggle_expand`、`shortcut_reorder`、`shortcut_trigger_accessible_name`，已补齐全部 7 语种），新增 `build_panel_stack_context_menu_footer` 纯函数构造器。
- **`unbound-app` — 右键菜单悬停弹窗生命周期、边界仲裁与 `PanelStack` 默认挂载（#2184）**：
  - `AppRuntime` 新增 `context_menu_hover_popovers` 并完整接入 `next_wake_in`、`poll_nested_hover_popovers`、`pointer_move` 与全路径关闭清理（`Esc` 一次关闭根菜单与弹窗、点击外部、激活项、`HostGone`、`Replaced` 均零孤儿残留）；
  - 仅根菜单挂载页脚（级联子菜单永不带页脚）；页脚底栏、键盘图标与展开态二级弹窗纳入活跃上下文菜单边界，悬停键盘图标时自动折叠已展开级联子菜单；修正 DevTools 注入 `Inspect Element` 后重算自适应定位的最小保底高度 `min_h` 以包含 `desc.footer_height()`；
  - `PanelStack` 应用层右键菜单打开流程默认挂载 `build_panel_stack_context_menu_footer`（`allow_reorder == true` 时 3 条，`false` 时 2 条），`Single-Expand Mode` 保活切换后页脚完整保留。
- **`unbound-ui` — 顶层 Facade 重导出（#2184）**：
  - 顶层重导出 `MenuFooter`、`MENU_FOOTER_*`、`menu_footer_keyboard_node`、`menu_footer_shortcut_popover_key`、`emit_menu_with_quick_actions_and_footer_text_ctx`、`emit_shortcut_hint_popover_into_output_with_text_ctx` 与 `build_panel_stack_context_menu_footer`。

## 迁移步骤

1. **手动字面量构造 `PanelStackLabels` 的下游调用方需补齐新增字段或使用 `..PanelStackLabels::default()`**：

```rust
// Before（缺少新增的 6 个快捷键提示文案字段，将触发编译错误）
// let labels = PanelStackLabels {
//     expand_all: "Expand All".into(),
//     collapse_all: "Collapse All".into(),
//     single_expand_mode: "Single-Expand Mode".into(),
//     reset_panel_order: "Reset Panel Order".into(),
// };

// After（推荐使用 `..PanelStackLabels::default()` 或按语种 `PanelStackLabels::for_locale(...)`）
let labels = PanelStackLabels {
    expand_all: "Expand All".into(),
    ..PanelStackLabels::default()
};
```

2. **结构体字面量构造 `InputDropdownFooter` / `MenuDesc` 的下游调用方需补齐新增公开字段（若改用构造器则无需改动）**：
   - `InputDropdownFooter` 新增 `pub shortcut_trigger_accessible_name: Option<String>`，字面量初始化请补充 `shortcut_trigger_accessible_name: None`（或改用 `InputDropdownFooter::new()` / `..InputDropdownFooter::default()`）；
   - `MenuDesc` 新增 `pub footer: Option<MenuFooter>`，字面量初始化请补充 `footer: None`（或改用 `MenuDesc::new(...)` / `MenuDesc::context_menu(...)`）。

3. **为自定义右键菜单挂载快捷键提示页脚（可选增强）**：

```rust
let footer: MenuFooter = InputDropdownFooter::new()
    .with_shortcut_popover_title("Shortcuts")
    .with_shortcut_popover_description("Available keyboard shortcuts.")
    .with_shortcuts(vec![ShortcutHintItem::new("Solo / Invert", "Alt+Left Click")]);
let desc = MenuDesc::context_menu(rect, items).with_footer(footer);
```
