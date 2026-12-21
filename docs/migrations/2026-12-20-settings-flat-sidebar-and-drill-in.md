---
id: 2026-12-20-settings-flat-sidebar-and-drill-in
kind: breaking
date: 2026-12-20
crates:
  - unbound-settings
summary: 落平设置侧栏去除静态分组头 API 并为复合内置模块接入二级钻入子页（builtin:<id>）
verification:
  - "cargo clippy --no-deps -p unbound-settings -p unbound-ui -p showcase --all-targets -- -D warnings"
  - "cargo nextest run -p unbound-settings -p unbound-ui --no-fail-fast" 
---

## Breaking Changes

- **`SettingsModuleDescriptor::group_header` / `with_group_header` / `group_header_for` 与 `SettingsRegistry::register_app_group` 已移除**：
  - 遵循更新后的 Windows 11 扁平侧栏与三级渐进折叠规范，设置侧栏不再支持通过注册表堆砌 `11px` 静态分组小标题。
  - 注意：`SidebarEntry::Header` 枚举变体目前仅保留给用户自定义侧栏重排分组（`UserGroupKind::SectionHeader`）使用，静态注册表（`SettingsRegistry`）不再产出 `SidebarEntry::Header`。
  - 下游适配方式：
    1. 将原先调用 `register_app_group(...)` 或 `.with_group_header(...)` 的代码改为直接调用 `register_module_in_zone(SettingsSidebarZone::App, ...)`；
    2. 将碎片化的一级侧栏子模块收拢合并至粗粒度顶级域（侧栏总项数控制在 **6–10 项舒适、`<= 12` 项硬上限**），将重子模块以 `group.drill_in_card(...)` 下沉为二级子页，并在 `SettingsSearchIndex` 中登记 `subpage_id` 确保搜索直达。

## New Systems

- **侧栏项数预算常量与校验方法**：新增 `SETTINGS_SIDEBAR_RECOMMENDED_MAX_ITEMS`（`10`）、`SETTINGS_SIDEBAR_HARD_MAX_ITEMS`（`12`）、`SettingsRegistry::visible_sidebar_item_count` 与 `SettingsRegistry::exceeds_sidebar_hard_limit`（建议在宿主集成测试中强断言 `!registry.exceeds_sidebar_hard_limit(Some(state))`）。
- **复合内置模块二级钻入子页**：`SettingsModuleKind::Composite { builtins }`（如 `with_standard_desktop_preset` 的 `general`）自动将次级内置模块渲染为钻入卡（`>`），点击进入 `builtin:<id>` 二级子页，并自动解析 5 语种面包屑与 `SettingsSearchIndex` 直达。新增导出 `COMPOSITE_BUILTIN_SUBPAGE_PREFIX`、`composite_builtin_subpage_id`、`parse_composite_builtin_subpage_id`。
