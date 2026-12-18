---
id: 2026-12-19-unified-splitter-bar-primitive
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
  - unbound-devtools
  - unbound-ui
adrs:
  - "0050"
  - "0113"
  - "0132"
  - "0140"
summary: 抽出全仓唯一分割条原语 SplitterBar 与 emit_splitter_bar 并在 unbound-ui 顶层完整重导出，统一 SplitPane、MultiSplit、WorkspaceShell、VerticalTabStrip 与 DevTools 分割条视觉/交互/无障碍规范，彻底删除旧私有常量 VERTICAL_STRIP_RESIZE_HANDLE_WIDTH 及手写分割条实现，并接入零编译 Resize 光标白名单门禁 check_splitter_hygiene.py。
verification:
  - cargo fmt --all -- --check
  - python3 scripts/check_splitter_hygiene.py --self-test
  - python3 scripts/check_splitter_hygiene.py
  - python3 scripts/check_migration_snippets.py
  - python3 scripts/check_a11y_coverage.py
  - python3 scripts/check_facade_reexports.py
  - python3 scripts/check_drag_guard_hygiene.py
  - just gate-check
  - cargo check -p showcase --bin showcase
  - cargo nextest run --no-tests=fail -p unbound-widgets -E 'test(splitter_bar) | test(split_pane) | test(stable_shape)'
  - cargo nextest run --no-tests=fail -p unbound-devtools -E 'test(splitter_unification)'
  - cargo nextest run --no-tests=fail -p unbound-app --test integration_c -E 'test(devtools_splitter_host_2259)'
  - cargo nextest run --no-tests=fail -p unbound-app --test integration_d -E 'test(workspace_splitter_bar) | test(devtools_inspector)'
  - cargo nextest run --no-tests=fail -p showcase --test integration -E 'test(splitter_bar)'
---

## 变更摘要

- **`unbound-widgets` — 唯一分割条底层原语与声明式控件（#2257）**：
  - 新增 `splitter_bar` 模块并在根级导出 `SplitterBar`、`SplitterBarDesc`、`SplitterBarState`、`SplitterBarTokens`、`SplitterLineAlign`（`Center` / `StartEdge` / `EndEdge`）、`SplitGripStyle`（`Dots` / `Pill` / `None`）、`emit_splitter_bar`、`splitter_cursor`、`SPLIT_HANDLE`（`8.0px`）与 `SPLIT_DIVIDER`（`1.0px`）；
  - 锁定全仓不变量：`8.0px` 命中热区、空闲 `1px Token::DIVIDER` → 悬停/按压/拖拽 `2px Token::PRIMARY` → 磁吸 `3px Token::PRIMARY`、恒定图元数占位（`idle_visible = false` 空闲态使用 `Token::NONE` 遵守 `ADR-0132`）、强制 `Role::Splitter` 无障碍语义与焦点环（遵守 `ADR-0113`），以及 `SplitterBar` 声明式控件内置 `DirectManipulation` 0ms 豁免拖拽与双击复位（遵守 `ADR-0140`）；
  - `SplitPane`（保持 `GridSplitter` `Pill` + `show_divider = false` Parity 契约）与 `MultiSplit`（升级为每根 gutter 独立发射 `sub_hits` 与 `a11y_children`）内部收口为调用 `emit_splitter_bar`。
- **`unbound-ui` — 顶层 Facade 完整重导出（#2257）**：
  - `crates/unbound-ui/src/lib.rs` 顶层显式重导出 `SplitterBar`、`SplitterBarDesc`、`SplitterBarState`、`SplitterBarTokens`、`SplitterLineAlign`、`SplitGripStyle`、`emit_splitter_bar`、`SPLIT_HANDLE`、`SplitPane*`、`emit_split_pane*` 与 `emit_multi_split`，外部桌面应用仅导入 `unbound_ui::*` 即可开箱复用。
- **`unbound-app` & `unbound-devtools` — 全仓消费收口与破坏性清理（#2258 / #2259 / #2260）**：
  - `WorkspaceShell` N 路分屏（`N >= 3`）改为直接使用 `SplitterBar` 控件，彻底删除私有 `MultiSplitGutterWidget`；
  - `VerticalTabStripWidget` 右边缘调宽切换至 `emit_splitter_bar`（`SplitterLineAlign::EndEdge` + `SplitGripStyle::None` + `idle_visible = false`），彻底删除旧常量 `VERTICAL_STRIP_RESIZE_HANDLE_WIDTH`（统一收口至 `SPLIT_HANDLE`）；
  - `unbound-devtools`（Elements / Perf / Console / Frame / VRAM 全部内外分割条，含补齐 `vram_emit.rs` 外边缘拖拽柄）与 `apps/showcase/src/standalone_demo.rs` 全部迁移至 `emit_splitter_bar`，并统一补齐 hover/drag 高亮、双击复位默认值与 `Role::Splitter` 无障碍语义。
- **静态防回潮门禁（#2261）**：
  - 新增零编译门禁脚本 `scripts/check_splitter_hygiene.py` 并接入 `just gate-check` 与 `.github/workflows/gate.yml`，扫描全仓 `crates/` 与 `apps/` 生产代码中对 `ResizeEastWest` / `ResizeNorthSouth` 的非白名单引用以及旧手写分割条符号回潮。

## 迁移步骤

1. **移除对 `VERTICAL_STRIP_RESIZE_HANDLE_WIDTH` 的引用（破坏性变更）**：若下游代码曾直接引用 `VERTICAL_STRIP_RESIZE_HANDLE_WIDTH`，请替换为 `unbound_ui::SPLIT_HANDLE`（`8.0`）。
2. **自定义分栏或侧栏调宽请统一改用 `SplitterBar` / `emit_splitter_bar`**：
   - 声明式控件场景直接构造 `SplitterBar` 并通过 `unbound_ui::*` 导入；
   - 低层自定义发射场景使用 `SplitterBarDesc::horizontal(rect)` / `SplitterBarDesc::vertical(rect)` 配合 `.with_align(...)`、`.with_grip_style(...)`、`.with_idle_visible(...)` 并调用 `emit_splitter_bar`，避免手写 `CursorKind::ResizeEastWest` / `CursorKind::ResizeNorthSouth` 命中热区与细线绘制。
3. **验证现有 `SplitPane` / `MultiSplit` / `WorkspaceShell` 调用方**：已有调用方无需改动业务接口即可自动获得统一 `8.0px` 热区、hover/drag 2px 高亮、磁吸 3px、双击复位与 `Role::Splitter` 无障碍语义。
