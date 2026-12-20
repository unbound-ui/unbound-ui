---
id: 2026-12-19-path-picker-completion-and-address-bar-escape
kind: new-system
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0154
  - ADR-0062
  - ADR-0143
summary: 为 PathPicker 新增异步路径补全与历史记录下拉（零磁盘 I/O 与可选持久化），并修复 AddressBar 焦点强调线与编辑态两段式 Esc 退栈。
verification:
  - python3 scripts/check_migration_snippets.py
  - node .agents/skills/dependency-migrate/scripts/migration-ledger.mjs lint --dir docs/migrations
  - 确认下游若需跨会话持久化 PathPicker 历史记录，显式调用 PathPickerDialogOptions::with_history_persist_key。
---

# PathPicker 异步补全/历史下拉与 AddressBar 两段式 Esc / 焦点强调线修复

- **日期**：2026-12-19
- **关联工单**：#2407 / #2408 / #2409
- **关联 ADR**：`docs/adr/0154-path-picker-completion-history-and-address-bar-escape-contract.md`
- **破坏性变更**：**无**（纯新增 API 与缺陷修复，下游无需强制迁移）。

## 变更摘要

### 1. `unbound-widgets`（零磁盘 I/O，ADR-0062）
- **`PathPickerDesc` 新增字段与构建器**（均提供向后兼容默认值）：
  - `completion_suggestions: Vec<String>` / `.with_completion_suggestions(...)`
  - `completion_hint: Option<String>` / `.with_completion_hint(...)`
  - `history_paths: Vec<String>` / `.with_history_paths(...)`
  - `record_history: bool`（默认 `true`） / `.with_record_history(...)`
  - `max_history_entries: usize`（默认 `SEARCH_BOX_DEFAULT_HISTORY_CAP`） / `.with_max_history_entries(...)`
  - 辅助方法：`dropdown_key`、`dropdown_overlay_key`、`inline_completion_suffix`、`dropdown_desc`（固定 `InputDropdownDensity::Compact`，`32px` 行高）、`should_show_validation_tooltip`（下拉展开时暂隐下方错误气泡，ADR-0143 互斥且零布局偏移）。
- **新增导出**：`PathPickerCompletionState`、`PathPickerCompletionEvent`、`PathPickerDropdownMode`。
- **`AddressBar` 修复**：
  - 左侧底部 `2px` 焦点强调线收敛为 `!control.disabled && (state.editing || (control.focused && !state.search_focused))`，聚焦右侧内联搜索框时左侧彻底熄灭。
  - 编辑态按 `Esc` 改为两段式退栈：第 1 下仅关闭候选/历史下拉并发射 `AddressBarEvent::HistoryDropdownToggled(false)`（保留编辑态与文本）；第 2 下才调用 `cancel_edit()` 并发射 `AddressBarEvent::EditCancelled`。

### 2. `unbound-app`（托管层异步补全与运行时闭环）
- 新增通用后台异步路径补全器 `AsyncPathCompleter`（独立工作线程、`80ms` 防抖、`query_seq` 防乱序、单目录 `64` 条上限、按 `PathPickerMode` 与 `accept_extensions` 过滤、盘符前缀补根、裸 UNC 主机保护）。
- `PathPickerDialogOptions` 新增 `fs_completion: bool`（`path_picker_managed` 默认 `true`，支持 `.with_fs_completion(false)` 关闭）与 `history_persist_key: Option<PersistKey>`（默认 `None`，仅内存 MRU；显式声明时经 `PersistedUiStateSnapshot::extensions["path_picker_history"]` 持久化，严守 ADR-0062）。
- `AppRuntime` 与 `ViewBuilder::path_picker` 完成端到端闭环接线：自动驱动 `AsyncPathCompleter`、`poll_async` / `PathCompletionReady` 回填、聚焦/清空/`ArrowDown`/有值全选不弹出、键盘流（`ArrowDown`/`ArrowUp`/`Tab`/末尾 `ArrowRight`/智能 `Enter`/两段式 `Esc`/`Shift+Delete`）、下拉条目点击、外部轻退以及 `InputDropdown(Compact)` 浮层渲染与 `ADR-0143` 错误气泡互斥。
- `keyboard_dispatch` 与 `finalize_escape_dismissed_overlay` 修复受控/非受控 `AddressBar` `Esc` 抢先截获与失同步问题。

## 下游建议
- 现有调用方无需改动即可继续编译与运行；
- 如需为某个 `PathPicker` 启用历史记录跨会话持久化，只需在 `PathPickerDialogOptions` 上显式链式调用 `.with_history_persist_key(PersistKey::new("your.key"))`。
