//! 统一重置与清理运行态桥接契约（Layer 1，零磁盘 I/O 与零异步运行时）。
//!
//! 本模块与 [`crate::bridges`] 中的其他同步 Bridge Trait 保持一致，向上游
//! [`unbound_settings_core::maintenance`] 的纯内存领域契约提供运行期编排层：
//! - [`ResetBridge`]：同步桥接 trait（供 Layer 2 / 宿主应用实现）；
//! - [`InMemoryResetBridge`]：纯内存参考实现（用于单元测试、演示与默认占位）；
//! - [`PendingResetConfirmation`] 与 [`ResetRuntimeState`]：视图运行态与二次确认门禁。

use std::collections::{BTreeMap, BTreeSet};

use unbound_app::prompt_decisions::{PromptDecisionRegistry, PromptDecisionStore};
use unbound_settings_core::SettingsStore;
use unbound_settings_core::maintenance::{
    PendingResetPlan, RESET_TARGET_PROMPT_DECISIONS_DEDICATED,
    RESET_TARGET_PROMPT_DECISIONS_GENERIC, RESET_TARGET_SETTINGS_ALL, ResetExecutionPhase,
    ResetExecutionReport, ResetPreset, ResetRiskTier, ResetTarget, ResetTargetOutcome,
    ResetTargetPlan, ResetTargetRegistry, ResetTargetStatus, execute_settings_all_target,
};

/// 同步统一重置与清理桥接契约（Layer 2 / 宿主应用实现）。
///
/// 严格遵循 ADR-0062 红线：本 trait 不引入 `std::fs` 或任何异步运行时依赖。
pub trait ResetBridge: Send + Sync {
    /// 返回当前已注册的全部重置/清理目标注册表。
    fn registry(&self) -> &ResetTargetRegistry;

    /// 可选字节估算探测（默认返回 `None`，避免阻塞设置页首帧）。
    fn estimate_bytes(&self, _target_id: &str) -> Option<u64> {
        None
    }

    /// 返回当前 Unix 毫秒时间戳（供生成 [`PendingResetPlan::created_at_unix_ms`]）。
    ///
    /// 默认返回 `0`，避免在 Layer 1 强行依赖系统时钟。
    fn now_unix_ms(&self) -> i64 {
        0
    }

    /// 是否存在至少一个可清理目标。
    fn has_cleanable_targets(&self) -> bool {
        !self.registry().is_empty()
    }

    /// 执行单个即时重置/清理目标（`LiveHot` 或 `InvalidateAndSkipFlush`）。
    ///
    /// 若目标属于 `OnRestartCold`，调用方应通过 [`Self::execute_plan`] 将其纳入
    /// [`PendingResetPlan`] 并推迟至重启交接阶段执行。
    fn execute_target(&mut self, target_id: &str, store: &mut SettingsStore) -> ResetTargetOutcome;

    /// 按严格阶段序（`LiveHot` → `InvalidateAndSkipFlush` → `OnRestartCold`）编排执行计划。
    ///
    /// - 部分目标失败时按 **best-effort** 继续执行其余目标并全部记录至 [`ResetExecutionReport`]；
    /// - 未注册的未知目标 ID 显式记录为 [`ResetTargetStatus::Failed`]，绝不静默吞错；
    /// - 若计划包含至少一个 [`ResetExecutionPhase::OnRestartCold`] 目标，则返回对应的
    ///   [`PendingResetPlan`] 供宿主在退出前落盘并经 `--wait-pid` 冷启动消费。
    fn execute_plan(
        &mut self,
        plan: &ResetTargetPlan,
        store: &mut SettingsStore,
    ) -> (ResetExecutionReport, Option<PendingResetPlan>) {
        let mut sorted_targets: Vec<ResetTarget> = plan.targets.clone();
        sorted_targets.sort_by_key(|target| target.phase);

        let mut report = ResetExecutionReport::new();
        let mut deferred_ids: Vec<String> = Vec::new();
        let mut reset_boot_sentinel = false;

        for target in &sorted_targets {
            if target.phase.requires_restart() {
                deferred_ids.push(target.id.clone());
                if target.risk_tier == ResetRiskTier::DestructiveData
                    || target.requires_irreversible_ack
                {
                    reset_boot_sentinel = true;
                }
                report.push(ResetTargetOutcome {
                    target_id: target.id.clone(),
                    phase: target.phase,
                    status: ResetTargetStatus::DeferredToRestart,
                });
            } else {
                let outcome = self.execute_target(&target.id, store);
                report.push(outcome);
            }
        }

        for unknown_id in &plan.unknown_ids {
            report.push(ResetTargetOutcome {
                target_id: unknown_id.clone(),
                phase: ResetExecutionPhase::LiveHot,
                status: ResetTargetStatus::Failed {
                    reason: format!("unknown reset target: {unknown_id}"),
                },
            });
        }

        let pending_plan = if deferred_ids.is_empty() {
            None
        } else {
            Some(PendingResetPlan::new(
                self.now_unix_ms(),
                deferred_ids,
                reset_boot_sentinel,
            ))
        };

        (report, pending_plan)
    }

    /// 按勾选的目标 ID 列表规划并执行重置/清理。
    fn execute_targets<I, S>(
        &mut self,
        target_ids: I,
        store: &mut SettingsStore,
    ) -> (ResetExecutionReport, Option<PendingResetPlan>)
    where
        Self: Sized,
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let plan = self.registry().plan_targets(target_ids);
        self.execute_plan(&plan, store)
    }

    /// 按预设档位展开并执行重置/清理。
    fn execute_preset(
        &mut self,
        preset: ResetPreset,
        store: &mut SettingsStore,
    ) -> (ResetExecutionReport, Option<PendingResetPlan>) {
        let plan = self.registry().plan_preset(preset);
        self.execute_plan(&plan, store)
    }
}

/// 纯内存 [`ResetBridge`] 实现（用于单元测试、演示与默认占位）。
///
/// 内置：
/// - [`ResetTargetRegistry::with_builtin_framework_targets`] 预注册全部框架目标；
/// - [`PromptDecisionStore`] / [`PromptDecisionRegistry`] 支持验证 `GenericList` 与
///   `DedicatedControl` 严格隔离；
/// - 可注入自定义目标、字节估算、模拟失败原因及执行顺序记录。
#[derive(Clone, Debug)]
pub struct InMemoryResetBridge {
    /// 目标注册表。
    pub registry: ResetTargetRegistry,
    /// 可选目标字节估算映射表。
    pub estimated_bytes: BTreeMap<String, u64>,
    /// 模拟失败表（目标 ID -> 错误说明）。
    pub simulated_failures: BTreeMap<String, String>,
    /// 纯内存弹窗记忆决策存储（用于隔离验证与无头测试）。
    pub prompt_decisions: PromptDecisionStore,
    /// 弹窗决策描述符注册表。
    pub prompt_decision_registry: PromptDecisionRegistry,
    /// 实际执行过的即时目标顺序轨迹（`(target_id, phase)`）。
    pub executed_log: Vec<(String, ResetExecutionPhase)>,
    /// 生成 [`PendingResetPlan`] 时使用的固定时间戳（Unix 毫秒）。
    pub now_ms: i64,
}

impl Default for InMemoryResetBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryResetBridge {
    /// 创建预注册全部框架内置目标的纯内存桥接器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            registry: ResetTargetRegistry::with_builtin_framework_targets(),
            estimated_bytes: BTreeMap::new(),
            simulated_failures: BTreeMap::new(),
            prompt_decisions: PromptDecisionStore::default(),
            prompt_decision_registry: PromptDecisionRegistry::with_builtins(),
            executed_log: Vec::new(),
            now_ms: 0,
        }
    }

    /// 注册或覆写自定义目标。
    pub fn register_target(&mut self, target: ResetTarget) -> Option<ResetTarget> {
        self.registry.register(target)
    }

    /// 为指定目标注入字节估算值。
    pub fn set_estimated_bytes(&mut self, target_id: impl Into<String>, bytes: u64) {
        self.estimated_bytes.insert(target_id.into(), bytes);
    }

    /// 为指定目标注入模拟失败错误文案。
    pub fn set_simulated_failure(
        &mut self,
        target_id: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.simulated_failures
            .insert(target_id.into(), reason.into());
    }

    /// 清除模拟失败记录。
    pub fn clear_simulated_failure(&mut self, target_id: &str) {
        self.simulated_failures.remove(target_id);
    }

    /// 将当前目标字节估算快照同步到 [`ResetRuntimeState`]。
    pub fn sync_estimates_to_state(&self, state: &mut ResetRuntimeState) {
        state.registry = self.registry.clone();
        state.estimated_bytes = self.estimated_bytes.clone();
    }
}

impl ResetBridge for InMemoryResetBridge {
    fn registry(&self) -> &ResetTargetRegistry {
        &self.registry
    }

    fn estimate_bytes(&self, target_id: &str) -> Option<u64> {
        self.estimated_bytes.get(target_id).copied()
    }

    fn now_unix_ms(&self) -> i64 {
        self.now_ms
    }

    fn execute_target(&mut self, target_id: &str, store: &mut SettingsStore) -> ResetTargetOutcome {
        let Some(target) = self.registry.get(target_id).cloned() else {
            return ResetTargetOutcome {
                target_id: target_id.to_owned(),
                phase: ResetExecutionPhase::LiveHot,
                status: ResetTargetStatus::Failed {
                    reason: format!("unknown reset target: {target_id}"),
                },
            };
        };

        self.executed_log.push((target.id.clone(), target.phase));

        if let Some(reason) = self.simulated_failures.get(&target.id) {
            return ResetTargetOutcome {
                target_id: target.id,
                phase: target.phase,
                status: ResetTargetStatus::Failed {
                    reason: reason.clone(),
                },
            };
        }

        if target.id == RESET_TARGET_SETTINGS_ALL {
            return execute_settings_all_target(store);
        }

        if target.id == RESET_TARGET_PROMPT_DECISIONS_GENERIC {
            let cleared = self
                .prompt_decisions
                .clear_generic_list(&self.prompt_decision_registry);
            let status = if cleared > 0 {
                ResetTargetStatus::Succeeded
            } else {
                ResetTargetStatus::Skipped {
                    reason: "no generic prompt decisions to clear".to_owned(),
                }
            };
            return ResetTargetOutcome {
                target_id: target.id,
                phase: target.phase,
                status,
            };
        }

        if target.id == RESET_TARGET_PROMPT_DECISIONS_DEDICATED {
            let dedicated_ids: Vec<String> = self
                .prompt_decisions
                .all_entries()
                .into_iter()
                .filter(|entry| {
                    self.prompt_decision_registry
                        .placement_of(&entry.prompt_id)
                        .is_dedicated_control()
                })
                .map(|entry| entry.prompt_id)
                .collect();
            let mut cleared = 0usize;
            for prompt_id in dedicated_ids {
                if self.prompt_decisions.forget(&prompt_id).is_some() {
                    cleared += 1;
                }
            }
            let status = if cleared > 0 {
                ResetTargetStatus::Succeeded
            } else {
                ResetTargetStatus::Skipped {
                    reason: "no dedicated control decisions to clear".to_owned(),
                }
            };
            return ResetTargetOutcome {
                target_id: target.id,
                phase: target.phase,
                status,
            };
        }

        ResetTargetOutcome {
            target_id: target.id,
            phase: target.phase,
            status: ResetTargetStatus::Succeeded,
        }
    }
}

/// 待二次确认的破坏性重置/清理请求上下文（驱动不透明 `StandardAlertDialog`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingResetConfirmation {
    /// 待执行的目标 ID 列表（按执行阶段序排列）。
    pub target_ids: Vec<String>,
    /// 是否要求用户勾选「我已知晓此操作不可恢复」复选框后才允许确认。
    pub requires_irreversible_ack: bool,
    /// 用户当前是否已勾选不可恢复确认复选框。
    pub irreversible_acked: bool,
    /// 可选预设或动作来源标签。
    pub label: Option<String>,
}

/// 设置视图中的统一重置与清理运行态（纯内存 UI 投影状态）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResetRuntimeState {
    /// 当前已知的目标注册表（默认预注册框架内置目标，可由宿主通过 `ResetBridge` 同步扩展）。
    pub registry: ResetTargetRegistry,
    /// 用户在 `Storage` 设置页自定义勾选的目标 ID 集合。
    pub selected_target_ids: BTreeSet<String>,
    /// 可选字节估算探测结果缓存（避免阻塞设置页首帧）。
    pub estimated_bytes: BTreeMap<String, u64>,
    /// 当前挂起待二次确认的破坏性重置请求。
    pub pending_confirmation: Option<PendingResetConfirmation>,
    /// 最近一次执行生成的汇总报告。
    pub last_report: Option<ResetExecutionReport>,
    /// 最近一次执行产生的跨重启冷清理计划。
    pub last_pending_plan: Option<PendingResetPlan>,
    /// 最近一次操作状态反馈文案。
    pub last_status_message: Option<String>,
}

impl Default for ResetRuntimeState {
    fn default() -> Self {
        Self {
            registry: ResetTargetRegistry::with_builtin_framework_targets(),
            selected_target_ids: BTreeSet::new(),
            estimated_bytes: BTreeMap::new(),
            pending_confirmation: None,
            last_report: None,
            last_pending_plan: None,
            last_status_message: None,
        }
    }
}

impl ResetRuntimeState {
    /// 从 [`ResetBridge`] 同步目标注册表（不主动触发可能阻塞的字节探测）。
    pub fn sync_from_bridge(&mut self, bridge: &dyn ResetBridge) {
        self.registry = bridge.registry().clone();
    }

    /// 判断当前是否存在至少一个可清理目标。
    #[must_use]
    pub fn has_cleanable_targets(&self) -> bool {
        !self.registry.is_empty()
    }

    /// 判断执行计划是否需要弹出破坏性二次确认弹窗。
    #[must_use]
    pub fn plan_requires_confirmation(plan: &ResetTargetPlan) -> bool {
        plan.requires_irreversible_ack
            || plan
                .targets
                .iter()
                .any(|target| target.risk_tier == ResetRiskTier::DestructiveData)
    }

    /// 判断当前挂起的确认弹窗是否允许点击确认按钮。
    #[must_use]
    pub fn can_confirm_pending(&self) -> bool {
        match self.pending_confirmation.as_ref() {
            Some(pending) => !pending.requires_irreversible_ack || pending.irreversible_acked,
            None => false,
        }
    }

    /// 按当前勾选集合构建有序执行计划。
    #[must_use]
    pub fn plan_selected(&self) -> ResetTargetPlan {
        self.registry.plan_targets(&self.selected_target_ids)
    }

    /// 按预设档位构建有序执行计划。
    #[must_use]
    pub fn plan_preset(&self, preset: ResetPreset) -> ResetTargetPlan {
        self.registry.plan_preset(preset)
    }
}

/// 格式化字节数为简洁可读字符串（如 `1.5 MiB`、`512 KiB`、`42 B`）。
#[must_use]
pub fn format_reset_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let val = bytes as f64;
    if val >= GIB {
        format!("{:.1} GiB", val / GIB)
    } else if val >= MIB {
        format!("{:.1} MiB", val / MIB)
    } else if val >= KIB {
        format!("{:.1} KiB", val / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// 生成 [`ResetExecutionReport`] 的单行汇总文案。
#[must_use]
pub fn format_reset_report_summary(report: &ResetExecutionReport) -> String {
    let succeeded = report.succeeded_count();
    let skipped = report.skipped_count();
    let deferred = report.deferred_count();
    let failed = report.failed_count();
    if failed > 0 {
        format!(
            "Reset finished with errors: {succeeded} succeeded, {skipped} skipped, {deferred} deferred to restart, {failed} failed."
        )
    } else if deferred > 0 {
        format!(
            "Reset partially applied: {succeeded} succeeded, {skipped} skipped, {deferred} deferred to restart."
        )
    } else {
        format!("Reset completed: {succeeded} succeeded, {skipped} skipped.")
    }
}
