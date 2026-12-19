---
id: 2026-12-19-title-bar-actions
kind: new-system
crates:
  - unbound-widgets
adrs: []
summary: 新增标题栏可扩展动作栏与无 footer 溢出浮层模型（`title_bar_actions`），默认内置置顶、三态主题（跟随系统/浅色/深色）、七语种自适应下拉与更新状态入口，并支持钉住/取消钉住与零磁盘 I/O 状态导出导入。
verification:
  - cargo clippy --no-deps -p unbound-widgets --lib -- -D warnings
  - cargo nextest run -p unbound-widgets --test integration title_bar_actions
---

## 变更摘要

- 新增 `unbound_widgets::title_bar_actions` 模块并重导出至 `unbound_widgets` 根命名空间，用于替代标题栏右侧平铺堆砌按钮的旧交互：
  - 外侧仅渲染已钉住的动作图标与 `...`（更多）溢出按钮；
  - 右键外置图标通过 `TitleBarActionsState::context_menu_pin_label` 提供「钉住 / 取消钉住」菜单文案；
  - 点击 `...` 打开溢出浮层（参考 Chrome / Edge 扩展按钮交互，移除底部管理 footer），行内右侧直接提供钉住/取消钉住按钮；
  - 框架默认包含置顶、三态主题切换（`System` 电脑图标 / `Light` 太阳图标 / `Dark` 月亮图标，排除高对比度）、七语种自适应高度下拉菜单（复用 `Locale::ALL`，无搜索框）与轻量更新状态入口（不包含应用专属盾牌图标）；
  - 遵循 ADR-0062（零磁盘 I/O，仅提供 `export_pinned_ids` / `import_pinned_ids`）与 ADR-0078（单色 `FluentIcon`）。

## 接入建议

下游应用无需修改现有代码（100% 向后兼容）。如需将自定义按钮（如历史记录等）纳入标题栏溢出菜单，可使用 `TitleBarActionsConfig::default().with_extra_item(TitleBarActionItem::custom(...))`。
