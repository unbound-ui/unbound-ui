---
id: 2026-12-19-titlebar-centered-inline-slot
kind: additive-api
crates:
  - unbound-widgets
  - unbound-app
summary: 为 TitleBarInlineSlotSpec 新增默认 false 的 center_in_bar 开关及对称居中布局裁决（入场阈值 min_w + enter_buf、维持阈值 min_w），并在 TitleBarSlots 新增显式 center_in_window 整窗绝对居中插槽（外层全宽透明壳不挂载 shield 以保持拖拽/双击穿透）。
verification:
  - 既有默认行为（center_in_bar = false 与 TitleBarSlots::center）完全保持向后兼容，无破坏性变更。
  - 需要相对整窗水平居中的融合标题栏宿主启用 TitleBarInlineSlotSpec::with_center_in_bar(true)，并改用 TitleBarSlots::center_in_window 渲染停靠内容。
---

## 变更摘要

- `unbound-widgets`: 在 `TitleBarInlineSlotSpec` 新增 `pub center_in_bar: bool`（默认 `false`）与 `.with_center_in_bar(bool)` builder 方法。
  - 开启后严格按整栏中轴 `bar_center_x = bar_rect.origin.x + total_w * 0.5` 计算左右对称净空（`left_limit = drag_start_x + required_min_drag.max(gap)`、`right_limit = right_edge - gap`），`centered_available = 2.0 * (bar_center_x - left_limit).max(0.0).min((right_limit - bar_center_x).max(0.0))`。
  - 入场阈值采用 `min_w + enter_buf`，停靠维持阈值采用 `min_w`；无法对称居中时严格返回 `None`（绝不偏左或偏右夹逼）。
  - 停靠时 `slot_w = centered_available.min(preferred_w).max(min_w)`、`slot_x = bar_center_x - slot_w * 0.5`，保持 `tab_strip`、`drag_strip_rect`、`inline_slot_rect` 与 `caption_buttons_rect` 两两零重叠。
- `unbound-app`: 在 `TitleBarSlots` 新增 `pub center_in_window: Option<TitleBarSlot<'a>>` 与 `.center_in_window(...)` builder 方法；保留 `TitleBarSlots::center` 原有 flex 流式语义。
  - `title_bar_custom` 对 `center_in_window` 使用绝对定位全宽居中容器渲染，外层全宽透明壳**不挂载** `attach_title_bar_slot_shield`，确保两侧空白区域的鼠标拖拽、双击最大化与系统菜单穿透到底层 `TitleBarChrome`；仅在实际紧缩内容容器上挂载 shield。
