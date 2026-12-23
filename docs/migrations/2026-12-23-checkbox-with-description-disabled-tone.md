---
id: 2026-12-23-checkbox-with-description-disabled-tone
kind: new-system
crates:
  - unbound-widgets
  - unbound-ui
adrs: []
summary: 为 `CheckBoxWithDescriptionDesc` 补齐禁用态（`disabled` / `.with_disabled(bool)`）、危险语义强调（`CheckBoxWithDescriptionTone::Danger` / `.with_tone(...)`）与 `UiWidget` 声明式接入能力，保持全状态恒定图元数与无障碍禁用语义。
verification:
  - cargo nextest run -p unbound-widgets checkbox_with_description
  - cargo clippy --no-deps -p unbound-widgets -p unbound-ui -- -D warnings
  - cargo check -p showcase --bin showcase
  - python3 scripts/check_focus_contract.py --self-test && python3 scripts/check_focus_contract.py
---

# 迁移账本：CheckBoxWithDescriptionDesc 禁用态与危险语义

- **日期**: 2026-12-23
- **下游来源**: `unbound-ui/unbound-installer#191`（选项 A）

## 新增公开能力

- `CheckBoxWithDescriptionDesc` 新增 `disabled: bool` 字段与 `.with_disabled(bool)` 构造器方法：禁用时使用柔和禁用令牌（`CONTROL_DISABLED_BG` / `CONTROL_DISABLED_BORDER` / `TEXT_DISABLED`），阻断点击与焦点命中，并同步 AccessKit 禁用状态。
- 新增 `CheckBoxWithDescriptionTone`（`Default` / `Danger`）及 `CheckBoxWithDescriptionDesc::with_tone(...)`：当 `tone == CheckBoxWithDescriptionTone::Danger` 且未禁用时，使用 `ERROR_SOFT` 柔和危险底色、`INPUT_BORDER_ERROR` 危险描边、`ERROR` / `ON_ERROR` 勾选框与警示副标题。
- 为 `CheckBoxWithDescriptionDesc` 实现 `UiWidget`（显式声明 `FOCUS_CONTRACT`），下游可通过 `ViewBuilder` 直接承载受控带说明复选框卡片。
