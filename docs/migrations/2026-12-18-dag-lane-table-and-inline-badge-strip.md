---
id: 2026-12-18-dag-lane-table-and-inline-badge-strip
kind: new-system
crates:
  - unbound-theme
  - unbound-icons
  - unbound-dag-layout
  - unbound-widgets
  - unbound-ui
adrs:
  - "0145"
  - "0062"
  - "0078"
  - "0107"
summary: 新增零 UI 依赖纯 Rust 流式 DAG 泳道布局库（unbound-dag-layout）、三主题对比度校准泳道令牌（Token::DAG_LANE_0..=7 与 Token::dag_lane）、标准 T0 单色图标 FluentIcon::GitBranch、行内多徽标溢出折叠原语（InlineBadgeStrip）、单滚动宿主虚拟化泳道表格（DagTable），并经 unbound-ui Facade 完整重导出。
verification:
  - cargo fmt --all -- --check
  - just gate-check
  - cargo clippy --no-deps -p unbound-theme -p unbound-icons -p unbound-dag-layout -p unbound-widgets -p unbound-ui -p showcase --all-targets -- -D warnings
  - cargo check -p showcase --bin showcase
  - cargo nextest run -p unbound-theme -p unbound-icons -p unbound-dag-layout -p unbound-widgets -p unbound-ui -p showcase
---

## 变更摘要

- **`unbound-theme` — 8 槽三主题泳道调色板令牌（#2203）**：
  - 紧接槽位 156 分配 `Token::DAG_LANE_0..=7`（槽位 `157..=164`），新增 `Token::dag_lane(usize)` 安全取模访问器，覆盖 Light / Dark / HighContrast 三主题图形对比度校准。
- **`unbound-icons` — 标准 T0 单色分支拓扑图标（#2203）**：
  - 新增 20×20 光学规范、`1.5px` 描边的 `FluentIcon::GitBranch`。
- **`unbound-dag-layout` — 零 UI 依赖纯 Rust 流式泳道布局库（#2203）**：
  - 新增独立 workspace crate `unbound-dag-layout`（仅依赖 `smallvec` 与 `rustc-hash`），提供 `DagLayoutEngine::push_batch`、`DagInputNode`、`DagRowLayout`、`DagEdgeSegment`（含预留 `TruncatedJump`）、`DagNodeGlyph`、`EdgeStyle` 与 `DagOpenTail`。
- **`unbound-widgets` — `InlineBadgeStrip` 与 `DagTable`（#2204）**：
  - 新增 `inline_badge_strip` 模块（`measure_inline_badge_strip` / `emit_inline_badge_strip` / `inline_badge_overflow_node`），支持单枚 `140px` 省略、主列 `<= 45%` 宽度封顶与优先级 `+N` 折叠；
  - 新增 `dag_table` 模块（`DagTableDesc` / `DagTableState` / `emit_dag_table` / `merge_passthrough_runs` / `recommended_lane_column_width`），支持单滚动宿主虚拟化、冻结泳道列拖拽调宽、Balanced `32px` / Compact `28px` 双密度、高对比度 `2.5px` + 几何双编码、Stable Shape 恒定行级槽位与 6 类解耦事件。
- **`unbound-ui` & `showcase` — Facade 重导出与交互演示页（#2205）**：
  - `unbound-ui` 根模块统一重导出 `unbound_dag_layout`、`dag_table`、`inline_badge_strip` 全部公开符号及 `FluentIcon::GitBranch`；
  - Showcase 新增 `PageId::DagTable` 交互演示页与 `dag_table_demo` 集成测试分片，同步落盘 `ADR-0145` 与 `GLOSSARY.md` 术语条目。

## 迁移步骤

1. **100% 增量新增，现有调用方零破坏**：无需修改任何既有代码即可升级依赖。
2. **后台线程预计算拓扑布局**：纯后台模块可直接依赖 `unbound-dag-layout`（零 UI/GPU/Text 依赖），按批调用 `DagLayoutEngine::push_batch` 并将产出的 `DagRowLayout` 切片交付 UI 线程。
3. **桌面应用集成 DAG 泳道表格与多徽标折叠条**：外部桌面应用直接从 `unbound_ui` 导入 `DagTableDesc`、`DagTableState`、`emit_dag_table`、`InlineBadgeStripDesc`、`measure_inline_badge_strip`、`emit_inline_badge_strip` 与 `FluentIcon::GitBranch`，无需直接依赖底层内部 crate；构造 `DagTableDesc` 时按 ADR-0062 显式声明 `ScrollPersistence`。
