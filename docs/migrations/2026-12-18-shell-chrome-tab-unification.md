---
id: 2026-12-18-shell-chrome-tab-unification
kind: behavioral
crates:
  - unbound-widgets
  - unbound-app
  - unbound-devtools
adrs:
  - "0024"
  - "0139"
summary: 抽取共享 ShellChrome 视觉内核统一 TabsDesc(ShellChrome) 与 WorkspaceTabStripWidget 视觉，抑制单窗格顶层聚焦蓝框，修复 WorkspaceWindowShell 丢图标与单标签/关闭钮交互态透传，升级 DevTools 顶栏至紧凑 36px ShellChrome 并修复 TabViewStyle::Standard 选中指示条 Z 序遮挡。
verification:
  - cargo fmt --check
  - just gate-check
  - cargo clippy -p unbound-widgets -p unbound-app -p unbound-devtools --all-targets -- -D warnings
  - cargo nextest run -p unbound-widgets
  - cargo nextest run -p unbound-devtools
  - cargo nextest run -p unbound-app --test integration_b workspace_window_shell
  - cargo nextest run -p unbound-app --test integration_a edge_vertical_tabs_and_workspaces
  - cargo nextest run -p unbound-app --test integration_c
---

## 变更摘要

- **`unbound-widgets` — 共享 `ShellChrome` 视觉内核与三处标签栏统一（#2171）**：
  - 新增 `shell_chrome_tabs` 视觉内核模块，统一提供 `ShellChrome` 卡片底面、左右底部 `8px` 解析外凹圆角、相邻非激活标签 `1×16px` 竖线、带 `4px` 圆角五态悬停/按压底框的 `24×24` 关闭按钮及双档顶部留白计算（`48px` 融合态维持 `10px + 38px` 零回归，`36px` 紧凑态保留 `4px + 32px`）；
  - `WorkspaceTabStripWidget`（融合态与分屏内嵌态）切换消费共享 `ShellChrome` 视觉内核，渲染前置 `16×16` `WidgetIcon`，强制融合态左侧留白不小于 `8px`，并新增 `WorkspaceTabStripWidget::with_pointer_state` 覆盖单标签卡片、关闭钮与动作钮的五态交互反馈；
  - `WorkspacePaneFrameWidget` 的聚焦外框改为受 `is_split || nesting_depth > 0` 门控，单窗格顶层保持零不透明度占位，彻底消除单窗格融合标签栏底部蓝线；
  - `TabViewStyle::Standard` 修复底部 `2px` 选中指示条被同 Z 序 `tab_active` 底板盖死的缺陷（抬升至 `desc.z.saturating_add(1)`），含图标或关闭钮时文字改左对齐并补齐 `4px` 圆角关闭钮悬停底框。
- **`unbound-app` — 工作区壳层图标与指针态透传（#2172）**：
  - `WorkspaceTabMeta` 新增 `WorkspaceTabMeta::resolved_widget_icon()`（优先 `widget_icon`，空时回退 `icon`）；
  - `WorkspaceWindowShell` 修复 `build_tab_items` 丢弃标签图标的缺陷，并扩展 `hovered`/`pressed` 态透传至单标签卡片与单标签关闭按钮，确保关闭钮热区 Z 序高于卡片本体以防误起拖。
- **`unbound-devtools` — 检查界面顶栏紧凑 `ShellChrome` 升级（#2173）**：
  - DevTools 顶栏面板条切换至 `TabViewStyle::ShellChrome` 并启用 `shell_bottom_divider(true)`，工具栏底板改为 `Token::SURFACE_SUNKEN`，标签区贴底对齐 `toolbar_rect` 保持 `36px` 零膨胀，工具栏左右补齐不贯穿激活卡片的 `1px DIVIDER`；同步更新 ADR-0024 与 ADR-0139。

## 迁移步骤

1. **采用 `WorkspaceWindowShell` 的下游应用无需改动业务代码**：直接升级 `unbound-ui` 子模块/依赖即可自动获得 `ShellChrome` 标签栏视觉、前置图标渲染、单标签与关闭钮悬停反馈及单窗格无蓝线外观。
2. **自定义紧凑标签宽度下限的下游应用建议核查自适应宽度范围**：启用 `16px` 前置图标与 `24px` 关闭按钮后，建议将自定义 `WorkspaceTabSizing::Adaptive { min_width, max_width }` 收齐至框架推荐范围（如 `100.0..=240.0`），避免窄标签下图标与标题过于拥挤。
