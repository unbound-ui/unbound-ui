# ADR-0149：InputDropdown 密度分档、排版防碰撞与页脚单一真相源

**Status**: accepted

**Related**: [ADR-0064（通用搜索框组件 SearchBox 与统一检索引擎 SearchMatcher 契约）](0064-unified-search-box-and-search-matcher.md)、[ADR-0114（统一声明式设置中心与扩展架构）](0114-unified-declarative-settings-center-and-extension-architecture.md)

## Context

`InputDropdown` 作为 `AddressBar`、`SearchBox`、`Menu`、`unbound-settings` 全局搜索与后续命令面板共用的 Win11 Fluent 2 下拉浮层底座，在实际运行中暴露出三类排版与配置缺陷：

1. **主副文本碰撞与中文宽度失真**：`emit_input_dropdown_with_shaper` 未对主标题做宽度预算与省略截断，且右侧 `trailing_text` 仅按 `chars().count() * 7.0` 估算宽度（12px 中文字符实际接近 12px 宽），导致在较窄的搜索框下拉中出现右侧分类名被裁切、左侧长标题直接覆盖右侧文本的重叠缺陷。
2. **行高亮与指示条硬编码**：`emit_input_dropdown_row_highlight` 直接读取模块常量 `INPUT_DROPDOWN_ROW_RADIUS`、`INPUT_DROPDOWN_INDICATOR_HEIGHT` 与固定 `2.0px` 偏移，未联动 `InputDropdownStyle` 的圆角、行水平留白与指示条偏移，导致胶囊底板贴边且难以适配窄/宽两种密度场景。
3. **跨场景密度需求分叉**：地址栏路径联想与内联过滤需要紧凑高信息密度，而设置搜索、命令面板与全局 Ctrl+K 搜索需要贴近 Win11 设置的舒展行高与外框呼吸感；同时需要确保所有浮层继续统一复用原生 `InputDropdownFooter`，不另起重复底栏实现。

## Decision

1. **引入 `InputDropdownDensity` 双预设与样式字段扩展**：
   - 在 `unbound-widgets::input_dropdown` 新增 `InputDropdownDensity::{Compact, Comfortable}`：
     - `Compact`（窄版）：行高 `32.0px`、外框内边距 `4.0px`、行水平 inset `2.0px`、内容左右留白 `10.0px`、主副文本间距 `12.0px`、指示条偏移 `2.0px`、正文字号 `13.5px` —— 用于地址栏路径联想、面包屑下拉与内联过滤。
     - `Comfortable`（宽版）：行高 `40.0px`、外框内边距 `6.0px`、行水平 inset `4.0px`、内容左右留白 `12.0px`、主副文本间距 `16.0px`、指示条偏移 `3.0px`、正文字号 `14.0px` —— 用于设置全局搜索、命令面板与 Ctrl+K 浮层。
   - 在 `InputDropdownStyle` 扩展 `row_inset_x`、`content_padding_x`、`trailing_gap`、`indicator_offset_x`，并提供 `compact()`、`comfortable()`、`from_density()` 及 `InputDropdownDesc::with_density(...)`，保留逐字段覆写能力。
2. **真实测量 + 主副文本防碰撞省略**：
   - 右侧 `trailing_text` 改为经 `shape` + `glyphs_visual_bounds` 计算真实宽度，并封顶至行内可用宽度的 `42%`，超出时使用 `ellipsize_text_with_measurer` 尾部省略。
   - 左侧主标题按 `trailing_left - trailing_gap - text_left`（无 `trailing_text` 时为 `row_inner_right - text_left`）执行 `ellipsize_text_with_measurer` 尾部省略，保证主副文本永不重叠且永不越出 `row_rect`。
3. **样式驱动的行高亮发射**：
   - 新增 `emit_input_dropdown_row_highlight_styled`，消费 `InputDropdownStyle` 的圆角、指示条宽高/圆角/偏移；原 `emit_input_dropdown_row_highlight` 保留兼容签名并委托默认样式实现。
4. **页脚单一真相源**：
   - 所有搜索、设置搜索、地址栏与命令面板浮层统一复用原生 `InputDropdownFooter`（含快捷键收敛至悬停弹层的既定契约），严禁在宿主应用内手写重复底栏组件。

## Consequences

- `unbound-settings` 全局搜索切至 `InputDropdownDensity::Comfortable`，消除中文分类标签裁切、主副文本碰撞与行高亮贴边问题。
- `AddressBar` 等高频紧凑下拉可继续保持 `Compact` 密度且零破坏兼容。
- 后续 `dunting` 命令面板改造可直接对齐本契约与 `InputDropdownFooter`，无需维护分叉的下拉或底栏样式。
