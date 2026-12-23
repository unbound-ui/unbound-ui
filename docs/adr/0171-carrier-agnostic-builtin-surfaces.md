# ADR-0171：载体无关的 Layer 2 内置界面聚合子系统（`unbound-surfaces`）

- **状态**：已采纳（关联 Spec `#2747`，工单 `#2748`–`#2756`）
- **日期**：2026-12-23
- **编号说明**：Spec `#2747` 起草时曾暂拟 `ADR-0170`；集成阶段 `origin/main` 已先合入托管背景架构决策 `0170-managed-background-single-track-select-and-layered-backdrop-host.md`（提交 `39b6178c`），为保证 ADR 编号唯一性，本决策顺延定编为 `ADR-0171`。
- **交叉引用**：延伸 [ADR-0062](0062-explicit-scroll-persistence-contract.md)、[ADR-0165](0165-unified-focus-navigation-and-contract-gate.md)、[ADR-0166](0166-event-routing-scroll-and-layer-unification.md)、[ADR-0168](0168-unified-compile-time-i18n-system.md)

## 背景

桌面应用与宿主工具普遍需要任务中心、历史记录面板、性能诊断中心与命令面板四类高频内置界面。此前框架已提供底层 `TaskHudState`、`TopologyUndoStack`、遥测快照（`PerformanceSnapshot` / `RamLedger` / `VramLedgerSnapshot`）与 `CommandPaletteState`，但缺乏一层**载体无关、可按需裁剪、编译期 7 语种校验且与既有组件同源**的内置界面聚合子系统；同时设置页 `Shortcuts` 标题仍为 5 语种且缺少控制器级直达方法。

如果由各下游桌面应用/宿主各自编写平行视图与状态机，会产生三类长期问题：

1. **状态漂移与语义分叉**：浮动任务进度坞与完整任务中心面板各自维护列表、去重与历史归档，容易出现同帧不一致。
2. **宿主外壳强耦合**：若内置界面默认占领 `WorkspaceWindowShell` 或标签栏，或把下游业务概念写入框架层，会限制不同宿主的布局与裁剪自由度。
3. **跨层循环依赖**：若让 `unbound-app` / `unbound-widgets` / `unbound-settings` 反向依赖聚合界面 crate，将破坏既有的分层编译与按需裁剪契约。

## 核心决策

### 1. Layer 2 单向聚合与门面默认开启

- 新增聚合 crate `crates/unbound-surfaces`，严格置于 **Layer 2**：仅依赖 `unbound-app`、`unbound-widgets`、`unbound-workspace`、`unbound-i18n`、`unbound-icons`、`unbound-theme` 与 `serde`。
- **零反向依赖**：`unbound-app`、`unbound-widgets`、`unbound-settings`、`unbound-welcome`、`unbound-updater-ui` 均不得依赖 `unbound-surfaces`。
- 4 个功能子模块由默认全开的 Cargo feature 控制：`task-center`、`history-panel`、`perf-center`、`command-palette`。
- 顶层门面 `crates/unbound-ui` 通过默认开启的 `surfaces` feature 以 `pub mod surfaces` 重导出 `unbound-surfaces` 全部公共类型，满足 `check_facade_reexports.py` 闭包校验；下游使用 `default-features = false` 可按需裁剪。

### 2. 零重依赖只读描述符与载体无关硬约束

- 根模块常驻零重依赖的 `BuiltinSurfaceId` 与 `BuiltinSurfaceDescriptor`，覆盖 4 个新内置界面及 `Settings` / `Welcome` / `Updater` 三个可选宿主界面的元数据构造器（7 语种 `LocalizedText`、默认 `FluentIcon` 与纯展示型建议快捷键提示）。
- **零默认占领外壳**：`unbound-surfaces` 绝不自动向 `WorkspaceWindowShell`、标签栏或全局热键注册任何入口，挂载载体（标签页、独立窗口、侧栏、抽屉、弹窗、菜单或快捷键）完全由下游宿主决定。

### 3. `TaskCenter` 与 `TaskHudState` 同源真相源

- 不新建平行的任务中心状态机，继续以 `unbound_widgets::TaskHudState` / `TaskActivityItem` 作为唯一数据源。
- 在 `unbound-widgets` 中仅做向后兼容增量：补齐默认上限 `64`（可配置）的 `history` 环形归档、`retryable` 标记、`TaskAction::{Cancel, Retry, Dismiss, ClearHistory}` 命令事件、可扩展 `detail` / `badge` 槽位与 `TaskStatus` 的 7 语种文案入口。
- `TaskCenter` 视图直接借用 `&TaskHudState` 渲染，`TaskHud` 与 `TaskCenter` 同帧零漂移。

### 4. `HistoryPanel` 只读树投影与双形态视图

- 在 `crates/unbound-workspace/src/undo.rs` 的 `TopologyUndoStack` 上仅新增只读切片访问器 `undo_entries(&self) -> &[TopologySnapshot]` 与 `redo_entries(&self) -> &[TopologySnapshot]`，保持序列化格式、纯拓扑栈职责与 `DEFAULT_TOPOLOGY_UNDO_LIMIT = 64` 语义不变。
- `history_panel` 模块定义域名无关的 `HistoryNodeProjection`、`HistoryFlatRow`、`HistoryTreeSnapshot` 与 `topology_undo_to_history_snapshot` 只读适配器，提供 `HistoryPanelMode::{Embedded, Floating}` 双形态（悬浮含安全区钳制偏移）、等高虚拟滚动窗口（含 `dataset_epoch` 防 Ghost）与 `HistoryPanelEvent::{JumpTo, Undo, Redo, Clear}`。

### 5. `PerformanceCenter` 与 `CommandPaletteHost` 扩展边界

- `PerformanceCenter` 复用既有遥测快照、RAM/VRAM 账本与消费者位掩码，通过 `PerformanceCenterHooks`、`PerfExtensionKpi`、`PerfExtensionCard` 与纯内存 `PerfExperimentFlag` 向宿主开放扩展槽，不耦合具体业务诊断火焰树或持久化实验配置。
- `CommandPaletteHost` 封装 `CommandPaletteState`、`CommandRegistry` / `KeymapOverrides` 与 `recency` 权重追踪，遵循 IME 组合态保护与统一 `Overlay` / `Esc` 退栈焦点归还契约（ADR-0165/0166）。

### 6. 7 语种编译期 i18n 与设置快捷键直达收口

- `unbound-surfaces` 从 Day 1 接入 `unbound-i18n-codegen` 编译期 7 语种（`EnUs`、`ZhCn`、`ZhTw`、`JaJp`、`KoKr`、`DeDe`、`FrFr`）TOML 词典校验，严禁硬编码自然语言字面量或新增 `lang-allow:` 豁免。
- 将 `unbound-settings` 中 `Shortcuts` 标题升级至 7 语种，并在 `SettingsController` 新增 `open_shortcuts_page(&mut self)` 直接复用既有导航路由。

## 已否决方案及原因

- **新建独立 `TaskCenterState` 并与 `TaskHudState` 双向同步**：双状态源易引发同帧状态漂移、去重与留存计时不一致。
- **在 `unbound-surfaces` 中直接依赖 `unbound-settings` / `unbound-welcome` / `unbound-updater-ui`**：增加跨子系统耦合，破坏可选模块按需裁剪能力。
- **为 `BuiltinSurfaceDescriptor` 单独拆分 micro-crate**：过度拆分，常驻 `unbound-surfaces` 根模块即可实现零重依赖共享。
- **在 `TopologyUndoStack` 内直接保存时间戳或树形分支**：破坏既有序列化兼容性与纯拓扑栈职责边界。
- **本次同步跨仓迁移下游宿主应用**：影响范围过大，应与下游子模块指针升级解耦，本次仅提供通用迁移对照指南。

## 权衡与后果

- **收益**：下游桌面应用/宿主可通过单一门面 `unbound_ui::surfaces` 快速按需集成四类标准化内置界面与统一元数据，保持同源零漂移、7 语种编译期保障与载体无关的架构弹性。
- **约束**：新增界面相关路径已同步登记至 `.github/visual-manifest.toml` 的 `ui_paths` 与 `watch_paths`；后续扩展具体业务诊断视图或快捷键冲突表必须在宿主层通过扩展槽注入，严禁回流进 `unbound-surfaces`。
