---
id: 2026-12-26-rich-text-line-non-interactive-default
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
summary: 收紧 `RichTextLineDesc` 默认契约为非交互纯展示（`selectable: false`，`emit_rich_text_line` 输出 `hit: None`），新增显式 `.with_selectable(bool)` 开关，并让 `ViewBuilder::rich_text_line` 与延迟发射管线尊重 `NodeFlags::POINTER_THROUGH`。
verification:
  - cargo nextest run -p unbound-widgets -E 'test(rich_text_line)'
  - cargo nextest run -p unbound-app --lib --tests -E 'test(rich_text)'
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`RichTextLineDesc` 默认非交互化（Pit of Success）**：
  - `RichTextLineDesc::new` 与 `RichTextLineDesc::wrapped` 默认 `selectable = false`，`emit_rich_text_line` 默认输出 `hit: None`，不再无条件发射 `CONTROL_LAYER` + `CursorKind::Text` 命中区，避免卡片/导航项内的彩色单行文案抢走父级 hover 态并意外显示 I-beam 光标。
  - 新增显式构建方法 `RichTextLineDesc::with_selectable(bool)`，仅在 `selectable == true` 时发射 `CursorKind::Text` 命中区。
- **`NodeFlags::POINTER_THROUGH` 穿透尊重**：
  - `ViewBuilder::rich_text_line`（及 `rich_text_spans` / `rich_text_spans_wrapped` / `rich_text_line_mono`）与 `layout_pending::text::emit_rich_text_line` 均检查当前节点与祖先链上的 `NodeFlags::POINTER_THROUGH`（以及 Tooltip 纯展示浮层上下文）；只要命中穿透标记，即便 `selectable == true` 也不发射阻断性命中区。

## 迁移步骤

- **纯展示/标签/状态文案**：无需修改，升级后自动变为非交互展示，不再抢占父容器 hover 与光标。
- **需要文本选区或 I-beam 光标的调用点**（如独立可选中代码行或选区测试）：在构造 `RichTextLineDesc` 时显式链式调用 `.with_selectable(true)`。
