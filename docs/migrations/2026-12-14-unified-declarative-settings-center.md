---
id: 2026-12-14-unified-declarative-settings-center
kind: breaking
crates:
  - unbound-settings
  - unbound-app
  - unbound-platform
  - unbound-ui
adrs:
  - ADR-0114
summary: 设置中心彻底收口为单一声明式入口（删除 SettingsCanvasView、render_builtin_module_cards* 公开导出及 render_module_extra 钩子），全面引入多语种 LocalizedText、复合模块与全出血宿主契约。
verification:
  - cargo check --workspace
  - 确认下游设置页统一通过 render_settings_view 或 ViewBuilder::settings_system 挂载，且无 SettingsCanvasView 或 render_module_extra 残留调用。
  - 确认带外层主导航的宿主切入设置页时仅保留单一展开侧栏（全出血零冗余页头）。
---

## 变更摘要

- **删除命令式双轨与散调入口**：彻底移除 `SettingsCanvasView`，并将 `render_builtin_module_cards` / `render_builtin_module_cards_with_hooks` 收口为 `pub(crate)`；宿主必须通过 `render_settings_view` 或 `ViewBuilder::settings_system` 挂载统一设置中心。
- **结构化扩展插槽替代旧钩子**：删除 `SettingsRenderHooks::render_module_extra`，统一改用 `SettingsExtensionSlot::{ContentTopBanner, ModuleExtraOptions, ModuleFooterSections, CompositeFooterSections}`，并补齐 `render_overlays`、`subpage_title`、`render_subpage`、`module_badge` 钩子。
- **多语种 `LocalizedText` 与系统语言自动探测**：内置 `Locale` 扩展为多语种枚举（含 `EnUs`/`ZhCn`/`ZhTw`/`JaJp`/`KoKr`/`DeDe`/`FrFr`），模块元数据与分组头统一使用 `LocalizedText`；`unbound-platform::system_locale` 提供原生系统语言 `"auto"` 探测。
- **复合模块与侧栏布局**：支持 `SettingsModuleKind::Composite`、轻量分组头与 `SettingsModulePlacement::{Primary, PinnedBottom}`，以及 `SettingsViewConfig::sidebar_surface` / `search_result_mode`。

## 迁移步骤

1. **移除 `SettingsCanvasView` 与散调卡片函数，切换为统一声明式入口**：

```rust
// Before
let mut view = SettingsCanvasView::new(state);
view.render(ctx, vb);

// After
vb.settings_system(
    &settings_registry,
    &settings_state,
    &settings_config,
    &settings_hooks,
);
```

2. **将 `render_module_extra` 迁移为对称的 `SettingsExtensionSlot`**：

```rust
// Before
impl SettingsRenderHooks for MyHooks {
    fn render_module_extra(&self, module: BuiltinSettingsModule, vb: &mut ViewBuilder) {
        if module == BuiltinSettingsModule::Appearance {
            self.render_extra(vb);
        }
    }
}

// After
impl SettingsRenderHooks for MyHooks {
    fn render_extension_slot(&self, slot: SettingsExtensionSlot<'_>, vb: &mut ViewBuilder) {
        if let SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Appearance) = slot {
            self.render_extra(vb);
        }
    }
}
```

3. **更新自定义模块标题与枚举匹配**：将自定义 `SettingsModuleDescriptor` 中的硬编码双语字段替换为 `LocalizedText::bilingual(en, zh).with(Locale::JaJp, ja)`，并检查对 `Locale` 的穷尽 `match` 分支。

## 验证要点

- 执行 `cargo check --workspace` 确认所有设置模块注册、钩子与 `Locale` 匹配通过编译。
- 打开设置页检查全出血挂载、侧栏搜索浮层（`InputDropdown`）及自定义扩展插槽渲染正常。
