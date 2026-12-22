# ADR-0168：统一编译期强约束多语言系统与零兼容层重构

- **状态**：已采纳（关联 Wayfinder `#2574`、Spec `#2595`、实现工单 `#2596`–`#2605`）
- **日期**：2026-12-21
- **交叉引用**：延伸与修订 [ADR-0075](0075-devtools-semantic-naming-i18n-selection-cursor-and-context-menu.md)、[ADR-0114](0114-unified-declarative-settings-center-and-extension-architecture.md)、[ADR-0130](0130-system-date-time-format-and-unified-formatter-api.md)

## 背景

在 [ADR-0075](0075-devtools-semantic-naming-i18n-selection-cursor-and-context-menu.md)、[ADR-0114](0114-unified-declarative-settings-center-and-extension-architecture.md) 与 [ADR-0130](0130-system-date-time-format-and-unified-formatter-api.md) 持续演进后，框架多语言体系仍存在五类结构性问题：

1. **多份真相源与命名分裂**：`DevToolsLocale`、`unbound_app::i18n::Locale`、`unbound_settings_core::LocalizedText` 与 `unbound_settings::LocalizedText` 多头并存；`REQUIRED_BUILTIN_LOCALES` 停留在 5 语种，与 `Locale::ALL` 7 语种不一致。
2. **缺乏编译期校验**：内置 5 大 crate（`unbound-widgets`、`unbound-settings-core`、`unbound-settings`、`unbound-devtools`、`unbound-welcome`）长期将文案内嵌于大型手写 Rust 结构体表中，无法在编译期拦截缺 key、僵尸 key、占位符不一致与伪复数。
3. **隐式单语泄漏与双语后门**：`LocalizedText` 生产环境暴露 `From<&str>` / `From<String>` 隐式转换；公共 `Locale::pick(en, zh)` 允许业务与组件绕开词典体系硬编码双语文案。
4. **底层归属错位**：`LayoutDirection`、`is_rtl_tag`、`format_number`、`normalize_bcp47_tag` 散落在 `unbound-app` 等上层 crate，导致下层无 UI 模块无法直接复用。
5. **静态门禁缺口**：`check_ui_copy_hygiene.py` 未纳入 `justfile` `gate-check` 汇总目标，且未覆盖外置后的 `locales/**/*.toml` 词典。

## 核心决策

1. **零 UI / 零平台依赖核心叶子 crate `unbound-i18n`（`#2596`）**：
   - 统一承载 `Locale`、`AUTO_LOCALE_TAG`、`global_locale`、`set_global_locale`、`normalize_bcp47_tag`、`LayoutDirection`、`is_rtl_tag`、`format_number` 与唯一纯数据值类型 `LocalizedText`。
   - `unbound-theme` 与 `unbound-settings-core` 单向依赖 `unbound-i18n`，彻底无环。
   - **7 语种唯一内置标准**：`Locale::ALL` 覆盖 `en-US`/`zh-CN`/`zh-TW`/`ja-JP`/`ko-KR`/`de-DE`/`fr-FR`；严格沿用现有 `EnUs`/`ZhCn`/`ZhTw`/`JaJp`/`KoKr`/`DeDe`/`FrFr` 变体命名规则，避免无谓重命名 churn。
   - **单一 `LocalizedText` 契约**：`en: String` + `BTreeMap<String, String>`（小写连字符 BCP-47 映射），**生产环境彻底禁止 `From<&str>` / `From<String>`**（仅 `#[cfg(test)]` 可选保留）。

2. **纯 `build-dependencies` 代码生成器 `unbound-i18n-codegen`（`#2597`）**：
   - 提供 `CatalogConfig` 声明式 `build.rs` 入口（≤ 10 行接入）与 `DEFAULT_BUILTIN_LOCALES`，将 `locales/<bcp47>.toml`（支持单文件或分片目录）生成至 `OUT_DIR` 并由源码 `include!` 引入。
   - 内置 7 条编译期 error 级硬拦截规则：缺失必选语种、重复 key（含跨分片）、相对基准缺 key、多余/僵尸 key、空值/纯空白值、`{name}` 占位符集合跨语种严格一致（支持 `{{`/`}}` 字面量转义）、复数表 `.zero`/`.one`/`.other` 契约（`.other` 必选；基准未定义 `.zero` 时允许其他语种 `.zero` 省略 `{count}`）。
   - 默认生成零分配静态 `&'static str` + `Copy` + `const fn for_locale(locale: Locale) -> Self` 结构（如 `DevToolsStrings`）；并支持 `Cow` 覆写模式（`WelcomeStrings`）与 `emit_localized_text = true`（`SchemaI18n`）。

3. **自底向上 5 波零兼容层切换（Wave A–E，`#2596`–`#2605`）**：
   - **Wave A**：引入 `unbound-i18n` 与 `unbound-i18n-codegen`。
   - **Wave B**：`unbound-theme` 改 re-export `unbound-i18n`（保留 `DateTimeFormatter`）；`unbound-settings-core` 删除旧 `LocalizedText` 与 `REQUIRED_BUILTIN_LOCALES`，`schema_i18n` 迁入 7 语种 TOML。
   - **Wave C**：`unbound-widgets`、`unbound-devtools`（删 `DevToolsLocale`）、`unbound-welcome`、`unbound-settings`（删第二份 `LocalizedText`、转义 `{{...}}`、拆分 8 处 `.one`/`.other` 伪复数并修正 `unbound-installer-bridge` 导入）并行迁入 7 语种 `locales/*.toml`。
   - **Wave D**：瘦身 `unbound-app::i18n::I18nBundle` 仅保留运行时动态扩展/覆写职责，`apps/showcase` 演示页隔离为 crate 私有 `demo_pick` 后，彻底删除公共 `Locale::pick`。
   - **Wave E**：`check-ui-copy-hygiene` 补入 `justfile` `gate-check`，更新 `check_ui_copy_hygiene.py`（扫描 `crates/unbound-i18n/src/` 与 `locales/**/*.toml`）与 `check_settings_i18n_and_layout_hygiene.py`，落盘单份破坏性迁移指南 [2026-12-21-unified-unbound-i18n-system.md](../migrations/2026-12-21-unified-unbound-i18n-system.md) 与 `GLOSSARY.md` 更新。

4. **对既有 ADR 的修订说明**：
   - **ADR-0075**：`DevToolsLocale` 已合并至 `unbound_i18n::Locale`；`DevToolsStrings` 由双语源码常量表升级为 7 语种 TOML 编译期生成的 `Copy` 静态表，原源码翻译表 `//! lang-allow:` 注释随词条外置自然退场。
   - **ADR-0114**：`LocalizedText` 归属由 `unbound-settings` 迁移至 `unbound-i18n`，内置标准由 5 语种升级为 `Locale::ALL` 7 语种。
   - **ADR-0130**：`DateTimeFormatter` 沿用 `unbound-theme` 位置，底层 `Locale` 统一源自 `unbound-i18n`。

## 已否决方案及原因

- **将 i18n 并入 `unbound-theme` 或 `unbound-settings-core`**：`unbound-theme` 已依赖 `unbound-settings-core`，并入前者形成循环依赖，并入后者导致所有 UI/主题 crate 耦合设置核心与 `serde_json`。
- **保留 `DevToolsLocale`、重复 `LocalizedText`、`Locale::pick` 兼容别名**：违背零兼容层原则，持续允许双语硬编码逃逸。
- **维持 5/2 语种分裂标准或新建复杂 `//! lang-allow:` AST 校验器**：词条外置后问题自然清零，无需额外维护成本。
- **将 `Locale` 变体改为 `EnUS`/`ZhCN` 全大写后缀**：产生大量无谓重命名 churn，无实质架构收益。

## 权衡与后果

- **收益**：形成全仓唯一、零 UI/平台依赖、编译期 7 规则强校验的多语言基础设施，彻底消除双份定义、隐式单语转换与双语硬编码后门。
- **约束**：本次变更包含破坏性符号删除与归属迁移（零 Rust 兼容层），下游仓库须按 [2026-12-21-unified-unbound-i18n-system.md](../migrations/2026-12-21-unified-unbound-i18n-system.md) 单份迁移 ID 逐项适配并更新 `.pengj-templates/migrations.toml`。
- **后续深化（Spec `#2678`）**：`ResetTarget`、`unbound-updater-ui`、剩余手写 7 语种表外置、`ResetCleanupHostPolicy`、`MirrorSourcePreset` 本地化及 `scripts/check_i18n_escape_ratchet.py` 低水位棘轮见 [2026-12-22-i18n-reset-updater-hardening.md](../migrations/2026-12-22-i18n-reset-updater-hardening.md)。
