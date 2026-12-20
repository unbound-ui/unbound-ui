# 统一重置与清理系统、三阶段执行契约与冷启动交接协议

- **Status**：accepted
- **Supersedes / Extends**：承接 `ADR-0062`（核心层零磁盘 I/O 红线）、`ADR-0092`（`PromptDecisionStore` 与 `DedicatedControl` 隔离）与 `ADR-0114`（分层设置系统架构）。

随着框架与宿主应用的运行期缓存、记忆状态、持久化布局与 GPU 管线缓存不断增多，既有 `ResetRegistry` 仅覆盖 `SettingsStore` 键值重置，无法统一描述「清缓存 / 软重置 / 恢复出厂设置」等跨层目标，且运行期直接删除磁盘 `VkPipelineCache` 存在进程退出回写覆盖的竞态风险，数据库类高危清理也需要可靠的冷启动交接与防重启死循环护栏。

我们决定引入正交的三层统一重置与清理体系，并与既有 `ResetRegistry` 保持组合兼容（零破坏）：

1. **三层架构与零磁盘 I/O 边界**：
   - **Layer 0（`unbound-settings-core::maintenance`）**：纯内存零 I/O 领域契约，定义 `ResetTarget`、`ResetTargetRegistry`、`ResetRiskTier`、`ResetExecutionPhase`、`ResetPreset`、`ResetTargetPlan`、`ResetExecutionReport` 与 `PendingResetPlan` JSON Schema（`CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION`）。内置目标 `unbound.settings.all` 通过 `execute_settings_all_target` 委托既有 `SettingsStore::reset(&ResetLevel::All)`。
   - **Layer 1（`unbound-settings::reset`）**：同步桥接 trait `ResetBridge`（零 `std::fs`、零异步运行时依赖）、纯内存参考实现 `InMemoryResetBridge`、`ResetRuntimeState` 与 `PendingResetConfirmation`；并在 `Storage` 设置页提供统一重置与清理区块及不透明 `StandardAlertDialog` 确认编排（默认焦点 `Cancel`、`show_severity_badge(false)`、`NeverSuppress`）。统一重置入口不再被 `store.modified_keys().is_empty()` 误禁用。
   - **Layer 2（`unbound-gpu` + `unbound-ui`）**：`unbound-gpu` 提供写盘互斥锁与跳过退出回写原子标志守卫（`invalidate_pipeline_cache_with_guard` / `Device::invalidate_pipeline_cache_and_skip_flush`）；`unbound-ui::reset` 提供装配全部框架内置目标并支持宿主自定义目标/处理器扩展的 `DefaultResetBridge`、事件派发辅助 `handle_settings_reset_event`，以及 `PendingResetPlan` / `last-reset-report` 的原子文件读写与认领消费辅助。
2. **风险分层与预设档位**：
   - `ResetRiskTier::SafeCache`：可自动重建的安全缓存（如滚动位置、快照缓存、GPU 缓存）；
   - `ResetRiskTier::PreferenceState`：设置与偏好记忆（如 `SettingsStore`、`GenericList` 弹窗记忆、弹窗尺寸、可重排布局）；
   - `ResetRiskTier::DestructiveData`：不可逆高危数据与受保护控制决策（如 `DedicatedControl` 或宿主应用数据库），需显式勾选不可恢复确认复选框并经二次确认弹窗放行。
   - 预设档位 `ResetPreset::{Safe, SoftReset, HardReset}` 按风险分层与 `default_selected_in_hard_reset` 展开，`HardReset` 明确排除默认未勾选的受保护目标。
3. **三阶段执行生命周期契约**：
   - 严格按 `LiveHot` → `InvalidateAndSkipFlush` → `OnRestartCold` 稳定排序执行。
   - 部分目标失败时按 best-effort 继续执行其余目标，并全部汇总至 `ResetExecutionReport`（绝不静默吞错）。
   - `unbound.gpu.pipeline_cache` 必须走 `InvalidateAndSkipFlush`：在写盘锁保护下先置位跳过退出回写标志再删除磁盘文件，彻底阻断退出路径将内存旧缓存重新落盘。
4. **`PromptDecisionStore` 隔离红线（承接 `ADR-0092`）**：
   - `unbound.app.prompt_decisions.generic` 归入 `PreferenceState`，仅清理 `GenericList` 与未注册遗留键；
   - `unbound.app.prompt_decisions.dedicated` 归入 `DestructiveData` 且 `default_selected_in_hard_reset = false`、`requires_irreversible_ack = true`，默认不被任何预设自动清理，仅在用户显式勾选并二次确认后才允许清理。
5. **`PendingResetPlan` 冷启动交接协议**：
   - 最小 JSON 契约包含 `schema_version`、`created_at_unix_ms`、`target_ids` 与 `reset_boot_sentinel`。
   - 写入端通过 `write_pending_reset_plan` 执行「同目录临时文件 + `sync_all` + 原子 `rename`」。
   - 启动端在旧进程退出并获取单实例锁后、打开任何数据库前，通过 `claim_pending_reset_plan` **先原子重命名认领并删除计划文件再执行清理**；即使 JSON 损坏、版本超限或后续清理崩溃，也会安全降级并彻底清理哨兵，杜绝无限重启死循环。
   - 冷清理完成后通过 `write_last_reset_report` 落盘一次性报告，重启后 UI 通过 `take_last_reset_report` 读取并删除回显成败明细。

## Considered Options

- **破坏性重构既有 `unbound_settings_core::ResetRegistry`**：被否决，会破坏已有配置项级重置契约，改为正交新建 `ResetTargetRegistry` 并组合委托。
- **在 `DestructiveData` 确认弹窗中要求用户输入确认词**：被否决，单次「我已知晓此操作不可恢复」勾选框 + 默认聚焦 `Cancel` 已足够防误触且不增加无谓摩擦。
- **运行期直接删除磁盘 `pipeline_cache.bin` 而不置跳过回写标志**：被否决，进程退出时 `flush_pipeline_cache` 会将内存中的旧缓存重新写回磁盘导致清理失效。
- **冷启动先执行清理再删除 `PendingResetPlan`**：被否决，若清理中途异常崩溃会导致下次启动无限重入死循环。

## Consequences

- Layer 0/1 保持绝对零磁盘 I/O 与零异步运行时依赖，便于纯内存单元测试与无头回归验证。
- 宿主应用可在不重写设置 UI 的前提下，通过 `DefaultResetBridge::register_target` / `register_handler` 无缝接入自有数据库、账本与缓存目标。
- 任何 `VkPipelineCache` 清理操作均能阻断退出回写竞态；任何跨重启冷清理均具备防死循环认领与一次性结果回显能力。
