---
id: 2026-12-24-font-unification-and-system-font-settings
kind: breaking
crates:
  - unbound-text
  - unbound-theme
  - unbound-settings-core
  - unbound-app
  - unbound-settings
adrs: []
summary: 统一东亚字体回退与多字重冷启动加载链路，公开系统字体枚举 API，扩展三槽字体设置模型与运行时缓存全链路失效，并在设置页接入系统字体搜索、筛选与实时排版预览。
verification:
  - cargo fmt --all -- --check
  - python3 scripts/check_focus_contract.py
  - cargo clippy --no-deps -p unbound-text --all-features --tests -- -D warnings
  - cargo clippy --no-deps -p unbound-theme -p unbound-settings-core -p unbound-app -p unbound-settings --lib -- -D warnings
  - cargo test -p unbound-text --all-features --lib
  - cargo test -p unbound-settings --lib
  - cargo test -p unbound-settings-core --lib
  - cargo test -p unbound-theme --lib
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`unbound-text` — 东亚字体回退统一与系统字体枚举**：
  - Windows 冷启动阶段同步加载 `msyhbd.ttc`（Bold 700）与 `msyhl.ttc`（Light 290），Linux / WSL2 同步加载 `NotoSansCJK-Bold.ttc` / `msyhbd.ttc` + `msyhl.ttc`，消除中文文本字重分裂与混排回退；
  - 将 `cjk_family_override` 升级为 `Option<String>`，将 `resolve_east_asian_family` 与 `split_east_asian` 统一接入 `prepare_buffer` 与 `shape_rich`，保留等宽字体与自定义拉丁字体下的东亚回退，并为 `shape_rich` 接入按字重桶判断的 `east_asian_fallback_missing()`；
  - 公开 `SystemFontFamily`、`enumerate_font_families`、`SharedFontDb::list_system_font_families` 与 `global_system_font_families`。
- **`unbound-theme` / `unbound-settings-core` / `unbound-app` — 三槽字体模型与全链路缓存失效**：
  - `FontSettings` 新增 `pub cjk_font_family: Option<String>`（带 `#[serde(default)]` 向后兼容反序列化）；
  - `DisplaySection` 新增 `#[serde(default)] pub cjk_font: String`；
  - `UiContext` 新增 `cjk_font_family()` / `set_cjk_font_family()` / `effective_cjk_family()`，`AppRuntime` 在三槽字体任一变更时清空 `glyph_cache` 并触发全量重建。
- **`unbound-settings` — 字体与排版设置面板升级**：
  - 展开「字体与排版」卡片时后台无阻塞加载系统字体库；新增实时排版预览、支持中英文与拼音的系统字体搜索框、三槽动态系统字体下拉选择器、缺失字体回退提示与「恢复默认」按钮；同步补齐 7 个 locale 词条。

## 迁移步骤

1. 下游代码若使用字面量构造 `FontSettings { ... }` 或 `DisplaySection { ... }` 且未写 `..Default::default()`，请补充 `cjk_font_family: None`（或 `cjk_font: String::new()`）或改用 `..Default::default()`。
2. 已有 JSON/TOML 配置文件无需迁移，`cjk_font_family` / `cjk_font` 默认回退为空（跟随系统语言默认东亚字体）。
3. 仅依赖 `unbound-ui` 文本渲染而未直接构造上述结构体的下游应用（如安装器），升级 `unbound-ui` rev 后即可自动获得统一的东亚字体回退与字重修复。
