---
id: 2026-12-22-view-builder-dag-table-and-bind-action-hit
kind: api-and-behavior
crates:
  - unbound-app
  - unbound-ui
adrs:
  - "0145"
  - "0062"
  - "0165"
summary: 为 bind_action 容器自动提升交互命中并记录零命中诊断，在行内文本 TextOverflow::Clip 路径剔除越界字形并补齐 text_colored_elided，并在 ViewBuilder 与 unbound-ui 门面暴露一等 dag_table / inline_badge_strip 桥接（默认 Ellipsis 省略且 A11y 保留完整原文）。
verification:
  - python3 scripts/check_focus_contract.py --self-test
  - python3 scripts/check_focus_contract.py
  - git diff --check
---

## 变更摘要

- **`unbound-app` — `bind_action` 自动命中提升与零命中诊断（#2715）**：
  - `ViewBuilder::container_dyn` 在检测到有效键位于 `bound_action_keys` 且未显式声明 `NodeFlags::POINTER_THROUGH` 时，自动提升为交互命中（沿用显式光标，缺省 `CursorKind::Pointer`）；
  - 显式 `NodeFlags::POINTER_THROUGH` 优先级严格高于自动提升，避免装饰性子容器拦断父行 hover 与点击；
  - 帧收尾阶段若某个已绑定动作键在本帧未产出任何 `HitRegion`（如“先 `container` 后 `bind_action`”错序、条件跳过或显式穿透），运行时不 panic，而是记入 `AppRuntime::unhit_bound_action_keys` 并输出 `tracing::warn!`。
- **`unbound-app` — 行内文本 `Clip` 越界字形剔除与 `text_colored_elided`（#2716）**：
  - `emit_text_inline` 在 `TextOverflow::Clip` 分支下按可见 X 边界剔除完全越界的字形 quad 与 payload，减少无谓 GPU 绘制开销，且无障碍语义树（A11y）继续保留完整原文；
  - 补齐 `ViewBuilder::text_colored_elided` 便捷方法，显式启用 `TextOverflow::Ellipsis` 省略截断。
- **`unbound-app` & `unbound-ui` — `ViewBuilder::dag_table` 与 `ViewBuilder::inline_badge_strip` 一等桥接（#2717）**：
  - 新增 `DagTableRowInput`、`DagTableSpec`、`InlineBadgeStripSpec`，并在 `WidgetSpec` 与 `unbound_ui::app` 门面完成重导出；
  - `ViewBuilder::dag_table(...)` 直接复用 `unbound_widgets::dag_table::emit_dag_table` 原语，内置冻结第 0 列泳道列、固定表头、单滚动宿主（显式 `ScrollPersistence`）、行级 hover/选中/点击命中、以及默认 `TextOverflow::Ellipsis` 省略裁剪（同时在行级 A11y `label` 中保留完整原文）；
  - `ViewBuilder::inline_badge_strip(...)` 与 `DagTableRowInput::badges` 复用 `unbound_widgets::inline_badge_strip`，无溢出时保持纯装饰零命中穿透（`NodeFlags::POINTER_THROUGH`），仅在溢出折叠时为 `+N` 胶囊发射独立子命中节点。

## 迁移步骤

1. **用一等 `ViewBuilder::dag_table` 替换手写表头与逐行拓扑绘制**：
   - 将行数据组装为 `unbound_ui::app::DagTableRowInput`（包含预计算 `DagRowLayout`、单元格文本与可选行内 `InlineBadgeItem` 列表）；
   - 调用 `vb.dag_table(key, desc, &mut state, total_rows, max_lanes, rows)`，其中 `desc` 须按 ADR-0062 显式声明 `ScrollPersistence`；
   - 无需再为每个数据列单独手写 `text_elided` 或自建第二层滚动容器，默认即开启 `TextOverflow::Ellipsis` 省略且 A11y 保留完整原文。
2. **装饰性徽标与可点击父行保持正确穿透顺序**：
   - 使用 `vb.inline_badge_strip(key, desc)` 或 `DagTableRowInput::with_badges(...)` 渲染行内标签，无需额外包裹 `POINTER_THROUGH` 容器；
   - 对使用 `vb.bind_action(key, action)` 的可点击容器，确保在调用 `vb.container(key, ...)` **之前**调用 `bind_action`，并在需要排查漏命中时读取 `rt.unhit_bound_action_keys()`。
3. **长文本渲染按需迁移至 `text_colored_elided`**：
   - 若希望超出可用宽度时显示省略号而非硬裁剪，改用 `vb.text_colored_elided(...)`；使用 `TextOverflow::Clip` 时越界字形会自动被剔除且不影响屏幕阅读器完整文本读取。
