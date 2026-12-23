---
id: 2026-12-23-devtools-drag-and-tabs-overflow
kind: new-system
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - "0148"
  - "0165"
summary: 为 DevTools 独立/停靠态补齐顶部工具栏空白区拖拽窗口移动（排除按钮/标签热区），并为 TabsDesc 补齐 opt-in 的左端常驻标签列表下拉入口与溢出左右滚动按钮及 AppContext 请求通道。
verification:
  - python3 scripts/check_focus_contract.py --self-test
  - python3 scripts/check_focus_contract.py
  - python3 scripts/check_no_dot_stamping.py
  - python3 scripts/check_visual_coverage.py
---

## 变更摘要

- **`unbound-app` — DevTools 工具栏空白区拖拽（#2739）**：
  - 独立窗口（Undocked）模式下，左键按下 DevTools 顶部工具栏空白区域时自动标记 `pending_devtools_window_drag`，由窗口宿主在 `window_runner` 与 `multi_window` 中触发平台原生 `window.drag_window()`；
  - 停靠（Docked）模式下，当工具栏位于宿主窗口顶部边缘（`toolbar_rect.origin.y <= 1.0`）且左键按下空白区时，清掉面板吞没标志并派发 `WindowCommand::StartDrag`，使无边框宿主窗口也可直接通过 DevTools 顶部空白条拖拽；
  - 所有工具栏交互控件（关闭、检视器、折叠/停靠/独立、标签按钮等）优先命中，拖拽热区严格限定于工具栏空白区。
- **`unbound-widgets` & `unbound-app` — `TabsDesc` 溢出左右滚动按钮与左端常驻下拉入口（#2740）**：
  - `TabsDesc` 新增两个默认关闭（opt-in）的构建器开关：`with_show_tab_list_button(bool)`（最左端 28px 常驻下拉按钮）与 `with_overflow_scroll_buttons(bool)`（溢出时两侧 24px `<` / `>` 滚动按钮）；
  - 新增 `TAB_LIST_BUTTON_WIDTH`（28.0）、`TAB_SCROLL_BUTTON_WIDTH`（24.0）以及基于 ADR-0165 `derive_item_id` 派生的稳定子命中节点 `tab_list_dropdown_node`、`tab_scroll_left_node`、`tab_scroll_right_node`；
  - `TabViewEvent` 新增 `TabListDropdownClicked`、`ScrollLeftClicked`、`ScrollRightClicked`；运行时自动处理左右滚动步进，并通过 `AppContext::take_tab_list_dropdown_request(tabs_id)` 将左端下拉按钮点击暴露给应用层弹出完整标签列表。

## 迁移步骤

1. **窗口级 `TabsDesc` 启用左端标签列表下拉入口与溢出左右滚动箭头**：
   - 在标题栏或分屏使用的 `TabsDesc` 上链式调用 `.with_show_tab_list_button(true).with_overflow_scroll_buttons(true)`；
   - 在应用事件循环中消费 `ctx.take_tab_list_dropdown_request(tabs_id)`，返回 `Some(anchor_rect)` 时按锚点弹出全量标签列表菜单或 Flyout；
   - 若应用自行计算融合标题栏中的标签条宽度，请为左端下拉按钮（`28px`）与溢出滚动按钮留出与布局一致的宽度余量。
2. **DevTools 标题栏拖拽**：
   - 无需应用层额外接线，升级后独立与停靠态 DevTools 工具栏空白区均自动支持左键拖拽移动窗口。
