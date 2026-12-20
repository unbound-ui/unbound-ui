---
id: 2026-12-20-outline-default-1px-and-settings-cards
kind: breaking-api
crates:
  - unbound-theme
  - unbound-settings-core
  - unbound-settings
adrs:
  - ADR-0124
summary: 默认外框主宽度调整为 1.0px 并独立固定焦点环缩放参考基准 FOCUS_RING_SCALE_REFERENCE_WIDTH=2.0；对齐 unbound-settings-core 默认值（width=1.0, gap=0.0）；外观页移除 appearance.outline_focus 折叠卡与横向预设按钮排，拆分为两个独立设置卡片组（下拉预设 + 末项自定义 + 条件粘性滑条）与一张焦点显示策略独立卡片，并移除废弃键 SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY / KIND_OUTLINE_WIDTH_PRESET / KIND_OUTLINE_GAP_PRESET。
verification:
  - cargo clippy --no-deps -p unbound-theme -p unbound-settings-core -p unbound-settings -p unbound-widgets -p unbound-app --tests -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-theme -p unbound-settings-core
  - cargo nextest run -p unbound-settings
---

## 变更摘要

### 1. 默认外框度量与缩放基准解耦（`unbound-theme` / `unbound-settings-core`）

- `unbound_theme::DEFAULT_OUTLINE_PRIMARY_WIDTH` 由 `2.0` 调整为 `1.0`。
- 新增 `unbound_theme::FOCUS_RING_SCALE_REFERENCE_WIDTH = 2.0`，`focus_ring_scale = selection_outline_width / FOCUS_RING_SCALE_REFERENCE_WIDTH`：
  - 默认 `1.0px`：`selection_outline_width = 1.0px`、`light_focus_outline_width = 0.75px`、`focus_ring_scale = 0.5`、`focus_ring_outer_width = 1.0px`、`focus_ring_inner_width = 0.5px`。
  - `2.0px` 保持 `1.0x (2.0 / 1.0px)`，`4.0px` 保持 `2.0x (4.0 / 2.0px)`，避免高档位焦点环倍增。
- `unbound_settings_core::AppearanceSection::default()` 对齐为 `outline_primary_width: 1.0`、`outline_outset_gap: 0.0`（范围注释对齐 `0.0..=4.0`）。

### 2. 外框与焦点设置页拆分为独立卡片与下拉预设（`unbound-settings`）

- 移除 `appearance.outline_focus` 折叠卡、横向 5 按钮预设排及以下废弃符号/ID：
  - `SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY`
  - `KIND_OUTLINE_WIDTH_PRESET`
  - `KIND_OUTLINE_GAP_PRESET`
  - 搜索索引旧 ID：`appearance.outline_focus`、`appearance.outline_focus.primary_width`、`appearance.outline_focus.outset_gap`、`appearance.outline_focus.policy`
- 拆分为 2 个独立 `settings_card_group` + 1 张独立 `SettingsCard`（遵循 Win11 `3px` 卡间间距与 `appearance.tab_sizing` 范式）：
  1. `appearance.outline_primary_width`：`SETTINGS_SELECT_OUTLINE_WIDTH_KEY`（`1.0px` / `1.5px` / `2.0px` / `3.0px` / `4.0px` / `自定义`）+ 条件无图标滑条子卡（`SETTINGS_SLIDER_OUTLINE_WIDTH_KEY`，`1.0..=4.0`，步进 `0.25`）。
  2. `appearance.outline_outset_gap`：`SETTINGS_SELECT_OUTLINE_GAP_KEY`（`0.0px` / `1.0px` / `2.0px` / `3.0px` / `4.0px` / `自定义`）+ 条件无图标滑条子卡（`SETTINGS_SLIDER_OUTLINE_GAP_KEY`，`0.0..=4.0`，步进 `0.25`）。
  3. `appearance.focus_visual_policy`：`SETTINGS_SELECT_FOCUS_POLICY_KEY`（仅键盘触发 / 始终显示）。
- `SettingsViewState` 新增非持久化粘性标志：`outline_primary_width_custom_active: bool`、`outline_outset_gap_custom_active: bool`。

## 宿主应用迁移步骤

1. 若宿主硬编码了默认外框主宽度 `2.0`，请同步更新为 `1.0`（推荐直接引用 `unbound_theme::DEFAULT_OUTLINE_PRIMARY_WIDTH`），并同步更新重置清单默认值文案与相关测试断言。
2. 清理宿主 `expanded_sections` 中对 `"appearance.outline_focus"` 的引用，以及对 `SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY` 的直接依赖。
3. 若宿主维护了设置项深链或搜索断言，将旧 ID 更新为 `appearance.outline_primary_width`、`appearance.outline_outset_gap` 与 `appearance.focus_visual_policy`。
