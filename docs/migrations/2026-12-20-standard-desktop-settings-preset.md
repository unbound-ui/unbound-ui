---
id: 2026-12-20-standard-desktop-settings-preset
kind: new-system
crates:
  - unbound-settings
  - unbound-ui
adrs:
  - ADR-0161
summary: 新增统一标准桌面设置预设（StandardDesktopCapabilities / SettingsRegistry::with_standard_desktop_preset / SettingsSystemBuilder::standard_desktop）、STANDARD_GENERAL_MODULE_ID 复合常规页、五语种页签常量 SETTINGS_PAGE_TITLE、页顶唯一三态提交/回执栏摘要（soft_restart_applied_summary）以及 reset_cleanup_host_module() 统一重置单入口护栏；完全保留 with_default_modules() 15 原子模块底层基线。
verification:
  - cargo nextest run -p unbound-settings-core -p unbound-settings -p unbound-ui -p showcase
  - cargo clippy --no-deps -p unbound-settings-core -p unbound-settings -p unbound-ui -p showcase -- -D warnings
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
---

## 变更摘要

- **`unbound-settings` / `unbound-ui`**：
  - 新增 `StandardDesktopCapabilities`（`minimal()` / `all()`）、`SettingsRegistry::with_standard_desktop_preset(&caps)` 与 `SettingsSystemBuilder::standard_desktop(caps)`。
  - 新增 `STANDARD_GENERAL_MODULE_ID`（`"general"`）、`standard_general_module_title()`、`standard_general_module_description()` 与五语种顶层页签常量 `SETTINGS_PAGE_TITLE` / `settings_page_title(locale)`。
  - 补齐 `view/header.rs` 中 `Composite` 分支对 `render_declarative_module_definitions` 的渲染调用；`register_extra_items(BuiltinSettingsModule::Appearance, ...)` 在标准桌面预设下自动路由至包含 `Appearance` 的 `general` 复合页。
  - 在 `SettingsViewState` 新增 `soft_restart_applied_summary: Option<String>`，将绿色 `Applied` 热生效回执与待软重启三态提交栏统一收口至内置 `render_soft_restart_banner`。
  - 新增 `SettingsRegistry::has_builtin_module(...)` 与 `SettingsRegistry::reset_cleanup_host_module()`：启用 `Storage` 时统一重置区块严格挂载至 `Storage` 页脚，未启用 `Storage` 时自动回落至 `Updates` 页脚，严禁双入口并存。
- **`showcase`**：
  - 切换为 `SettingsSystemBuilder::standard_desktop(StandardDesktopCapabilities::all())` 标杆装配，首屏默认激活 `general`，新增 `ModuleFooterSections(Diagnostics)` 演示分节与 `Applied` 回执摘要演示。

## 下游桌面宿主迁移指引

1. **装配入口迁移**：
   - 将原先的 `SettingsRegistry::with_default_modules()` + 手动 `without_module(...)` 裁剪流程替换为：
     - `let caps = StandardDesktopCapabilities { storage: ..., diagnostics: ..., ..StandardDesktopCapabilities::minimal() };`（或 `StandardDesktopCapabilities::all()`）
     - `SettingsRegistry::with_standard_desktop_preset(&caps)` / `SettingsSystemBuilder::standard_desktop(caps)`。
   - 若宿主需要顶层设置页签标题，优先复用 `unbound_settings::settings_page_title(locale)` / `SETTINGS_PAGE_TITLE`。
2. **旧单页 ID 映射**：
   - 原先平铺的 `appearance`、`background`、`display` 三个模块在标准桌面预设下统一聚合为 `SettingsModuleId::Custom(STANDARD_GENERAL_MODULE_ID.to_owned())`（`"general"`）。
   - 向 `BuiltinSettingsModule::Appearance` 注入的 `register_extra_items(...)` 与 `ModuleFooterSections(BuiltinSettingsModule::Appearance)` 仍会自动生效，无需拆写两份。
   - 将所有将 `active_module` 默认设为或回退至 `BuiltinSettingsModule::Appearance` 的代码迁移为 `SettingsModuleId::Custom(STANDARD_GENERAL_MODULE_ID.to_owned())`。
3. **页顶三态回执栏收口**：
   - 下线宿主在 `SettingsExtensionSlot::PageTopBanner` 内自建的「热生效回执 / 待软重启提交」栏，统一复用内置 `render_soft_restart_banner` 与 `SettingsEvent`。
   - 如需在热生效/软重启完成后展示定制回执文案，直接写入 `view_state.soft_restart_applied_summary = Some(...)` 再发射 `SettingsEvent::SoftRestartApplied`；`PageTopBanner` 仅保留给宿主额外通知。
4. **底部职责与重置单入口收口**：
   - 诊断工具、帧率门禁与关于摘要统一通过 `SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Diagnostics)` 挂载至 `Diagnostics` 页脚，`Updates` 保持纯更新职责。
   - 下线宿主自建的旧版多档重置折叠卡；统一重置与清理区块由 `registry.reset_cleanup_host_module()` 自动路由（有 `Storage` 挂 `Storage`，无 `Storage` 回落 `Updates`），确保全应用仅存唯一重置入口。
5. **测试断言更新与前置核查**：
   - 按新三段式骨架更新下游硬编码的侧栏条目数量、模块顺序、`active_module` 默认值及旧顶层页签文案断言。
   - 执行跨仓子模块升级前，先核查目标宿主工作区与 `submodules/` 下是否存在未提交改动，确认基线洁净后再推进依赖指针与迁移水位线。
