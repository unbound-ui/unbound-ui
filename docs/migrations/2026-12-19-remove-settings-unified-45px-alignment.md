---
id: 2026-12-19-remove-settings-unified-45px-alignment
kind: breaking-api
crates:
  - unbound-app
  - unbound-settings
  - unbound-ui
adrs:
  - ADR-0142
  - ADR-0079
summary: 移除设置布局容器内普通卡片统一 45px 右侧对齐策略及 SettingsTrailingAlignment 覆写枚举；普通 SettingsCard / SettingsListItemCard 在 Standard 密度宽屏下统一恢复 17px（SETTINGS_TRAILING_INSET），仅 SettingsExpander 头部、drill_in_card 与展开子行（in_expander）保留 45px。
verification:
  - 确认下游代码已移除 SettingsTrailingAlignment、with_trailing_alignment、set_trailing_alignment、with_settings_trailing_alignment、in_settings_container 与 resolved_settings_trailing_inset 调用。
  - 确认下游针对设置容器内普通卡片或列表项卡片右内边距的断言已更新为 17.0px（SETTINGS_TRAILING_INSET）。
---

## 变更摘要

- **撤销 `ADR-0142` §2.1 统一 `45px` 右对齐**：在混排普通开关/下拉卡与少量折叠卡的设置页中，普通卡片统一左移 `28px` 会在右侧产生明显空隙。现恢复 `ADR-0079` 双基线规则：
  - 普通 `SettingsCard`、`SettingsListItemCard`、`full_width_card`、`custom_row` 在 Standard 密度宽屏（`>= 440px`）下统一使用 `SETTINGS_TRAILING_INSET = 17.0px`。
  - 带尾随 `32×32px` 箭头的 `SettingsExpander` 头部、`drill_in_card` 与折叠展开体子行（`in_expander`）保留 `SETTINGS_TRAILING_EXPANDER_INSET = 45.0px`。
  - `Compact` 密度与 `< 440px` 窄屏回流保持 `16.0px`。
- **物理移除公开覆写 API**：移除 `SettingsTrailingAlignment`、`SettingsCard::{set_trailing_alignment, with_trailing_alignment, trailing_alignment}`、`SettingsListItemCard::{with_trailing_alignment, trailing_alignment}`、`SettingsCardGroup/SettingsSection/SettingsPage::with_trailing_alignment` 以及 `ViewBuilder::{with_settings_trailing_alignment, in_settings_container, resolved_settings_trailing_inset}`。
- **保留控件尺寸契约**：`ADR-0142` §2.2–§2.4 中的设置右侧槽位语义标准宽（`200 / 180 / 200 / min 90px`）与三类通用控件族尺寸契约保持不变。
