---
id: 2026-12-17-text-input-label-deprecation-and-settings-i18n-guardrails
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
  - unbound-settings-core
  - unbound-settings
adrs: []
summary: 弃用 TextInputDesc::with_label 并拆分无障碍名与受控文本语义，将 LocalizedText::from(&str)/From<String> 收窄至 #[cfg(test)]，新增 row_start_grow / Select 弹层防截断布局不变量与设置静态防错守卫。
verification:
  - cargo test -p unbound-widgets -p unbound-settings-core -p unbound-settings -p unbound-ui --lib --tests
  - cargo test -p showcase --bins --tests
  - just gate-check
---

## 变更摘要

- **`unbound-widgets` — `TextInputDesc` 语义彻底解耦（弃用 `with_label`）**：
  - `TextInputDesc` 新增 `accessible_name: Option<String>` 与 `controlled_value: Option<String>` 字段，以及构建器 `TextInputDesc::with_accessible_name(...)`、`TextInputDesc::with_value(...)` 与查询方法 `TextInputDesc::effective_accessible_name()`；
  - `TextInputDesc::with_label(...)` 标记为 `#[deprecated]`，且 `UiWidget for TextInputDesc` 不再将 `label` 写入或每帧覆写 `TextEditState` 文本缓冲区（仅 `controlled_value: Some(...)` 驱动受控文本同步）；
  - 彻底根治声明式 `NumberInput` / `TextInput` / `SecretInput` / `ColorPicker` 因误传标题至 `with_label` 导致的数值覆写与脏态污染问题。
- **`unbound-settings-core` — 收窄 `LocalizedText` 单语隐式转换并补齐 5 语种内置 Schema**：
  - `From<&str> for LocalizedText` 与 `From<String> for LocalizedText` 收窄至 `#[cfg(test)]`，避免生产代码静默漏填多语种译文；
  - 新增 `REQUIRED_BUILTIN_LOCALES`、`LocalizedText::five_locales(...)` 与 `LocalizedText::explicit_translation(...)`，并将 `default_builtin_schema()` 全量 29 项设置定义及 21 项下拉选项补齐 5 语种（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR`）标题与说明。
- **`unbound-app` & `unbound-settings` — 布局原语与无头/静态双重门禁**：
  - `ViewBuilder` 新增 `row_start_grow(...)` 弹性左槽容器（`flex_grow: 1.0, flex_shrink: 1.0, flex_basis: 0, min_width: 0`）与 `text_input_fill(...)`；展开态 `Select` 弹层自动按最长选项塑形宽度扩展并受视口钳制；
  - `LayoutInvariantConfig` 新增 `check_select_popup_bounds`（默认 `true`），`LayoutViolation` 新增 `SelectPopupOutOfViewport` 与 `SelectPopupOptionTruncated`；
  - 新增 CI 静态守卫 `scripts/check_settings_i18n_and_layout_hygiene.py`（已接入 `just gate-check` 与 `.github/workflows/gate.yml`），拦截设置视图未本地化字面量、水平容器嵌套 `row_start(` 及设置渲染器误用 `TextInputDesc::with_label(`。

## 迁移步骤

1. **替换 `TextInputDesc::with_label(...)` 调用**：

```rust
// Before
let desc = TextInputDesc::new(Rect::ZERO).with_label("Listen Port");

// After — 仅设置无障碍名称（绝不写入文本缓冲区）
let desc = TextInputDesc::new(Rect::ZERO).with_accessible_name("Listen Port");

// After — 如需显式受控文本值，改用 with_value(...) 或 TextInputDesc::text(...)
let controlled = TextInputDesc::new(Rect::ZERO)
    .with_accessible_name("Listen Port")
    .with_value("18420");
```

2. **生产代码中显式构造 `LocalizedText`（不再依赖 `From<&str>` / `From<String>`）**：

```rust
// Before
let title: LocalizedText = "Enable Server".into();

// After
let title = LocalizedText::bilingual("Enable Server", "启用服务");
// 或覆盖完整五语种：
let title_5 = LocalizedText::five_locales(
    "Enable Server",
    "启用服务",
    "啟用服務",
    "サーバーを有効化",
    "서버 활성화",
);
```

3. **水平容器内的左侧分组改用 `row_start_grow(...)`**：

```rust
// Before（内层 row_start 固定 width: 100% 且不可收缩，会将右侧按钮挤出边界）
bar.row_start(key, 8.0, |left| { /* ... */ });

// After
bar.row_start_grow(key, 8.0, |left| { /* ... */ });
```
