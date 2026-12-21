# ADR-0167：统一双轨骨架屏架构、结构化推导契约、`RedactionMode` 红框投影与静态门禁

- **状态**：已采纳（关联 Spec `#2621`、实现工单 `#2622` / `#2623` / `#2624` / `#2625`）
- **日期**：2026-12-21
- **交叉引用**：延伸与修订 [ADR-0110](0110-content-transition-host-scoped-freeze-and-loading-gate.md)、[ADR-0115](0115-framework-skeleton-and-tiered-loading.md)、[ADR-0165](0165-unified-focus-navigation-and-contract-gate.md)

## 背景

在 [ADR-0115](0115-framework-skeleton-and-tiered-loading.md) 落地物理像素统一波前扫光与分级加载门控后，结构化数据视图（详情表、树表、属性网格、虚拟网格等）与异构面板在加载态仍存在四类架构缺口：

1. **结构化视图预设缺失导致双层视觉冲突**：`SkeletonPreset` 仅涵盖基础列表与卡片网格，缺少与真实列头几何对齐的 `Table`、`Tree`、`PropertyGrid` 变体；下游应用在加载期容易退化为“转圈 + 两排矩形”或与外层 `CardGrid` 预设互相打架。
2. **缺少统一推导 trait 与契约声明**：12 个核心集合/列头描述符各自为政，既无接收视口上下文的 `SkeletonDerivable`，也无 `UiWidget::SKELETON_CONTRACT` 类型级契约与面向下游扩展的显式无默认值 `SkeletonPolicy<S>`。
3. **异构模板子树缺乏零业务侵入的投影轨道**：对于局部刷新或包含原子控件的面板，强制手写镜像骨架会引发几何漂移与双份维护成本；但若对空集合强跑依赖数据的 `content` 闭包又会产生空白或 panic。
4. **缺少静态防回退门禁**：新增或重构数据驱动集合容器时，缺乏自动校验 `SkeletonDerivable` 覆盖率与非默认 `SKELETON_CONTRACT` 显式声明的零编译门禁。

## 核心决策

1. **结构化骨架预设与真实列头保留原则（`#2622`）**：
   - 在 `crates/unbound-widgets/src/skeleton.rs` 为 `SkeletonPreset` 新增 `Table`（含 `SkeletonColumnSpec`、`ColumnSkeletonHint`、`header_height`、`row_height`、`leading_checkbox_width`、`show_header`、`gap`）、`Tree`、`PropertyGrid` 三个结构化变体。
   - **列头几何单一事实源（不变量 I5）**：结构化详情视图在列头 schema 已知时，加载期**保留真实 `ColumnHeaderBar`**，仅下方虚拟行体视口进入 `show_header: false` 的列对齐单行骨架作用域，避免整块骨架覆盖列头引发视觉跳变与几何脱节。

2. **契约层次与全量核心 Desc 推导（`#2622` / `#2623`）**：
   - `UiWidget` trait（`crates/unbound-widgets/src/ergonomics.rs`）新增**带默认值**的关联常量 `const SKELETON_CONTRACT: SkeletonContract = SkeletonContract::AutoRedact;`，枚举涵盖 `AutoRedact` / `Skip` / `RedactBounds` / `RedactChildren` / `Structured` / `Custom { reason }`，确保 200+ 叶子原子控件零机械补写成本。
   - `unbound-app`（`crates/unbound-app/src/content_transition.rs`）提供显式**无默认值**的 `SkeletonPolicy<S>`（`AutoDerived` / `Custom(S)` / `SyncInMemory`），强制下游扩展与宿主容器显式决策。
   - 统一推导 trait `SkeletonDerivable::derive_skeleton(&self, viewport: SkeletonViewport) -> SkeletonPreset`，接收视口几何上下文以覆盖固定列宽与流式网格两类计算；全部 12 个核心集合/列头 Desc（`ColumnHeaderBarDesc`、`TableDesc`、`DataGridDesc`、`TreeViewDesc`、`ListBoxDesc`、`VirtualGridDesc`、`VirtualMasonryDesc`、`DagTableDesc`、`PropertyGridDesc`、`TreeTableDesc`、`GenericDataTableDesc`、`ExcelColumnFilterTableDesc`）全量实现，**零存量豁免**。

3. **双轨骨架屏与 `SceneCollector` `RedactionMode`（`#2624`）**：
   - **轨道 1（空集合 / 虚拟化大列表）**：走 `SkeletonDerivable` → `SkeletonPreset::layout`，纯数学视口常数上限 $O(\text{Viewport})$，严禁在无数据时强跑依赖数据的 `content` 闭包（不变量 I3）。
   - **轨道 2（异构面板 / 局部刷新 / 含原子控件的模板子树）**：在 `SceneCollector`（`crates/unbound-widgets/src/scene_collector.rs`）通过 RAII 守卫提供 `with_redaction(mode, f)`，并在 `ViewBuilder`（`crates/unbound-app/src/view_builder/widgets.rs`）暴露 `redacted_skeleton_scope`。
   - 红框投影语义：
     - **零交互/语义泄露（不变量 I1）**：剥离 `hit` / `sub_hits` / `a11y` / `sub_a11y` / `focus_*` / `scroll_areas`，仅外层 `LoadingScope` 宿主保留唯一 `Role::Status` + `Live::Polite` + `busy`；
     - **同行字形聚合（Span Coalescing）**：同行 `Glyph` / `GlyphColor` 按 Y 重叠与 X 间距阈值聚合成行级骨架条，防止逐字图元爆炸；
     - `Image` 与图标（统一拦截投影）转为圆角骨架块；`Stroke` / `Shadow` / `Line` 静默丢弃；
     - **动效降级与扫光一致性（不变量 I2）**：`MotionCategory::Decorative` 关闭时严禁写入 `GRADIENT_LINEAR` 扫光 payload；开启时复用全局窗口级 `shimmer_phase` 与 `SKELETON_PERIOD = 1.8` 物理像素统一波前。

4. **静态契约门禁与文档收口（`#2625`）**：
   - 新增 `scripts/check_skeleton_contract.py`（支持 `--self-test`），强校验：
     - R1（零豁免）：上述全部 12 个核心集合/列头 Desc 必须实现 `SkeletonDerivable`；
     - R2：全仓 `crates/` 与 `apps/` 下声明 `FocusContract::VirtualCollection` / `FocusContract::TreeView` 或位于集合容器模块中的 `impl ... UiWidget for ...` 必须显式声明非默认 `SkeletonContract::Structured` 或 `SkeletonContract::Custom { reason }`。
   - 接入 `just check-skeleton-contract`、`just gate-check` 与 `.github/workflows/gate.yml`，并同步迁移账本与术语表。

## 已否决方案及原因

- **整块骨架覆盖列头**：否决。列头不依赖异步内容，覆盖会制造视觉跳变与几何脱节。
- **全仓 `UiWidget` 无默认值 `const SKELETON_CONTRACT`**：否决。对 200+ 叶子原子控件造成机械补写风暴；带默认值 `AutoRedact` 结合静态门禁即可锁死集合容器。
- **纯静态脚本、不引入类型级契约**：否决。缺乏 `SkeletonContract` 与 `SkeletonPolicy<S>` 的类型级强声明语义。
- **`SkeletonDerivable` 不接收视口上下文**：否决。无法支持依赖运行期视口计算列数与行数上限的虚拟网格/瀑布流容器。
- **强迫单一红框轨道执行空集合 `content` 闭包**：否决。无数据时易空白或 panic，且逐字图元若无 Span Coalescing 会引发性能退化。
- **强拆专业化流式/采样占位为通用表格骨架**：否决。缓存缺块视图与音频波形采样列属于领域专用流式占位，强行通用化会损失语义并扩大无关变更面。

## 权衡与后果

- **收益**：核心集合与异构面板共享统一的双轨骨架架构，加载期列头稳定、空集合零崩溃、动效降级与无障碍语义严格收敛，并由静态门禁防回退。
- **约束与豁免**：下游应用须按 [2026-12-21-unified-skeleton-contract-and-redaction.md](../migrations/2026-12-21-unified-skeleton-contract-and-redaction.md) 完成迁移；专业化流式/采样占位（如十六进制缺块视图、音频波形采样列）以 `SkeletonContract::Custom { reason }` 方式明确保留。当前 R2 中对 `ergonomics.rs`（5 个集合 `impl UiWidget`）与 `hex_view.rs`（`HexViewDesc`）登记了显式临时存量豁免，待后续单点 PR 补齐 `const SKELETON_CONTRACT` 后清空。
