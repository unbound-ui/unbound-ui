---
id: 2026-12-18-fluent2-selection-indicator
kind: behavior-change
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0127
  - ADR-0142
summary: 新增 Fluent 2 左侧选中指示条共享原语模块（selection_indicator）与输入下拉指示条发射函数（emit_input_dropdown_row_highlight_with_indicator），统一全仓纵向选择/下拉/搜索/命令/数据列表为 3×16px（r=1.5）Token::PRIMARY 恒定槽位胶囊条与 Token::NAV_SELECTED 选中底色，禁止纯鼠标悬停点亮主题色竖条并消除文本水平跳动。
verification:
  - pengj-templates-cli gate check
  - cargo fmt --all -- --check
  - cargo check -p unbound-widgets -p unbound-app --lib --tests
  - cargo nextest run -p unbound-widgets -E 'test(selection_indicator) | test(tab_actions_flyout) | test(stable_shape) | test(fluent_conformance) | test(control_sizing_contract)'
  - cargo nextest run -p unbound-app --test integration_c -E 'test(settings_and_select)'
---

## 变更摘要

- **`unbound-widgets` — 新增 `selection_indicator` 共享原语模块**：
  - 新增 `pub mod selection_indicator` 并在 `unbound_widgets` 根模块重导出 `SelectionIndicatorState`、`selection_indicator_height`、`selection_indicator_rect`、`selection_indicator_rect_at`、`selection_indicator_primitive`、`selection_indicator_primitive_at`、`push_selection_indicator`、`push_selection_indicator_at` 及几何/不透明度常量（宽 `3.0px`、标准高 `16.0px`、按压微缩高 `10.0px`、圆角 `1.5px`、默认左内边距 `2.0px`、不透明度 `1.0 / 0.30 / 0.0`）。
  - 所有接入消费方通过共享原语发射恒定 1 个 `GpuPrimitiveInstance` 槽位（Stable Shape），仅以不透明度控制显隐，确保全仓 24 态图元数恒定。
- **`unbound-widgets` — 新增 `emit_input_dropdown_row_highlight_with_indicator` 与显现语义收敛**：
  - `input_dropdown` 新增 `emit_input_dropdown_row_highlight_with_indicator`，同时 `emit_input_dropdown_row_highlight` 移除纯鼠标悬停（`hovered`）点亮主题色竖条的旧行为：纯鼠标悬停在非选中行上仅铺设 `Token::HOVER` 浅底，不再点亮左侧主题色指示条。
  - 有持久选中值的控件（`Select`、`Combobox`、`Menu(item.selected)`、`ListBox`、`AddressBar` 面包屑、`TreeTable`、`GenericDataTable`、`PropertyGrid`、`WorkspaceSpacesFlyout`）将指示条锚定在持久选中项；无持久选中值的瞬态列表（`SearchBox`、`AutoComplete`、`AddressBar` 编辑态历史、`CommandPalette`、`TabActionsFlyout`）将指示条锚定在当前活动高亮项（`highlighted`），绝不同时点亮两条 `Token::PRIMARY` 竖条。
  - 全量纵向选择/建议/历史/命令列表的选中/高亮行底色统一收敛为 `Token::NAV_SELECTED` + `Token::TEXT_PRIMARY` 主文字色；`ButtonDesc` 与 `ergonomics` 在开启 `show_selection_indicator` 时按 `label_inset.max(SELECTION_INDICATOR_MIN_TEXT_INSET)` 保持恒定左缩进，消除选中态切换时的横向跳动。
- **`unbound-app` — `Select` 宿主弹层与工作区浮层同步接入**：
  - `unbound-app` 托管 `Select` 弹层与工作区空间浮层同步切换至共享选中指示条原语与 `Token::NAV_SELECTED` 底色。

## 迁移步骤

1. **对下游应用零破坏**：所有新增符号均为增量导出，既有公开结构体与方法签名保持向后兼容，下游业务代码无需修改即可升级。
2. **自定义下拉行绘制适配（可选）**：若自定义控件此前依赖 `emit_input_dropdown_row_highlight` 在纯鼠标悬停时点亮左侧竖条，请确认该行为已按 Fluent 2 规范收敛为仅选中/高亮项显示；如需自定义指示条状态，可改用 `emit_input_dropdown_row_highlight_with_indicator` 或直接调用 `push_selection_indicator`。
3. **测试断言适配（最小影响面）**：仅当下游单测硬编码了特定列表/下拉控件的底层图元数量，或断言旧选中底色（如 `Token::PRIMARY_SOFT` / `Token::SELECTION`）时，需同步更新为恒定槽位计数与 `Token::NAV_SELECTED`。
