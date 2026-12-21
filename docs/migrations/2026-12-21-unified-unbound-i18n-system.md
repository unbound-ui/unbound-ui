---
id: 2026-12-21-unified-unbound-i18n-system
kind: breaking
crates:
  - unbound-i18n
  - unbound-i18n-codegen
  - unbound-theme
  - unbound-settings-core
  - unbound-settings
  - unbound-installer-bridge
  - unbound-widgets
  - unbound-devtools
  - unbound-welcome
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0075
  - ADR-0114
  - ADR-0130
  - ADR-0166
summary: 统一编译期强约束多语言系统与零兼容层重构：新增叶子 crate unbound-i18n 与纯 build-dependencies 生成器 unbound-i18n-codegen；将 5 大内置 crate 词典迁入 7 语种 TOML 并启用 7 条编译期硬拦截规则；彻底删除 DevToolsLocale、重复 LocalizedText、REQUIRED_BUILTIN_LOCALES 与 Locale::pick 公共 API，并将 LayoutDirection / is_rtl_tag / format_number / normalize_bcp47_tag 收口至 unbound-i18n。
verification:
  - python3 scripts/check_ui_copy_hygiene.py --self-test
  - python3 scripts/check_ui_copy_hygiene.py
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py --self-test
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
  - cargo check --workspace --tests
---

## 变更摘要

本迁移指南是 `unbound-ui` 统一编译期强约束多语言系统重构（Wayfinder `#2574`、Spec `#2595`、工单 `#2596`–`#2605`、ADR-0166）的**唯一破坏性迁移 ID**。

本次重构按自底向上 5 个波次（Wave A–E）零兼容层推进：
- **基础层（Wave A）**：新增零 UI / 零平台依赖叶子 crate `unbound-i18n` 与纯 `build-dependencies` 代码生成器 `unbound-i18n-codegen`（内置 7 条编译期 error 级校验规则）。
- **中层真相源（Wave B）**：`unbound-theme` 改为 re-export `unbound-i18n`；`unbound-settings-core` 切换至唯一 `unbound_i18n::LocalizedText` 并将 `schema_i18n` 迁入 7 语种 TOML（`emit_localized_text = true`）。
- **内置词典外置（Wave C）**：`unbound-widgets`（`BuiltinWidgetLabels`）、`unbound-devtools`（删除 `DevToolsLocale`，迁移 `DevToolsStrings`）、`unbound-welcome`（`WelcomeStrings` `Cow` 覆写模式）、`unbound-settings`（删除第二份 `LocalizedText` 并迁移 `SettingsStrings`，修正 `unbound-installer-bridge` 导入，转义字面量 `{{...}}` 并拆分 `.one` / `.other` 复数表）全部迁入 7 语种 `locales/<bcp47>.toml`。
- **运行时收口（Wave D）**：瘦身 `I18nBundle` 剥离重复定义源，将 `apps/showcase` 演示页隔离至 crate 私有辅助函数后，彻底移除 `unbound_i18n::Locale::pick`。
- **静态门禁与文档（Wave E）**：`justfile` `gate-check` 补入 `check-ui-copy-hygiene`，更新 `check_ui_copy_hygiene.py`（扩展扫描 `crates/unbound-i18n/src/` 与 5 大内置 crate 的 `locales/**/*.toml`）和 `check_settings_i18n_and_layout_hygiene.py`，并同步 `ADR-0166` 与 `GLOSSARY.md`。

## 破坏性符号删除与替代映射表

| 旧符号 / 旧行为 | 变更类型 | 新符号 / 替代方案 | 说明 |
| :--- | :--- | :--- | :--- |
| `DevToolsLocale` | 删除 | `unbound_i18n::Locale` | 零兼容别名，同步移除 `unbound-app` / `unbound-ui` 中的相关 re-export。 |
| `unbound_settings_core::LocalizedText` / `unbound_settings::LocalizedText`（双份定义） | 删除重复定义 | `unbound_i18n::LocalizedText` | 统一为单一纯数据契约（`en: String` + `BTreeMap<String, String>`），**生产环境禁止 `From<&str>` / `From<String>`**（仅 `#[cfg(test)]` 保留测试便利转换）。 |
| `REQUIRED_BUILTIN_LOCALES`（5 语种常量） | 删除 | `unbound_i18n::Locale::ALL` | 确立 7 语种（`en-US`/`zh-CN`/`zh-TW`/`ja-JP`/`ko-KR`/`de-DE`/`fr-FR`）为框架唯一内置必选标准；枚举变体严格保留 `EnUs`/`ZhCn`/`ZhTw`/`JaJp`/`KoKr`/`DeDe`/`FrFr` 命名。 |
| `Locale::pick(en, zh)` | 删除 | 外部词典（`unbound-i18n-codegen`）或下游局部私有辅助函数 | 彻底消除框架公共 API 的双语硬编码逃生口；`apps/showcase` 演示页已隔离至 crate 私有 `demo_pick`。 |
| `unbound_app::i18n::{LayoutDirection, is_rtl_tag, format_number}` / 原标签规范化函数 | 归属迁移 | `unbound_i18n::{LayoutDirection, is_rtl_tag, format_number, normalize_bcp47_tag}` | 上移至零 UI / 零平台依赖叶子 crate，消除跨层耦合与重复实现。 |
| `DevToolsStrings::for_locale`（旧引用/构造模式） | 返回类型收口 | `pub const fn for_locale(locale: Locale) -> Self`（`Copy` 值类型） | 由 `unbound-i18n-codegen` 默认静态 `&'static str` 模式生成，`DevToolsStrings` 实现 `Copy + Clone + Debug + PartialEq + Eq`。 |

## `unbound-i18n-codegen` 接入模板

新增或迁移多语种词典的 crate 可按以下三步接入（`build.rs` 仅需 ≤ 10 行）：

### 1. 添加 `Cargo.toml` 依赖与 `locales/<bcp47>.toml`

在 `dependencies` 中引入 `unbound-i18n`，在 `build-dependencies` 中引入 `unbound-i18n-codegen`，并在 crate 目录下放置必选 7 语种词典（支持单文件 `locales/en-US.toml` 或分片目录 `locales/en-US/*.toml`）。

### 2. 编写 `build.rs`

```rust
use unbound_i18n_codegen::{CatalogConfig, DEFAULT_BUILTIN_LOCALES};

fn main() {
    CatalogConfig::new("DemoStrings", "locales")
        .out_file("i18n_generated.rs")
        .base_locale("en-US")
        .required_locales(DEFAULT_BUILTIN_LOCALES)
        .generate();
}
```

### 3. 在源码中 `include!` 生成产物

```rust
include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));
```

编译期会自动执行 7 条 error 级硬拦截：缺失必选语种、重复 key（含跨分片）、相对基准缺 key、多余/僵尸 key、空值/纯空白值、`{name}` 占位符集合不一致（字面量花括号使用 `{{`/`}}` 转义）、复数表 `.zero`/`.one`/`.other` 契约（基准未定义 `.zero` 时允许其他语种 `.zero` 省略 `{count}`）。

## 零残留验收命令

```bash
# 1. 核验零残留旧符号（忽略注释说明行）
rg -n "DevToolsLocale|REQUIRED_BUILTIN_LOCALES" crates/ apps/

# 2. 核验唯一 LocalizedText 定义源
rg -n "struct LocalizedText" crates/ apps/

# 3. 核验无公共 Locale::pick 调用（排除 router.pick 命中测试与 showcase 私有 demo_pick）
rg -n "\.pick\(" crates/ apps/ | rg -v "router\.pick" | rg -v "demo_pick"

# 4. 静态门禁自检
python3 scripts/check_ui_copy_hygiene.py --self-test
python3 scripts/check_ui_copy_hygiene.py
python3 scripts/check_settings_i18n_and_layout_hygiene.py --self-test
python3 scripts/check_settings_i18n_and_layout_hygiene.py

# 5. 全工作区编译校验（在具备完整工具链的 CI/构建机执行）
cargo check --workspace --tests
```

## 下游消费方迁移与 `migrations.toml` 更新指引

1. 按上述破坏性符号映射表完成 import 迁移与 `Locale::pick` / 生产 `From<&str>` 清理；
2. 若下游仓库包含自有 `DevToolsLocale` 或 `LocalizedText` 封装，直接切换为 `unbound_i18n::Locale` 与 `unbound_i18n::LocalizedText`；
3. 如涉及跨仓版本锁（`release-pin`）联动，先合并依赖仓源码适配并发布新版本，再单独提交刷新 `release-pin`（可附 `[skip-migration: packaging/release-pin only]`）；
4. 完成后在下游仓库 `.pengj-templates/migrations.toml` 中登记本迁移 ID：
   - 已完成适配：`applied_ids = [..., "2026-12-21-unified-unbound-i18n-system"]`
   - 或确认不适用：`dismissed_ids = [..., "2026-12-21-unified-unbound-i18n-system"]`
