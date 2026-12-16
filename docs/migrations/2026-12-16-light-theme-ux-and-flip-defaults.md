---
id: 2026-12-16-light-theme-ux-and-flip-defaults
kind: behavior
crates:
  - unbound-anim
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0101
  - ADR-0128
  - ADR-0129
  - ADR-0132
summary: 浅色透明云母视觉打磨与默认行为收敛：FLIP 默认关闭尺寸缩放插值、菜单/下拉快捷键默认纯弱文本（KbdVariant::Plain）、ShellChrome 标签底线默认隐藏、WindowOverlay 默认外部点击透传，并新增共享 TabStripAction 组件族。
verification:
  - cargo check --workspace --tests
  - 核查使用 LayoutTransitionConfig::new() / LayoutTransitionOptions::default() 的站点：若依赖尺寸缩放插值，显式调用 .with_size_interpolation(true)。
  - 核查自定义常驻浮层与带 Tooltip 按钮的首击交互，确保非轻关闭悬浮栏使用 OverlayEntry::floating_chrome 或 window_overlay。
---

## 变更摘要

- **FLIP 尺寸缩放默认关闭（ADR-0129）**：`LayoutTransitionOptions::default()` 与 `LayoutTransitionConfig::new()` 的 `enable_size_interpolation` 默认值由 `true` 改为 `false`，避免容器高度变化时触发 `scale_y` 文本/圆角拉伸；同时 `SettingsExpanderAnimState` 在活跃展开/折叠与落位尾帧自动向包裹它的 `LayoutTransitionScope` 注入互斥抑制信号，且首帧测量期以 `0px` 裁切壳避免全展跳变。
- **菜单快捷键纯弱文本默认样式（ADR-0101）**：新增 `KbdVariant::Plain` 并设为 `Menu` / `ContextMenu` / `SplitMenuFlyoutItem` / `InputDropdown` 的默认样式；`KbdVariant::Subtle` 与 `KbdVariant::Outline` 移除 3D 唇边，改用 `Token::CONTROL_STROKE` 细描边。
- **壳层标签底线与组件化操作按钮（ADR-0132）**：`TabsDesc`（`TabViewStyle::ShellChrome`）新增 `shell_bottom_divider`（默认 `false`）；新增共享 `TabStripAction` 与 `tab_strip_actions` 原语统一水平/垂直标签栏操作按钮圆角（4px）与分隔线间隙（2px）。
- **Tooltip 轻关闭与常驻浮层首击透传**：`OverlayEntry::window_overlay` 默认 `pass_through_outside_pointer = true`；`OverlayStack::peek_outside_cascade` / `close_outside_cascade_result` 仅关闭 `Tooltip` 时不再消费底层指针按下事件。
- **浅色透明云母控件底边残差校准（ADR-0128）**：基础控件底边高光/阴影统一采用残差透明度，按钮按下态撤销底边抬升线。

## 迁移步骤

1. **如需显式保留 FLIP 尺寸缩放插值**：
   在构造 `LayoutTransitionConfig::new()` 或 `LayoutTransitionOptions::default()` 时显式追加 `.with_size_interpolation(true)`。
2. **如需在 `TabViewStyle::ShellChrome` 中保留标签栏底部分隔线**：
   在 `TabsDesc` 上显式调用 `.with_shell_bottom_divider(true)`。
3. **如业务侧将常驻悬浮工具条声明为 `OverlayEntry::popover`**：
   迁移至 `OverlayEntry::floating_chrome`（或 `OverlayEntry::window_overlay`），避免外部点击被轻关闭拦截。
