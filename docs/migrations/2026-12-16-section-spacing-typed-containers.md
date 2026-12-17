---
id: 2026-12-16-section-spacing-typed-containers
kind: breaking
crates:
  - unbound-theme
  - unbound-app
  - unbound-ui
  - unbound-settings
adrs:
  - ADR-0079
  - ADR-0114
summary: 强类型收口设置分节容器（移除 settings_group_header / settings_card_stack / font_size::SECTION_TITLE、降级 ViewBuilder::settings_section 为 pub(crate)、移除分节容器 DerefMut 并收口 SettingsPage/SettingsSection/SettingsCardGroup::new 为 pub(crate)），升级 SettingsRenderHooks 拆出 render_top_banner 并升格扩展槽位为 &mut SettingsPage，新增 SectionDensity 四档契约与 SectionStack 跨场景分节栈。
verification:
  - cargo clippy --workspace --all-targets -- -D warnings
  - 确认外部代码不再调用 settings_group_header / settings_card_stack / font_size::SECTION_TITLE / ViewBuilder::settings_section 或 SettingsPage::new / SettingsSection::new / SettingsCardGroup::new。
  - 确认所有 SettingsRenderHooks 实现已将顶部横幅迁移至 render_top_banner，并将 render_slot / render_custom_module / render_subpage 参数升级为 &mut SettingsPage<'_, '_>。
  - 确认非设置场景（向导、面板、表单、发布说明等）已迁移至 ViewBuilder::section_stack(..., SectionDensity::*)，不再在 .gap(0.0) 或等距 col_stretch 内手拼分节标题与卡片。
---

## 变更摘要

- **主题层四档分节密度契约（`unbound-theme`）**：
  - 新增 `typography::geometry::SectionDensity::{Compact, Balanced, Spacious, Settings}`，统一提供 `section_gap()`、`header_gap()`、`item_gap()` 三个单一事实来源方法（`Compact`: `12/4/4`、`Balanced`: `16/6/4`、`Spacious`: `24/8/8`、`Settings`: `32/8/3`）。
  - 移除孤儿字号常量 `typography::font_size::SECTION_TITLE`（统一改用 `typography::font_size::BODY_STRONG` + `typography::weight::SEMIBOLD`）。
- **强类型设置容器与跨场景分节栈（`unbound-app` / `unbound-ui`）**：
  - 移除逃生舱口 API：`ViewBuilder::settings_group_header` 与 `ViewBuilder::settings_card_stack`。
  - 将 `ViewBuilder::settings_section` 降级为 `pub(crate)`，外部统一通过 `SettingsPage::section` / `section_with_header` / `section_untitled` / `composite_section` 构建分节。
  - 移除 `SettingsPage`、`SettingsSection`、`SettingsCardGroup` 的 `DerefMut<Target = ViewBuilder>` 实现，杜绝通过隐式解引用绕过 `32px / 8px / 3px` 垂直节奏（确需自定义区块或自定义行时改用显式受控逃生口 `SettingsPage::custom_block` / `SettingsSection::custom_row` / `SettingsCardGroup::custom_row`）。
  - 将 `SettingsPage::new`、`SettingsSection::new`、`SettingsCardGroup::new` 收口为 `pub(crate)`，不再向外部 crate 暴露裸包装构造器；外部统一通过 `ViewBuilder::settings_page`、`ViewBuilder::settings_page_with_width`、`ViewBuilder::settings_page_with_title` 与 `ViewBuilder::settings_card_group` 等受控入口创建（内部强制锁定 `SETTINGS_SECTION_GAP` / `SETTINGS_CARD_STACK_GAP`）。
  - 新增跨场景通用分节栈 `SectionStack` 与 `SectionBlock`，通过 `ViewBuilder::section_stack(key, SectionDensity::*, |stack| ...)` 按密度契约自动锁定跨节、标题下与项间间距。
- **设置中心扩展钩子升格（`unbound-settings`）**：
  - 从 `SettingsExtensionSlot` 移除 `ContentTopBanner`，在 `SettingsRenderHooks` 新增独立方法 `render_top_banner(&mut self, view: &mut ViewBuilder<'_>)` 专职承载固定于滚动区外的顶部横幅或暂存提交栏。
  - 将 `SettingsRenderHooks::render_slot`、`render_custom_module` 与 `render_subpage` 的视图参数从 `&mut ViewBuilder<'_>` 升级为强类型 `&mut SettingsPage<'_, '_>`，编译期确保宿主扩展分节与内置分节共享 `32px` 跨节节奏。

## 迁移步骤

1. **移除 `settings_group_header` / `settings_card_stack` / `ViewBuilder::settings_section` 与容器 `DerefMut` 依赖**：

```rust
// Before
ui.col_stretch(key, 0.0, |col| {
    col.settings_group_header(h1, "General");
    col.settings_card_stack(g1, |g| {
        g.settings_card(c1, ...);
    });
    col.settings_section(s2, "Advanced", |sec| {
        sec.text_muted(k_hint, "Extra note"); // 依赖 DerefMut
    });
});

// After
ui.settings_page(key, |page| {
    page.section(s1, "General", |sec| {
        sec.card(c1, ...);
    });
    page.section(s2, "Advanced", |sec| {
        sec.custom_row(k_hint, |row| {
            row.text_muted(k_hint, "Extra note", font_size::CAPTION);
        });
    });
});
```

2. **替换 `SettingsPage::new` 自定义宽度包装与 `font_size::SECTION_TITLE`**：

```rust
// Before
ui.readable_column_with_max_width(key, max_w, SETTINGS_SECTION_GAP, |col| {
    let mut page = SettingsPage::new(col);
    render_sections(&mut page);
});
let sz = typography::font_size::SECTION_TITLE;

// After
ui.settings_page_with_width(key, max_w, |page| {
    render_sections(page);
});
let sz = typography::font_size::BODY_STRONG; // 配合 typography::weight::SEMIBOLD
```

3. **升级 `SettingsRenderHooks` 实现（拆分 `render_top_banner` 并接收 `&mut SettingsPage`）**：

```rust
// Before
impl SettingsRenderHooks for MyHooks {
    fn render_slot(&mut self, view: &mut ViewBuilder<'_>, slot: SettingsExtensionSlot<'_>) {
        match slot {
            SettingsExtensionSlot::ContentTopBanner => render_banner(view),
            SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Updates) => {
                view.settings_section(k, "Extra", |sec| { /* ... */ });
            }
            _ => {}
        }
    }

    fn render_custom_module(&mut self, view: &mut ViewBuilder<'_>, id: &str, sub: Option<&str>) {
        view.settings_section(k, "Custom", |sec| { /* ... */ });
    }
}

// After
impl SettingsRenderHooks for MyHooks {
    fn render_top_banner(&mut self, view: &mut ViewBuilder<'_>) {
        render_banner(view);
    }

    fn render_slot(&mut self, page: &mut SettingsPage<'_, '_>, slot: SettingsExtensionSlot<'_>) {
        if let SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Updates) = slot {
            page.section(k, "Extra", |sec| { /* ... */ });
        }
    }

    fn render_custom_module(&mut self, page: &mut SettingsPage<'_, '_>, id: &str, sub: Option<&str>) {
        page.section(k, "Custom", |sec| { /* ... */ });
    }
}
```

4. **非设置页面（面板、弹窗、向导、发布说明）迁移至 `SectionStack` + `SectionDensity`**：

```rust
ui.section_stack(key, SectionDensity::Spacious, |stack| {
    stack.section(s1, "Overview", |sec| {
        sec.custom_item(k1, |ui| { /* ... */ });
    });
    stack.section(s2, "Details", |sec| {
        sec.custom_item(k2, |ui| { /* ... */ });
    });
});
```

## 验证要点

- 执行 `cargo clippy --workspace --all-targets -- -D warnings` 确认无已移除 API 或 `SettingsRenderHooks` 签名不匹配错误。
- 在无头布局不变量测试中校验相邻分节垂直间距满足 `SETTINGS_SECTION_GAP`（`32px`），且无分节标题紧贴上一卡片（`SectionSpacingViolation` / `NakedSectionHeaderSticking` 为 0）。
