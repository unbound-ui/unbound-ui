---
id: 2026-12-19-context-menu-text-copy-fallback
kind: new-system
crates:
  - unbound-app
  - unbound-devtools
adrs:
  - ADR-0073
summary: 为 BuiltinTextContextMenu 引入稳定语义标识（builtin.copy_text / builtin.select_all）、Selectable / CopyOnly 双模式及静态文本几何反查回退（TextHitSpan）；不向业务自定义右键菜单自动注入 builtin.copy_text。
verification:
  - python3 scripts/check_migration_snippets.py
  - cargo clippy --no-deps -p unbound-app -p unbound-devtools --all-targets -- -D warnings
  - cargo nextest run -p unbound-app
---

## 变更摘要

- **内置文本右键菜单语义 ID 化**：在 `unbound-app/src/text_copy_fallback.rs` 中定义 `BUILTIN_COPY_TEXT_MENU_ID = "builtin.copy_text"` 与 `BUILTIN_SELECT_ALL_MENU_ID = "builtin.select_all"`，取消对文案或固定菜单下标的路由耦合。
- **`Selectable` / `CopyOnly` 双模式**：引入 `BuiltinTextContextMenuMode::{Selectable, CopyOnly}`；可选文本控件展示 `Copy` + `Select All`，静态文本经几何反查回退（`TextHitSpan`）命中时仅展示 `Copy`。
- **业务菜单零侵入**：框架不向业务自定义右键菜单自动注入 `builtin.copy_text`。

## 迁移步骤

1. 若宿主或测试此前通过固定下标匹配内置文本右键菜单项，请改为匹配语义 ID `builtin.copy_text` / `builtin.select_all`。
2. 无需改动既有业务自定义上下文菜单构建逻辑。
