---
id: 2026-12-17-settings-trailing-alignment-and-control-sizing-policy
kind: behavior-change
crates:
  - unbound-theme
  - unbound-widgets
  - unbound-app
  - unbound-settings
adrs:
  - ADR-0142
  - ADR-0079
summary: 落地设置布局容器内 Standard 密度卡片统一 45px 右侧对齐（独立卡片保留 17px，新增 SettingsTrailingAlignment 覆写枚举）、设置右侧槽位语义标准宽令牌（200/180/200/min 90px），以及全框架三类通用控件族尺寸契约（Select/Combobox 实测宽 FitLongestClamped [140, 260]、弹层解耦防越界、Combobox 32px 高度校正与 TextInput/ReadOnlyInput 固定默认宽）。
verification:
  - 确认下游业务设置页（进入 SettingsPage / SettingsSection / SettingsCardGroup）中未手写冗余固定宽度的 Select/Slider/TextInput 已自然对齐 45px 右基线并收敛至标准槽位宽；若极少数独立或特殊卡片需保持 17px，显式传入 SettingsTrailingAlignment::Standalone17。
  - 确认下游既有单测中针对设置容器内普通卡片或列表项卡片右内边距（原 17.0px）以及 Select/Combobox/TextInput/ReadOnlyInput 默认尺寸的断言已同步迁移至 ADR-0142 契约。
  - 确认下游若自定义或包装了 Select/Combobox 弹层定位逻辑，已适配触发器宽度与弹层实测宽度解耦及靠右触发向左延展防越界行为。
---

## 变更摘要

- **`unbound-theme` 设置右侧槽位宽度令牌（#2136）**：
  - 在 `unbound_theme::typography::geometry` 新增并单测锁定四项槽位宽度令牌：
    - `SETTINGS_SELECT_WIDTH = 200.0`
    - `SETTINGS_SLIDER_WIDTH = 180.0`
    - `SETTINGS_INPUT_WIDTH = 200.0`
    - `SETTINGS_BUTTON_MIN_WIDTH = 90.0`
- **`unbound-widgets` 全框架三类通用控件族尺寸契约（#2136）**：
  - 确立「外部布局显式宽 > 描述符显式宽 > 设置右侧槽位默认标准宽 > 控件通用内置策略」四层优先级，显式窄宽不再被 `intrinsic_size` 的 `.max()` 撑破，超宽触发器文本统一走省略号（`…`）裁剪且预留下拉箭头安全区。
  - `SelectDesc` 与 `ComboboxDesc` 废除 UTF-8 字节长度（`s.len()`）选最长项缺陷，改为全量候选实测宽 `FitLongestClamped [140.0, 260.0]`；弹层宽度与触发器解耦（`max(trigger_w, longest_option_measured + popup_chrome_x).min(viewport_safe_w)`）并在靠右触发向右越界时优先右缘对齐触发器向左延展。
  - `ComboboxDesc` 默认高度修正为 `INPUT_HEIGHT (32.0)`（原 `34.0`）。
  - `TextInputDesc` 默认固定宽 `200.0`、`ReadOnlyInputDesc` 默认固定宽 `220.0`，消除未设外部宽时随输入内容动态撑宽造成的布局抖动。
- **`unbound-app` 设置布局容器统一 `45px` 右对齐与槽位宽度注入（#2137）**：
  - 进入 `SettingsPage` / `SettingsSection` / `SettingsCardGroup`（含 `reorderable`）作用域的 Standard 密度 `SettingsCard` 与 `SettingsListItemCard` 自动统一对齐至 `SETTINGS_TRAILING_EXPANDER_INSET (45.0)`，与 `SettingsExpander` 头部、展开子行及 `drill_in_card` 构成单一垂直右基线。
  - 容器外独立卡片保留 `17.0px`，`Compact` 密度与 `< 440px` 窄屏回流保持 `16.0px`；新增公开枚举 `SettingsTrailingAlignment::{Inherit, Unified45, Standalone17}`（由 `unbound_app::prelude` 重导出）支持按需覆写。
  - 在设置右侧控件槽位作用域内自动对未指定显式宽的 `SelectDesc`、`ComboboxDesc`、`TextInputDesc`、`SliderDesc` 与带文案 `ButtonDesc` 应用对应标准宽 / 最小宽下限，不污染 `full_width_card` 第二行全宽槽位。
- **`unbound-settings` 内置设置页与声明式设置适配（#2138）**：
  - 清理内置设置页（`appearance.rs`、`background.rs`、`prompts.rs`）中重复硬编码的 `180×32` 滑块矩形与 `declarative.rs` 中冲突的 `160px` 滑块箱/`220px` 文本与密钥输入框手写宽度，使其自然消费统一 `45px` 右对齐与设置槽位语义标准宽。

## 行为变更对照表

| 变更点 | 旧行为 | 新行为（ADR-0142） | 迁移建议 |
| --- | --- | --- | --- |
| 设置容器内普通 `SettingsCard` / `SettingsListItemCard` 右内边距 | `17.0px`（与折叠/钻入卡 `45.0px` 错位 `28px`） | Standard 密度宽屏统一 **`45.0px`**；独立卡仍为 `17.0px`；Compact 与 `< 440px` 窄屏保持 `16.0px` | 检查容器内卡片右内边距断言；特例卡片可调用 `.set_trailing_alignment(SettingsTrailingAlignment::Standalone17)` |
| 设置卡片右侧槽位默认宽（`Rect::ZERO` 且无外部宽） | `Select` 随最长项参差变化；`Slider` `160px`；`TextInput` 随内容撑宽 | `Select`/`Combobox` `200px`、`Slider` `180px`、`TextInput` `200px`、`Button` `min 90px` | 删除冗余手写宽度，直接传 `Rect::ZERO` 或依赖槽位标准宽；需要特例宽时显式传 `Dim::px` 或 `with_width` |
| `SelectDesc` / `ComboboxDesc` 通用默认宽与弹层 | `Select` 按 UTF-8 字节数选最长项且无上限；`Combobox` 硬编码 `180×34`；弹层死锁触发器宽 | 真实文本测量 `FitLongestClamped [140, 260]`；`Combobox` 高 `32px`；弹层按最长实测项解耦并靠右向左延展防越界 | 更新对旧 `34px` 高度或旧字节数测宽假设的单测 |
| `TextInputDesc` / `ReadOnlyInputDesc` 未设宽默认行为 | 随输入文本动态撑宽 | 固定默认宽 `200.0px` / `220.0px`（Zero Layout Shift） | 若需填满父容器，显式设置 `Dim::percent(100.0)` 或 `flex_grow(1.0)` |

## 迁移步骤

1. **升级依赖并清理冗余手写宽度**：升级 `unbound-ui` 后，移除业务设置页中仅用于“手动对齐 180px/200px”的重复 `Rect::new(0.0, 0.0, ...)` 或 `text_input_sized(..., 220.0)`，让右侧控件直接消费设置槽位标准宽。
2. **核查特例卡片对齐**：若存在位于设置布局容器内但视觉上刻意需要 `17px` 右边距的特殊卡片，调用 `.set_trailing_alignment(SettingsTrailingAlignment::Standalone17)` 或 `.with_trailing_alignment(...)`。
3. **更新几何契约单测**：将面向设置容器内卡片右内边距 `17.0px` 的旧断言更新为 `45.0px`，并核对涉及 `Combobox` 默认高度（`32.0px`）与 `TextInput`/`ReadOnlyInput` 固定默认宽的断言。
