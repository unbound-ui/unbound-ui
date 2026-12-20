---
id: 2026-12-20-drag-guard-enabled-and-settings
kind: new-system
crates:
  - unbound-workspace
  - unbound-settings-core
  - unbound-settings
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0140
  - ADR-0062
summary: 为 DragGuardConfig 新增与预设正交的显式开关 enabled（默认 true），收紧 Standard/Strict 默认防误触参数，在 InputAndSearch 收口结构化 DragGuardSettings 并完成旧 mouse_drag_threshold_px 单向迁移，导出可复用 render_drag_guard_settings_group 卡片组并打通 AppContext/AppRuntime 运行时热联动。
verification:
  - python3 scripts/check_drag_guard_hygiene.py
  - python3 scripts/check_migration_snippets.py
  - node .agents/skills/dependency-migrate/scripts/migration-ledger.mjs lint --dir docs/migrations
---

# 防误拖拽显式开关、默认参数收紧、可复用设置卡片组与运行时热联动

- **日期**：2026-12-20
- **关联工单**：`#2446`（`#2447`、`#2448`、`#2449`）
- **关联 ADR**：`ADR-0140`、`ADR-0062`

## 1. 变更摘要

1. **`DragGuardConfig::enabled: bool` 与便捷 API（`unbound-workspace`）**
   - 新增 `enabled: bool`（默认 `true`，`#[serde(default = "default_true")]` 兼容旧 JSON）。
   - 新增 `DragGuardConfig::disabled()`、`DragGuardConfig::with_enabled(bool)` 与 `DragGuardConfig::enabled(&self)`；关闭时无损保留预设与微调参数。
   - `enabled == false` 仅跳过时间与位移门控（起拖阈值、意图武装、停留确认、原点取消区），仍强制保留 `DropCommitGrant`、`SelfDrop`、`TargetRejected` 与显式取消语义。
2. **收紧 `Standard` / `Strict` 预设参数（严格满足 `Relaxed < Standard < Strict`）**
   - `Relaxed`：`min_intent_ms = 140`、`mutating_dwell_ms = 80`、`mutating_chain_dwell_ms = 50`
   - `Standard`（默认）：`min_intent_ms = 280`（原 `220`）、`mutating_dwell_ms = 220`（原 `120`）、`mutating_chain_dwell_ms = 140`（原 `80`）
   - `Strict`：`min_intent_ms = 360`（原 `320`）、`mutating_dwell_ms = 300`（原 `200`）、`mutating_chain_dwell_ms = 180`（原 `120`）
3. **设置核心单源收口与旧字段单向迁移（`unbound-settings-core`）**
   - `InputAndSearchSection` 新增结构化 `drag_guard: DragGuardSettings` 与 `DragGuardPresetSetting`。
   - 迁移管线通过 `migrate_legacy_drag_threshold_in_document` 将旧 JSON 的 `mouse_drag_threshold_px` 单向迁移至 `drag_guard.drag_start_dp`（保留安全下限钳制）。
4. **可复用防误拖拽设置卡片组（`unbound-settings` / `unbound-ui`）**
   - 导出 `render_drag_guard_settings_group` 与 `DRAG_GUARD_ADVANCED_SECTION_ID`、`SETTINGS_EXPANDER_DRAG_GUARD_KEY`，供内置「输入与搜索」页与宿主自定义设置分区共源调用。
   - 内置 `input_and_search` 页移除并列冲突的旧 `mouse_drag_threshold_px` 下拉控件。
5. **运行时热联动（`unbound-app` / `unbound-settings` / `unbound-ui`）**
   - `AppContext` 新增 `drag_guard_config` / `pending_drag_guard_config` 槽位与 `set_drag_guard_config` / `drag_guard_config` / `take_pending_drag_guard_config`。
   - `AppRuntime` 新增 `drag_guard_config(&self)` 并在帧同步/指针派发点自动将变更热同步至 `DragGuardSession`。
   - `unbound-settings` 新增并重导出 `drag_guard_preset_to_runtime`、`drag_guard_settings_to_config` 与 `store_drag_guard_config`，由 `apply_settings_to_context`（及 `SettingsController::apply_to_context`）统一写入 `AppContext`。

## 2. 下游宿主接入示例

```rust
use unbound_ui::{
    DragGuardConfig, DragGuardPreset, render_drag_guard_settings_group, store_drag_guard_config,
};

let cfg = DragGuardConfig::from_preset(DragGuardPreset::Standard).with_enabled(false);
assert!(!cfg.enabled());
let _ = (render_drag_guard_settings_group, store_drag_guard_config);
```

## 3. 升级注意事项

- 若宿主使用自定义设置分区（例如移除了内置 `InputAndSearch` 模块），请直接调用 `render_drag_guard_settings_group` 并确保同一页面不再渲染旧 `mouse_drag_threshold_px` 控件。
- 宿主在恢复持久化配置后，请通过 `apply_settings_to_context` 或 `store_drag_guard_config` 将 `DragGuardConfig` 同步到运行期 `AppContext` / `AppRuntime`，避免硬编码默认档位。
