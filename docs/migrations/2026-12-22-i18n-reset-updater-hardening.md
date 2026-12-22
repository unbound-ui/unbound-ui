---
id: 2026-12-22-i18n-reset-updater-hardening
kind: breaking
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-updater-ui
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0168
summary: i18n 架构深化与门禁收口（Spec #2678 / 工单 #2679–#2682）：将 ResetTarget::{title, description} 升级为 LocalizedText 并迁入 7 语种 TOML；将 SettingsRegistry::reset_cleanup_host_module 升级为显式 ResetCleanupHostPolicy 返回 Option<SettingsModuleId>；更新 build_reset_targets_confirm_dialog 签名并移除硬编码英文 format_reset_report_summary；将 unbound-updater-ui、window_close_dialog_copy、install_artifacts、title_bar_actions_labels 与 MirrorSourcePreset 全量接入 7 语种编译期词典并消除 mirror 译文嗅探；扩面静态门禁并新增 lang-allow/lang-ok 只减不增棘轮。
verification:
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py --self-test
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
  - python3 scripts/check_ui_copy_hygiene.py --self-test
  - python3 scripts/check_ui_copy_hygiene.py
  - python3 scripts/check_i18n_escape_ratchet.py --self-test
  - python3 scripts/check_i18n_escape_ratchet.py
  - cargo check --workspace --tests
---

## 变更摘要

本迁移指南对应 `unbound-ui` i18n 架构深化与门禁收口（Spec `#2678`、工单 `#2679`–`#2682`，强化 [ADR-0168](../adr/0168-unified-compile-time-i18n-system.md)），采用**零兼容层**原则分两波完成：

- **Wave 1（`#2679`、`#2680`）**：
  - `ResetTarget::{title, description}` 升级为 `unbound_i18n::LocalizedText`，内置 10 个目标文案迁入 `crates/unbound-settings-core/locales/*.toml`（复用 `SchemaI18n` 7 语种校验）；
  - `build_reset_targets_confirm_dialog` 改为接收 `strings: &SettingsStrings` 与 `locale: Locale`，删除硬编码英文 `format_reset_report_summary`（改用 `SettingsStrings::format_reset_report`）；
  - `SettingsRegistry` 引入显式 `ResetCleanupHostPolicy` 枚举与 `with_reset_cleanup_host(...)`，`reset_cleanup_host_module(&self)` 返回 `Option<SettingsModuleId>`；
  - `crates/unbound-updater-ui` 接入 `unbound-i18n-codegen`（7 语种 TOML，消除 18 处 `if zh` 与跨简繁合并），并移除 `crates/unbound-settings/src/view/builtin_pages/network.rs` 的 `.contains('镜')` / `.contains('鏡')` 译文字符嗅探。
- **Wave 2（`#2681`、`#2682`）**：
  - 外置剩余手写 7 语种表至 TOML：`crates/unbound-app/locales/*.toml`、`crates/unbound-widgets/locales/title_bar_actions_labels/*.toml` 与 `crates/unbound-settings/src/install_artifacts.rs`；修正 `crates/unbound-settings/src/module.rs` 陈旧「五语种」注释；
  - `MirrorSourcePreset` 文案迁入 `LocalizedText` / `SettingsStrings`，`MirrorRuleValidationError` 新增 `localized_message(&self, strings: &SettingsStrings) -> String` 以支持本地化渲染（保留既有 `code: MirrorRuleValidationCode` 与 `message: String` 诊断信息）；
  - 扩面 `scripts/check_settings_i18n_and_layout_hygiene.py` 与 `scripts/check_ui_copy_hygiene.py`，新增 `scripts/check_i18n_escape_ratchet.py`（基线 53 个文件、53 处非测试 `lang-allow`/`lang-ok`）并接入 `justfile` `gate-check`。

## 破坏性符号与替代映射表

| 旧符号 / 旧签名 | 变更类型 | 新符号 / 新签名 | 说明 |
| :--- | :--- | :--- | :--- |
| `ResetTarget::{title, description}: String` | 字段类型变更 | `pub title: LocalizedText` / `pub description: LocalizedText` | `unbound-i18n::LocalizedText` 强制多语种数据契约；内置 10 个目标迁入 `crates/unbound-settings-core/locales/*.toml`。 |
| `SettingsRegistry::reset_cleanup_host_module(&self) -> BuiltinSettingsModule` | 返回类型变更 | `pub fn reset_cleanup_host_module(&self) -> Option<SettingsModuleId>` | 配合新增 `ResetCleanupHostPolicy`（`Auto` / `Builtin(BuiltinSettingsModule)` / `Custom(SettingsModuleId)` / `Disabled`）与 `SettingsRegistry::with_reset_cleanup_host(self, policy)`；宿主自绘存储页时显式声明 `Custom("storage")` 或 `Disabled` 消除双入口。 |
| `build_reset_targets_confirm_dialog(view_state, cancel_label)` | 签名变更 | `pub fn build_reset_targets_confirm_dialog(view_state: &SettingsViewState, strings: &SettingsStrings, locale: Locale) -> StandardAlertDialog` | 弹窗标题、正文、风险标签、`[on restart]` 提示与确认复选框全部走 `SettingsStrings` 与 `target.title.resolve(locale)`。 |
| `format_reset_report_summary(report)` | 删除 | `SettingsStrings::format_reset_report(&self, report: &ResetExecutionReport) -> String` | 移除硬编码英文摘要拼装；`ResetTargetStatus::{Skipped, Failed}` 的 `reason: String` 仅保留作诊断详情/复制用途。 |
| `MirrorSourcePreset::{label, description}: &'static str` | 字段类型变更 | `pub label: LocalizedText` / `pub description: LocalizedText` | 12 条内置镜像源预设迁入 `crates/unbound-settings/locales/*.toml`，消除硬编码英文预设标签。 |
| `MirrorRuleValidationError`（仅英文 `message`） | 方法新增 | `pub fn localized_message(&self, strings: &SettingsStrings) -> String`（保留既有 `code: MirrorRuleValidationCode` 与 `message: String`） | 按既有 `MirrorRuleValidationCode` 映射至 `SettingsStrings` 7 语种本地化文案。 |
| `unbound-updater-ui` 双语硬编码分支 | 实现替换 | `UpdaterUiStrings::for_locale(locale)` 与 `managed_readonly_hint_for_locale(locale)` | 全量切换为 7 语种编译期词典；`format_friendly_error_summary_for_locale` 签名不变但完整覆盖 7 语种并严格隔离 `zh-CN` / `zh-TW`。 |

## 下游消费方适配步骤

1. **升级 `ResetTarget` 构造**：将宿主自定义目标（如 `dunting_reset_targets()`）的 `title` 与 `description` 改为 `LocalizedText::new(en).with_translation("zh-CN", ...)`（及可选其余 5 语种），移除只用于翻译 `ResetTarget` 的浅 adapter（如 `本地化重置目标文案`）。
2. **显式声明 `ResetCleanupHostPolicy`**：若宿主自绘了「存储与缓存」页并自行承载统一重置区块，在构建 `SettingsRegistry` 时调用 `.with_reset_cleanup_host(ResetCleanupHostPolicy::Custom("storage".into()))`（或 `ResetCleanupHostPolicy::Disabled`），并按 `Option<SettingsModuleId>` 处理 `reset_cleanup_host_module()` 返回值。
3. **切换确认弹窗与报告摘要**：改用上游 `build_reset_targets_confirm_dialog(view_state, strings, locale)` 与 `strings.format_reset_report(&report)`，删除下游重复弹窗构造与已移除的 `format_reset_report_summary` 调用。
4. **镜像预设与校验错误**：消费 `MirrorSourcePreset::{label, description}` 时调用 `.resolve(locale)`；校验错误展示优先根据 `MirrorRuleValidationError::code` 映射本地化文案。
5. **登记迁移水位线**：完成适配后，在下游仓库 `.pengj-templates/migrations.toml` 中登记 `2026-12-22-i18n-reset-updater-hardening`：
   - 已完成适配：`applied_ids = [..., "2026-12-22-i18n-reset-updater-hardening"]`
   - 或确认不适用：`dismissed_ids = [..., "2026-12-22-i18n-reset-updater-hardening"]`

## 静态门禁验证

```bash
python3 scripts/check_settings_i18n_and_layout_hygiene.py --self-test
python3 scripts/check_settings_i18n_and_layout_hygiene.py
python3 scripts/check_ui_copy_hygiene.py --self-test
python3 scripts/check_ui_copy_hygiene.py
python3 scripts/check_i18n_escape_ratchet.py --self-test
python3 scripts/check_i18n_escape_ratchet.py
cargo check --workspace --tests
```
