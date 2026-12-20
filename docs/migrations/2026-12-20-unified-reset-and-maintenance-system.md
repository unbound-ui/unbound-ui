---
id: 2026-12-20-unified-reset-and-maintenance-system
kind: new-system
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-gpu
  - unbound-ui
adrs:
  - ADR-0155
summary: 新增三层统一重置与清理系统（Layer 0 ResetTargetRegistry/PendingResetPlan、Layer 1 ResetBridge/Storage 重置区块与分级确认弹窗、Layer 2 VkPipelineCache 退出回写守卫与 DefaultResetBridge/冷启动文件 I/O 辅助），完全向后兼容既有 ResetRegistry 与设置页 API。
verification:
  - cargo test -p unbound-settings-core --lib maintenance
  - cargo test -p unbound-settings --lib reset
  - cargo test -p unbound-gpu --lib pipeline_cache
  - cargo test -p unbound-ui --lib reset
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **Layer 0 (`unbound-settings-core`)**：新增 `maintenance` 模块，提供 `ResetRiskTier`、`ResetExecutionPhase`、`ResetPreset`、`ResetTarget`、`ResetTargetRegistry`、`ResetExecutionReport`、`PendingResetPlan` 与 `builtin_framework_reset_targets()`；既有 `ResetRegistry` 保持不变。
- **Layer 1 (`unbound-settings`)**：新增零 I/O 同步 `ResetBridge` trait、`InMemoryResetBridge`、`ResetRuntimeState`、对应 `SettingsEvent` 变体、`Storage` 内置页「Reset & Cleanup」区块与 `StandardAlertDialog` 破坏性确认弹窗；解除 `Reset All` 对 `store.modified_keys().is_empty()` 的误禁用。
- **Layer 2 (`unbound-gpu` & `unbound-ui`)**：在 `unbound-gpu` 新增 `invalidate_pipeline_cache_and_skip_flush()` 阻断退出回写竞态；在 `unbound-ui` 新增 `DefaultResetBridge`、`handle_settings_reset_event` 以及 `PendingResetPlan` / `last-reset-report` 原子读写辅助。

## 宿主应用接入指南（可选升级）

本变更完全向后兼容，现有宿主应用无需修改即可继续编译运行。若需接入统一重置与清理系统：

1. 在宿主应用侧创建 `unbound_ui::DefaultResetBridge`（或自定义实现 `unbound_settings::ResetBridge`），通过 `register_target` / `register_handler` 注册业务专属清理项（缓存、配置或需重启冷清理的数据库目标）。
2. 在设置事件循环中调用 `unbound_ui::handle_settings_reset_event(...)` 处理重置事件；若返回 `Some(PendingResetPlan)`，通过 `write_pending_reset_plan` 落盘并在冷启动阶段用 `claim_pending_reset_plan` 原子认领执行，结果经 `write_last_reset_report` / `take_last_reset_report` 回显。
