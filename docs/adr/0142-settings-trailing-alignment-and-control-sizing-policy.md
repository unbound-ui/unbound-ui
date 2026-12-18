# ADR-0142: 设置布局容器统一 `45px` 右对齐与全框架通用控件族尺寸契约

- **状态**：部分修订（Partially Superseded，2026-12-19 `#2264`）—— §2.1「设置布局容器统一 `45px` 右对齐与 `SettingsTrailingAlignment` 覆写枚举」已移除；§2.2–§2.4 控件宽度优先级、设置右侧槽位语义标准宽与通用控件族尺寸契约继续生效
- **日期**：2026-12-17（2026-12-19 修订）
- **关联工单**：`#2135`（子工单 `#2136`、`#2137`、`#2138`），`#2264`
- **关联 ADR**：
  - **修订与演进**：`ADR-0079`（模块化 Win11 设置系统 —— 修订 Phase 1 右侧 `28px` 双基线条款：进入设置布局容器后的 Standard 密度卡片统一对齐 `45px` 右基线，容器外独立卡片保留 `17px`）
  - **延续与协同**：`ADR-0138`（统一声明式设置系统与 `ControlSpec` 表单映射）、`ADR-0126`（统一浮层 `ZBand` 与防越界定位契约）

---

## 1. 背景与动机

在设置页面中同时混排普通设置卡（`SettingsCard` / `SettingsListItemCard`）与可折叠设置卡（`SettingsExpander`）或钻入卡（`drill_in_card`）时，原有 `ADR-0079` Phase 1 规则仅按 `in_expander` 或是否带尾随箭头分叉右侧内边距，导致两类突出的视觉与布局缺陷：

1. **混排设置卡右侧 `28px` 锯齿错位**：普通设置卡右侧控件贴齐 `SETTINGS_TRAILING_INSET (17.0px)`，而同列中的折叠卡头部控件、展开子行与钻入卡控件因预留 `32×32px` 箭头区与 `4px` 间隙落在 `SETTINGS_TRAILING_EXPANDER_INSET (45.0px)`，形成明显的 `28px` 垂直锯齿。
2. **下拉菜单字节数误判与控件宽度策略分裂**：
   - `SelectDesc::intrinsic_size` 此前按 `s.len()`（UTF-8 字节数）挑选最长选项，在中英文混排或宽窄字形下会选错最长文本，且缺少宽度上限；
   - `SelectDesc` 与 `ComboboxDesc` 的显式宽度此前与内容宽度 `.max()` 合并，导致外部显式窄宽被内容撑破，且弹层宽度死锁触发器宽度，触发器收窄后弹层选项随之被截断；
   - `ComboboxDesc` 默认高度为 `34.0px`，偏离通用表单输入行高 `INPUT_HEIGHT (32.0px)`；
   - `TextInputDesc` 与 `ReadOnlyInputDesc` 在未设外部宽时随当前文本动态撑宽，输入时引发布局抖动（违背 Zero Layout Shift 红线）；
   - 设置卡片右侧槽位缺少统一的语义标准宽度令牌，同卡片组内不同下拉框/输入框左缘参差不齐。

由于本次架构演进同时确立了**设置布局容器作用域统一对齐机制**与**全框架通用控件族三类尺寸契约**（超出 `ADR-0079` 纯设置系统边界），因此独立设立 `ADR-0142` 并在 `ADR-0079` Phase 1 处建立双向演进标注。

---

## 2. 核心架构决策

### 2.1 设置布局容器作用域统一 `45px` 右对齐（已于 2026-12-19 `#2264` 撤销）

> **修订说明**：混排普通设置卡与少量折叠卡时，统一左移 `28px` 至 `45px` 会导致普通卡右侧出现明显空隙。现已恢复 `ADR-0079` 原始双基线规则：普通 `SettingsCard` / `SettingsListItemCard` / `custom_row` 在 Standard 密度宽屏下统一保持 `SETTINGS_TRAILING_INSET (17.0px)`；仅 `SettingsExpander` 头部、`drill_in_card` 与展开子行（`in_expander`）保持 `SETTINGS_TRAILING_EXPANDER_INSET (45.0px)`；`SettingsTrailingAlignment` 覆写枚举及容器作用域状态已物理移除。

1. **容器作用域自动传播（`unbound-app`）**：
   - 在 `ViewBuilder` 维护设置布局容器作用域状态（`settings_container_depth`）与对齐覆写状态（`settings_trailing_alignment_override`）。
   - 凡进入 `SettingsPage`、`SettingsSection`、`SettingsCardGroup`（含 `reorderable`）作用域内的 **Standard 密度**设置卡片，自动启用统一右侧基线 **`SETTINGS_TRAILING_EXPANDER_INSET (45.0px)`**。
   - 全成员覆盖：容器内普通 `SettingsCard`（`card` / `toggle_card` / `card_surface` / `custom_row` / `full_width_card`）、`SettingsListItemCard`、`SettingsExpander` 头部内联控件与展开子行、`drill_in_card` 右侧控件右缘严格落在同一垂直线 `card_right - 45.0px`。
2. **独立卡片、紧凑密度与窄屏回流边界**：
   - 容器外独立调用的 `SettingsCard` / `SettingsListItemCard` 保持 **`SETTINGS_TRAILING_INSET (17.0px)`**；
   - `SettingsCardDensity::Compact`（如紧凑设置弹窗）与 `< 440px` 窄屏回流（控件折行至标题下方）保持 **`16.0px`**。
3. **显式覆盖逃生口（`SettingsTrailingAlignment`）**：
   - 公开枚举 `SettingsTrailingAlignment::{Inherit, Unified45, Standalone17}`（默认 `Inherit`），支持在 `ViewBuilder`、`SettingsPage`、`SettingsSection`、`SettingsCardGroup`、`SettingsCard` 与 `SettingsListItemCard` 粒度按需覆写，满足极少数特例布局。

### 2.2 四层严格宽度优先级与设置右侧槽位语义标准宽

全框架确立严格自上而下的**四层宽度优先级**：

1. **外部布局显式宽度**（`Dim::px` / `Dim::percent` / `flex_grow`）
2. **描述符显式宽度**（`with_width` / `rect.width() > 0.0`）
3. **设置卡片右侧槽位语义标准宽**（仅在设置右侧槽位作用域内且前两层未指定时生效）
4. **控件通用内置尺寸策略**（`UiWidget::intrinsic_size`）

- **显式宽度不可被内容撑破**：第 1/2 层显式宽度不再与内容宽 `.max()` 合并；触发器或输入区文本超宽时统一执行省略号（`…`）裁剪或水平滚动，严禁溢出边框或压盖右侧下拉箭头。
- **设置槽位语义标准宽令牌（`unbound-theme::typography::geometry`）**：
  - `SETTINGS_SELECT_WIDTH = 200.0`（适用于设置右侧槽位 `SelectDesc` / `ComboboxDesc`）
  - `SETTINGS_SLIDER_WIDTH = 180.0`（适用于设置右侧槽位水平 `SliderDesc`）
  - `SETTINGS_INPUT_WIDTH = 200.0`（适用于设置右侧槽位 `TextInputDesc`）
  - `SETTINGS_BUTTON_MIN_WIDTH = 90.0`（适用于设置右侧槽位带文案 `ButtonDesc` 最小宽下限）
- **作用域不污染原则**：槽位标准宽仅作用于设置卡片右侧控件槽位（`apply_settings_trailing_slot_width`），不污染 `full_width_card` 第二行全宽槽位、外部显式宽与左侧标题省略能力（`text_col_grow_clipped`）。

### 2.3 全框架通用 UI 控件族三类尺寸契约（`unbound-widgets`）

1. **编辑 / 数值 / 只读容器型（`TextInputDesc`、`ReadOnlyInputDesc`、`NumberInputDesc`、`SliderDesc`）**：
   - 宽度严禁随当前值或输入文本动态变化，彻底遵守 Zero Layout Shift；
   - 固定默认宽基准：`TextInputDesc = 200.0`、`ReadOnlyInputDesc = 220.0`、`NumberInputDesc = 120.0`、`SliderDesc = 160.0`；
   - 默认高度统一对齐 `INPUT_HEIGHT (32.0)`（带标签滑块维持 `44.0`）。
2. **离散选项型（`SelectDesc`、`ComboboxDesc`、`SwitchDesc`）**：
   - `SelectDesc` 与 `ComboboxDesc` 废除 UTF-8 字节长度判定，遍历全部候选项与占位符调用真实文本测量（`measure_line`）取 `f32::max`，通用默认采用 **`FitLongestClamped [140.0, 260.0]`**，严禁按当前选中项动态缩放；
   - `ComboboxDesc` 默认高度修正为 `INPUT_HEIGHT (32.0)`（消除旧 `34.0` 偏差），并与 `SelectDesc` 共享触发器文本省略（预留右侧箭头安全区）与弹层宽解耦模型；
   - `SwitchDesc` 维持对 `on_label` 与 `off_label` 预先取 `f32::max` 的稳定宽度策略。
3. **动作按钮型（`ButtonDesc`、`ToggleButtonDesc`、`SplitButtonDesc`）**：
   - 保持内容自适应与最小宽下限，由外部容器或设置槽位按需施加最小宽/固定宽约束。

### 2.4 `Select` / `Combobox` 弹层宽解耦与靠右防越界

- 弹出菜单宽度独立计算为：
  `popup_w = trigger_w.max(longest_option_measured + popup_chrome_x).min(viewport_safe_w)`
- 为不接收 `TextCtx` 的既有弹层几何接口补充带实测宽度的传递路径（如 `menu_with_measured_width` / `popup_size_with_measured_width`），同时保留无 `TextCtx` 纯几何单测路径向后兼容；
- 当弹层宽于触发器且向右延展会越出视口安全边距（例如设置页右侧 `45px` 处）时，优先**右缘对齐触发器右缘向左延展**，并受视口左右安全边距钳制，确保完整展示长选项且绝不越界。

---

## 3. 硬约束与不变量

1. **Zero Layout Shift 不变量**：`Select` / `Combobox` / `Switch` 切换任意选项前后，以及未设外部宽的 `TextInput` / `ReadOnlyInput` 输入任意长度文本前后，控件宽度变化严格为 `0.0px`。
2. **单基线对齐不变量**：Standard 密度宽屏（`>= 440px`）设置布局容器内，全部设置卡片与折叠/钻入卡右侧控件右缘严格落在 `card_right - 45.0`；容器外独立卡保持 `17.0`；`Compact` 密度与 `< 440px` 窄屏回流保持 `16.0`。
3. **显式宽度优先不变量**：外部布局显式宽与描述符显式宽绝不被内容撑破，超宽文本必须省略且不压盖下拉箭头。
4. **弹层防越界与完整性不变量**：`trigger_w <= popup_w <= viewport_safe_w`，靠右触发优先向左延展不得越出视口右缘。
5. **高度对齐不变量**：`Select`、`Combobox`、`TextInput`、`NumberInput`、`ReadOnlyInput` 默认高度统一为 `INPUT_HEIGHT (32.0)`。

---

## 4. 已否决替代方案

- **保留容器内 `17px / 45px` 双基线**：混排设置页出现明显 `28px` 锯齿错位，违背同列视觉统一原则。
- **按当前选中项动态缩放 `Select` 宽度**：切换选项引发整行抖动，破坏 Zero Layout Shift。
- **同 `SettingsCardGroup` 跨行两遍布局联动最大下拉宽**：引入跨行状态耦合与两遍测量复杂度，且在折叠卡展开/收起时会造成同组其他卡片宽度跳变。
- **设置槽位仅使用通用 `[140, 260]` 钳制而不设语义标准宽**：同组短选项与长选项下拉框左缘依然参差不齐。
- **仅追加为 `ADR-0079` Phase 8**：本次同时确立了全框架通用控件族尺寸契约，独立成文 `ADR-0142` 并双向标注 `ADR-0079` 职责边界更清晰。

---

## 5. 后果与治理同步

- **正面**：所有消费 `SettingsPage` / `SettingsSection` / `SettingsCardGroup` 的内置设置页、声明式设置与下游业务设置页自动获得统一 `45px` 右对齐与整齐的右侧控件标准宽；`Select` / `Combobox` / `TextInput` / `ReadOnlyInput` 在全框架范围内获得零抖动、准确测宽与防越界弹层行为。
- **同 PR 文档与门禁同步**：双向修订 `ADR-0079`，更新 `GLOSSARY.md`、`win11-settings-design` 与 `fluent-control-design` 技能真源，并登记迁移账本条目 `docs/migrations/2026-12-17-settings-trailing-alignment-and-control-sizing-policy.md`。
