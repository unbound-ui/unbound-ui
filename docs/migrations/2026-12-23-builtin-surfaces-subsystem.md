---
id: 2026-12-23-builtin-surfaces-subsystem
kind: new-system
crates:
  - unbound-surfaces
  - unbound-ui
  - unbound-widgets
  - unbound-workspace
  - unbound-settings
adrs:
  - ADR-0171
summary: 新增载体无关 Layer 2 内置界面聚合子系统 unbound-surfaces（BuiltinSurfaceDescriptor、TaskCenter、HistoryPanel、PerformanceCenter、CommandPaletteHost），经 unbound-ui 默认 surfaces feature 重导出，补齐 TaskHudState 归档/动作、TopologyUndoStack 只读切片与 SettingsController::open_shortcuts_page。
verification:
  - python3 scripts/check_facade_reexports.py
  - python3 scripts/check_focus_contract.py
  - python3 scripts/check_no_hardcoded_shortcuts.py
  - python3 scripts/check_settings_i18n_and_layout_hygiene.py
  - python3 scripts/check_ui_copy_hygiene.py
  - python3 scripts/check_i18n_escape_ratchet.py
---

# 迁移账本：载体无关内置界面子系统 `unbound-surfaces` 接入指南（ADR-0171）

- **日期**: 2026-12-23
- **关联 ADR**: `docs/adr/0171-carrier-agnostic-builtin-surfaces.md`
- **影响范围**: 需要任务中心、历史记录面板、性能诊断中心、命令面板浮层或快捷键直达入口的下游桌面应用/宿主

## 变更摘要

1. **新增 `unbound-surfaces`（Layer 2 聚合子系统）**：
   - 默认全开 `task-center`、`history-panel`、`perf-center`、`command-palette` 四个 Cargo feature。
   - 根模块常驻零重依赖的 `BuiltinSurfaceId`、`BuiltinSurfaceDescriptor` 与 7 语种编译期生成的 `SurfaceStrings`。
   - **零默认占领外壳**：不自动向 `WorkspaceWindowShell`、标签栏或全局热键注册入口。
2. **顶层门面 `unbound-ui` 重导出**：
   - 新增默认开启的 `surfaces` feature，以 `pub mod surfaces` 重导出 `unbound-surfaces` 全部公共类型。
   - 下游若不需要内置界面子系统，可设置 `default-features = false` 按需裁剪。
3. **最小向后兼容底层增量**：
   - `unbound-widgets`：`TaskHudState` 补齐默认上限 `64`（可配置）的 `history` 环形归档、`retryable`、`TaskAction::{Cancel, Retry, Dismiss, ClearHistory}` 与 `TaskStatus` 7 语种文案入口。
   - `unbound-workspace`：`TopologyUndoStack` 仅新增只读切片访问器 `undo_entries(&self)` 与 `redo_entries(&self)`，序列化结构与默认上限 `64` 不变。
   - `unbound-settings`：`Shortcuts` 标题升级至 7 语种；`unbound_ui::settings::SettingsController` 新增 `open_shortcuts_page(&mut self)` 直接复用既有导航路由。

## 下游桌面应用/宿主接入与迁移对照

1. **确认依赖与按需裁剪**：
   - 默认依赖 `unbound-ui` 即可通过 `unbound_ui::surfaces::*` 直接访问全部内置界面；若需最小化依赖体积，可关闭默认 feature 并仅按需启用 `unbound-surfaces` 的指定子模块 feature。
2. **任务中心迁移（单一真相源）**：
   - 若下游桌面应用/宿主先前维护了独立的任务列表状态机，建议逐步收敛至单一 `TaskHudState`：保留原有浮动 `TaskHud`，并将 `TaskCenter` 视图直接借用 `&TaskHudState` 渲染，通过 `TaskAction` 回调处理取消、重试、移除与清空历史。
3. **历史面板接入（只读投影）**：
   - 使用 `topology_undo_to_history_snapshot` 将 `TopologyUndoStack` 只读投影为 `HistoryTreeSnapshot`；业务专属多域历史树请在宿主层自行构建 `HistoryNodeProjection`，通过 `HistoryPanelMode::{Embedded, Floating}` 决定挂载形态。
4. **性能诊断中心扩展**：
   - 通过 `PerfCenterSnapshot` 传入既有遥测快照与账本，借助 `PerfExtensionKpi`、`PerfExtensionCard`、`PerfExperimentFlag`（纯内存）与 `PerformanceCenterHooks` 在宿主侧挂载自定义诊断内容，避免向框架层泄露业务专属指标模型。
5. **命令面板浮层与快捷键设置直达**：
   - 使用 `CommandPaletteHost` 托管 `CommandRegistry` / `KeymapOverrides` 与 `recency` 权重，并通过 `render_command_palette_overlay` 接入统一浮层退栈与焦点归还契约；设置快捷键入口统一调用 `SettingsController::open_shortcuts_page()`。
6. **Showcase 参考实现**：
   - 可参考 `apps/showcase/src/surfaces_demo.rs` 查看零外壳占领的非侵入式集成写法。
