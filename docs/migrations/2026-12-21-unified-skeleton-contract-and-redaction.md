---
id: 2026-12-21-unified-skeleton-contract-and-redaction
kind: new-system
crates:
  - unbound-app
  - unbound-widgets
adrs:
  - ADR-0110
  - ADR-0115
  - ADR-0165
  - ADR-0167
summary: 统一双轨骨架屏架构与契约收口：SkeletonPreset 新增 Table/Tree/PropertyGrid；UiWidget 新增带默认 AutoRedact 的 const SKELETON_CONTRACT；新增 SkeletonDerivable 与 12 个核心集合/列头 Desc 全量实现；unbound-app 新增无默认 SkeletonPolicy<S>；SceneCollector 新增 RedactionMode 与 Span Coalescing；ViewBuilder 暴露 redacted_skeleton_scope；接入 check_skeleton_contract.py 静态门禁。
verification:
  - python3 scripts/check_skeleton_contract.py --self-test
  - python3 scripts/check_skeleton_contract.py
  - cargo nextest run -p unbound-widgets
  - cargo nextest run -p unbound-app --lib --tests
---

## 变更摘要

本次迁移账本汇总工单 `#2622`–`#2625`（ADR-0167）引入的双轨骨架屏架构与契约门禁：

| 工单 | 领域 | 变更类型 | 核心变化 |
| :--- | :--- | :--- | :--- |
| `#2622` | 核心类型与预设 | `new-system` | `SkeletonPreset` 新增 `Table` / `Tree` / `PropertyGrid`；新增 `SkeletonContract`、`SkeletonDerivable`、`SkeletonViewport`、`SkeletonColumnSpec`、`ColumnSkeletonHint`；`UiWidget` 新增带默认值 `const SKELETON_CONTRACT = SkeletonContract::AutoRedact`；`unbound-app` 新增无默认值 `SkeletonPolicy<S>`。 |
| `#2623` | 全量集合推导实现 | `feat` | 全部 12 个核心集合/列头 Desc（`ColumnHeaderBarDesc`、`TableDesc`、`DataGridDesc`、`TreeViewDesc`、`ListBoxDesc`、`VirtualGridDesc`、`VirtualMasonryDesc`、`DagTableDesc`、`PropertyGridDesc`、`TreeTableDesc`、`GenericDataTableDesc`、`ExcelColumnFilterTableDesc`）全量实现 `SkeletonDerivable`（零豁免）。 |
| `#2624` | 红框投影轨道 | `new-system` | `SceneCollector` 新增 `RedactionMode` 与 `with_redaction`（剥离交互/语义/焦点、同行 `Glyph` Span Coalescing、动效降级与统一扫光波前）；`ViewBuilder` 暴露 `redacted_skeleton_scope`。 |
| `#2625` | 静态门禁与文档 | `chore` | 新增 `scripts/check_skeleton_contract.py`（含 `--self-test`），接入 `just check-skeleton-contract`、`just gate-check` 与 `.github/workflows/gate.yml`；新增 `ADR-0167` 与本迁移账本并同步 `GLOSSARY.md`。 |

## 公开 API 重导出清单

### `unbound_widgets` 与 `unbound_app`
- `SkeletonContract`（`crates/unbound-widgets/src/skeleton.rs`，经 `unbound_widgets` 与 `unbound_app` 重导出）
- `SkeletonDerivable`（`crates/unbound-widgets/src/skeleton.rs`，经 `unbound_widgets` 与 `unbound_app` 重导出）
- `SkeletonViewport`（`crates/unbound-widgets/src/skeleton.rs`，经 `unbound_widgets` 与 `unbound_app` 重导出）
- `SkeletonColumnSpec`（`crates/unbound-widgets/src/skeleton.rs`，经 `unbound_widgets` 与 `unbound_app` 重导出）
- `ColumnSkeletonHint`（`crates/unbound-widgets/src/skeleton.rs`，经 `unbound_widgets` 与 `unbound_app` 重导出）
- `SkeletonPreset::{Table, Tree, PropertyGrid}`（`crates/unbound-widgets/src/skeleton.rs`，经 `unbound_widgets` 与 `unbound_app` 重导出）
- `RedactionMode`（`crates/unbound-widgets/src/scene_collector.rs`，经 `unbound_widgets` 与 `unbound_app` 重导出）

### `unbound_app`
- `SkeletonPolicy<S = ()>`（`crates/unbound-app/src/content_transition.rs`，无 `Default` 实现，强制显式声明 `AutoDerived` / `Custom(S)` / `SyncInMemory`）
- `ViewBuilder::redacted_skeleton_scope`（`crates/unbound-app/src/view_builder/widgets.rs`）

## 下游迁移指引

### 1. 结构化详情视图：保留真实 `ColumnHeaderBar` + 行体 `derive_skeleton`
- **Before**: 下游应用在目录/表格加载期对整块详情视图使用通用 `SkeletonPreset::CardGrid` 或 `SkeletonPreset::List { show_leading: true }`，或叠加 spinner 导致“圆圈 + 两排矩形”双重冲突。
- **After**:
  1. 在列头 schema 已知时，**加载期保留真实 `ColumnHeaderBar`**，避免覆盖列头导致视觉跳变；
  2. 仅下方虚拟行体视口进入骨架作用域，直接调用 `column_header_bar_desc.derive_skeleton(viewport)`（产出 `show_header: false` 的列对齐 `SkeletonPreset::Table`），使行体骨架列宽与可见列集合严格源自同一 `ColumnHeaderBarDesc`；
  3. 清理旧页面级 `CardGrid` / `tiered_spinner_to_skeleton` 与视图层退化为 `List` 的双重占位逻辑。

### 2. 异构面板 / 局部刷新模板子树：接入 `redacted_skeleton_scope`
- 对无法由单一集合 Desc 表达的异构详情面板，使用 `ViewBuilder::redacted_skeleton_scope` 包裹现有模板子树，框架自动执行：
  - 外层唯一 `Role::Status` + `Live::Polite` + `busy` 播报；
  - 子树零交互、零独立无障碍与焦点泄露；
  - 同行字形 Span Coalescing 聚合与统一波前扫光（自动遵循 `MotionCategory::Decorative` 降级）。

### 3. 下游扩展容器显式声明契约
- 对实现 `UiWidget` 的虚拟集合/树形控件，显式覆盖非默认 `const SKELETON_CONTRACT: SkeletonContract = SkeletonContract::Structured;`（或带理由的 `SkeletonContract::Custom { reason }`）；
- 对接入内容切换宿主的扩展容器，显式提供无默认值的 `SkeletonPolicy<S>`。

### 4. 专业化流式/采样占位豁免说明
- 下游应用中具有高专业化领域语义的流式/采样占位（如只读十六进制对比视图的缺缓存块索引、音频波形视图的采样列占位）**明确保留原专用实现**，不强行抽象为通用表格/列表骨架；如需纳入契约，请显式声明 `SkeletonContract::Custom { reason: "..." }`。

## 验证要点

- `python3 scripts/check_skeleton_contract.py --self-test`
- `python3 scripts/check_skeleton_contract.py`
- `cargo nextest run -p unbound-widgets`
- `cargo nextest run -p unbound-app --lib --tests`
