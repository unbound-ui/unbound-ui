---
id: 2026-12-21-page-background-mode-and-settings-expanders
kind: new-system
crates:
  - unbound-settings-core
  - unbound-theme
  - unbound-settings
  - unbound-ui
adrs:
  - ADR-0062
  - ADR-0138
summary: 新增统一 PageBackgroundMode 枚举（follow_window | solid）、resolve_page_transparent_background 判定原语、SettingsEvent::PageBackgroundModeChanged 以及 BuiltinExpander::{BackgroundStyle, Typography}，并将内置 Background / Display 细项收拢为单页折叠卡。
verification:
  - cargo nextest run -p unbound-settings-core
  - cargo nextest run -p unbound-theme
  - cargo nextest run -p unbound-settings
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`unbound-settings-core`**：
  - 在 `model.rs` 新增 `PageBackgroundMode` 枚举（`FollowWindow` 默认 / `Solid`，`#[serde(rename_all = "snake_case")]`，提供 `as_str(&self) -> &'static str` 与 `parse_or_default(raw: &str) -> Self`），并在 `lib.rs` 重导出；
  - 在 `AppearanceSection` 新增 `#[serde(default)] pub page_background_mode: PageBackgroundMode`（默认 `FollowWindow`），保持 `backdrop: BackdropPreference::Mica` 与 `backdrop_strength: 1.0`；
  - 在 `schema.rs` 注册键 `"appearance.page_background_mode"`（`SettingEffectLevel::HotApply`、`ResetScope::ItemAndDomainAndAll`、默认值 `"follow_window"`、允许枚举 `["follow_window", "solid"]`），在 `schema_i18n.rs` 补齐五语言标题与选项文案；
  - 在 `tests.rs` 更新五语言 schema 完整性断言计数（38 -> 39 定义，23 -> 25 下拉选项）并新增 `page_background_mode_store_schema_and_serde_roundtrip`。
- **`unbound-theme`**：
  - 在 `settings_model.rs` 对齐定义 `PageBackgroundMode` 并新增通用框架判定原语：
    `pub const fn resolve_page_transparent_background(page_mode: PageBackgroundMode, background_mode: BackgroundMode, theme: ThemeKind, backdrop_active: bool) -> bool`；
  - 仅在 `FollowWindow && !HighContrast && (backdrop_active || !FollowDesktop)` 时返回 `true`，其余情况安全回退实底且不改写持久化值；
  - 在 `lib.rs` 重导出 `PageBackgroundMode` 与 `resolve_page_transparent_background`。
- **`unbound-settings`**：
  - 新增 `SettingsEvent::PageBackgroundModeChanged(PageBackgroundMode)`、`SETTINGS_SELECT_PAGE_BG_MODE_KEY`（slot `49`）、`store_page_background_mode` / `store_set_page_background_mode`、`decoder.rs` 解码及 `apply_settings_event` 写回；
  - 在 `i18n.rs` 补齐五语言页面背景模式与字体排版折叠卡词条，在 `module.rs` 注册 `"appearance.page_background_mode"` 搜索索引；
  - 在 `view/keys.rs` 新增 `BuiltinExpander::BackgroundStyle`（payload `12`，`section_id = "background.style"`）与 `BuiltinExpander::Typography`（payload `13`，`section_id = "display.typography"`），补齐 `ALL` / `action_key` / `section_id` / `from_action_key` 与 `decoder.rs` 穷举映射；
  - 重构 `view/builtin_pages/background.rs`：将背景风格及其细项收拢为默认折叠的复合 `BuiltinExpander::BackgroundStyle`（副标题实时摘要，高亮命中任一背景/材质细项时自动展开），紧随其后在同一 `card_group` 渲染标准「页面背景模式」卡片；
  - 重构 `view/builtin_pages/display.rs`：保持「界面缩放」顶层展示，将 `ui_font`、`mono_font`、`font_scale` 收拢进默认折叠的 `BuiltinExpander::Typography`（副标题实时摘要 `"{ui_font} · {font_scale:.2}x"`，高亮命中时自动展开）；保持 `FramePacing` 不变；
  - 更新 `tests.rs`、`contract_tests.rs` 及两份集成测试（`uui_2128_settings_serde_and_disabled.rs`、`uui_2129_settings_select_e2e_gate.rs`）。
- **`unbound-ui`**：
  - 在 `settings/mod.rs` 与 `lib.rs` 重导出 `PageBackgroundMode`、`resolve_page_transparent_background` 及三个新节点键常量，便于下游直接消费。

## 下游消费方迁移指南

1. 处理 `SettingsEvent` 的下游 `match` 若未带通配分支，需补齐 `SettingsEvent::PageBackgroundModeChanged(_)`；
2. 处理 `BuiltinExpander` 的下游 `match` 若未带通配分支，需补齐 `BuiltinExpander::BackgroundStyle` 与 `BuiltinExpander::Typography`；
3. 需要判断内容页面是否应透出窗口背景时，直接调用 `unbound_ui::resolve_page_transparent_background`（或 `unbound_theme::resolve_page_transparent_background`）；
4. 存量配置文件无需迁移：缺失 `appearance.page_background_mode` 时默认反序列化为 `follow_window`；
5. 若已有自动化测试直接定位内置 Background 页面的后景材质/强度控件，需先展开 `BuiltinExpander::BackgroundStyle.section_id()`（`"background.style"`）或触发对应搜索高亮；定位 Display 字体控件时同理需展开 `"display.typography"`。
