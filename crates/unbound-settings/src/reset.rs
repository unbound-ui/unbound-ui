use std::collections::{BTreeMap, BTreeSet};

use unbound_app::prompt_decisions::{PromptDecisionRegistry, PromptDecisionStore};
use unbound_settings_core::SettingsStore;
use unbound_settings_core::maintenance::{
    PendingResetPlan, RESET_TARGET_PROMPT_DECISIONS_DEDICATED,
    RESET_TARGET_PROMPT_DECISIONS_GENERIC, RESET_TARGET_SETTINGS_ALL, ResetExecutionPhase,
    ResetExecutionReport, ResetPreset, ResetRiskTier, ResetTarget, ResetTargetOutcome,
    ResetTargetPlan, ResetTargetRegistry, ResetTargetStatus, execute_settings_all_target,
};

pub trait ResetBridge: Send + Sync {
    fn registry(&self) -> &ResetTargetRegistry;

    fn estimate_bytes(&self, _target_id: &str) -> Option<u64> {
        None
    }

    fn now_unix_ms(&self) -> i64 {
        0
    }

    fn has_cleanable_targets(&self) -> bool {
        !self.registry().is_empty()
    }

    fn execute_target(&mut self, target_id: &str, store: &mut SettingsStore) -> ResetTargetOutcome;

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

    fn execute_preset(
        &mut self,
        preset: ResetPreset,
        store: &mut SettingsStore,
    ) -> (ResetExecutionReport, Option<PendingResetPlan>) {
        let plan = self.registry().plan_preset(preset);
        self.execute_plan(&plan, store)
    }
}

#[derive(Clone, Debug)]
pub struct InMemoryResetBridge {
    pub registry: ResetTargetRegistry,
    pub estimated_bytes: BTreeMap<String, u64>,
    pub simulated_failures: BTreeMap<String, String>,
    pub prompt_decisions: PromptDecisionStore,
    pub prompt_decision_registry: PromptDecisionRegistry,
    pub executed_log: Vec<(String, ResetExecutionPhase)>,
    pub now_ms: i64,
}

impl Default for InMemoryResetBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryResetBridge {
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

    pub fn register_target(&mut self, target: ResetTarget) -> Option<ResetTarget> {
        self.registry.register(target)
    }

    pub fn set_estimated_bytes(&mut self, target_id: impl Into<String>, bytes: u64) {
        self.estimated_bytes.insert(target_id.into(), bytes);
    }

    pub fn set_simulated_failure(
        &mut self,
        target_id: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.simulated_failures
            .insert(target_id.into(), reason.into());
    }

    pub fn clear_simulated_failure(&mut self, target_id: &str) {
        self.simulated_failures.remove(target_id);
    }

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingResetConfirmation {
    pub target_ids: Vec<String>,
    pub requires_irreversible_ack: bool,
    pub irreversible_acked: bool,
    pub label: Option<String>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResetStatusNotice {
    NoPresetTargets,
    NoTargetsSelected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResetRuntimeState {
    pub registry: ResetTargetRegistry,
    pub selected_target_ids: BTreeSet<String>,
    pub estimated_bytes: BTreeMap<String, u64>,
    pub pending_confirmation: Option<PendingResetConfirmation>,
    pub last_report: Option<ResetExecutionReport>,
    pub last_pending_plan: Option<PendingResetPlan>,
    pub last_status_notice: Option<ResetStatusNotice>,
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
            last_status_notice: None,
            last_status_message: None,
        }
    }
}

impl ResetRuntimeState {
    pub fn sync_from_bridge(&mut self, bridge: &dyn ResetBridge) {
        self.registry = bridge.registry().clone();
    }

    #[must_use]
    pub fn has_cleanable_targets(&self) -> bool {
        !self.registry.is_empty()
    }

    #[must_use]
    pub fn plan_requires_confirmation(plan: &ResetTargetPlan) -> bool {
        plan.requires_irreversible_ack
            || plan
                .targets
                .iter()
                .any(|target| target.risk_tier == ResetRiskTier::DestructiveData)
    }

    #[must_use]
    pub fn can_confirm_pending(&self) -> bool {
        match self.pending_confirmation.as_ref() {
            Some(pending) => !pending.requires_irreversible_ack || pending.irreversible_acked,
            None => false,
        }
    }

    #[must_use]
    pub fn plan_selected(&self) -> ResetTargetPlan {
        self.registry.plan_targets(&self.selected_target_ids)
    }

    #[must_use]
    pub fn plan_preset(&self, preset: ResetPreset) -> ResetTargetPlan {
        self.registry.plan_preset(preset)
    }
}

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
