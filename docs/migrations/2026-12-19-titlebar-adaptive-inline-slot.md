---
id: 2026-12-19-titlebar-adaptive-inline-slot
kind: additive-api
crates:
  - unbound-widgets
  - unbound-app
summary: 为融合标题栏新增 TitleBarInlineSlotSpec 与 compute_fused_title_bar_layout_with_inline_slot，在 FusedTitleBarLayout 增加 inline_slot_rect: Option<Rect>，并在 WorkspaceShell 暴露跨帧停靠状态接口；保留原 compute_fused_title_bar_layout 签名向后兼容。
verification:
  - 若下游代码存在对 FusedTitleBarLayout 的字面量构造或详尽解构，补充 inline_slot_rect 字段（或使用 .. 忽略）。
  - 需要启用顶栏自适应搜索框等配件的宿主调用 WorkspaceShell::set_title_bar_inline_slot_spec 并读取 title_bar_inline_slot_rect / is_title_bar_inline_slot_docked。
---

## 变更摘要

- 新增 `TitleBarInlineSlotSpec`（`min_width`、`preferred_width`、`height`、`enter_buffer`、`horizontal_gap`、`right_reserved_width`、`was_docked`），用于描述标题栏自适应内联槽位尺寸与迟滞参数。
- 新增 `compute_fused_title_bar_layout_with_inline_slot`，并在 `FusedTitleBarLayout` 上追加 `pub inline_slot_rect: Option<Rect>`；原有 `compute_fused_title_bar_layout` 签名保持不变（内部委托并传入 `None`）。
- 严格遵循单向测量与双阈值迟滞规则：先独立计算 `tab_strip` 占用右沿，再扣除 `TITLE_BAR_MIN_DRAG_WIDTH`（`48.0dp`）与右侧保留区裁决停靠，保持 `tab_strip`、`drag_strip_rect`、`inline_slot_rect` 与 `caption_buttons_rect` 两两零重叠。
- 在 `WorkspaceShell` 新增 `set_title_bar_inline_slot_spec`、`title_bar_inline_slot_rect` 与 `is_title_bar_inline_slot_docked`，自动跨帧记忆停靠状态。
