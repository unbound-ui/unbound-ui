---
id: 2026-12-17-settings-minimal-sticky-header
kind: breaking
crates:
  - unbound-app
  - unbound-settings
  - unbound-ui
adrs:
  - ADR-0079
  - ADR-0114
  - ADR-0138
summary: 极简化设置页冻结标题头（仅保留单行大标题或返回+面包屑），将软重启栏、宿主顶部横幅与描述文字迁入滚动区首部，页尾动作区收口至滚动区底部并移除旧 Header 操作与吸顶预览卡 API。
verification:
  - cargo check -p unbound-settings -p unbound-ui -p showcase --tests
  - cargo nextest run -p unbound-settings --lib
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
---

## 变更摘要

- **冻结标题头极简化与三页统一**：移除滚动容器外部上方的固定横幅容器与吸顶预览卡逻辑；顶层模块页、二级子页（返回按钮 + 面包屑）与全页搜索结果页共享同一极简冻结头容器，仅渲染单行标题，彻底消除向下滚动时的视觉假底（False Floor）截断错觉。
- **滚动区首部强类型横幅与描述位点**：
  - 在 `SettingsPage` 上新增受控强类型横幅原语 `banner_block`、`alert` 与 `banner`（不恢复 `DerefMut<Target = ViewBuilder>`）。
  - 删除 `SettingsRenderHooks::render_top_banner`，在 `SettingsExtensionSlot` 新增 `SettingsExtensionSlot::PageTopBanner`。
  - 内置 `SoftRestart` 三态提交栏（`render_soft_restart_banner` 签名切换为接收 `&mut SettingsPage<'_, '_>`）、宿主 `SettingsExtensionSlot::PageTopBanner` 与模块描述文字/全页搜索命中摘要均依次置于滚动容器首部，无内容时零占位并随正文自然滚动。
- **页尾动作区与可复用配置备份卡片组**：
  - 删除 `SettingsHeaderActionsConfig`、`SettingsViewConfig::header_actions` / `.with_header_actions(...)`、`SettingsViewConfig::show_reset_button` / `.with_reset_button(...)`、`SettingsViewConfig::sticky_preview_card` / `.with_sticky_preview_card(...)` 与 `SETTINGS_HEADER_*_KEY`。
  - 新增 `SettingsPageFooterActionsConfig`（默认仅开启 `show_dirty_badge` 与 `show_page_reset_button`；`show_export_button` / `show_import_button` / `show_reset_all_button` 默认 `false`，提供 `hidden()` 与 `all()`）、`SettingsViewConfig::page_footer_actions` / `.with_page_footer_actions(...)`，以及 `SETTINGS_PAGE_FOOTER_{DIRTY_BADGE,EXPORT,IMPORT,RESET_PAGE,RESET_ALL}_KEY`。
  - 新增框架级可复用标准卡片组 `render_settings_backup_and_reset_section`，供宿主按需挂载至存储或运维类模块。

## 迁移步骤

1. **移除 `sticky_preview_card` 并迁移重置/页尾动作配置**：

```rust
// Before
let config = SettingsViewConfig::new(locale)
    .with_sticky_preview_card(false)
    .with_reset_button(false)
    .with_header_actions(SettingsHeaderActionsConfig::hidden());

// After
let config = SettingsViewConfig::new(locale)
    .with_page_footer_actions(SettingsPageFooterActionsConfig::hidden());
```

2. **将 `SettingsRenderHooks::render_top_banner` 迁入 `SettingsExtensionSlot::PageTopBanner`**：

```rust
// Before
impl SettingsRenderHooks for MyHooks {
    fn render_top_banner(&mut self, view: &mut ViewBuilder<'_>, store: &SettingsStore) {
        // ...
    }
}

// After
impl SettingsRenderHooks for MyHooks {
    fn render_slot(
        &mut self,
        page: &mut SettingsPage<'_, '_>,
        slot: SettingsExtensionSlot<'_>,
        store: &SettingsStore,
    ) {
        if slot == SettingsExtensionSlot::PageTopBanner {
            page.banner_block(MY_BANNER_KEY, |bar| {
                // 或直接调用 page.alert(...) / page.banner(...)
            });
        }
    }
}
```

3. **更新动作键常量并按需挂载配置备份与全局重置标准卡片组**：
   - 将 `SETTINGS_HEADER_{DIRTY_BADGE,EXPORT,IMPORT,RESET_PAGE,RESET_ALL}_KEY` 替换为 `SETTINGS_PAGE_FOOTER_{DIRTY_BADGE,EXPORT,IMPORT,RESET_PAGE,RESET_ALL}_KEY`。
   - 若宿主需要在存储或运维模块提供全局导入、导出与全部重置入口，可在对应 `SettingsExtensionSlot::ModuleFooterSections(...)` 中调用 `render_settings_backup_and_reset_section(page, key, store, &strings)`。
