use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use unbound_app::prompt_decisions::{PromptDecisionRegistry, PromptDecisionStore};
use unbound_app::ui_state_scope::{PopupSizeStore, ReorderLayoutStore};
use unbound_gpu::pipeline_cache::invalidate_pipeline_cache_with_guard;
use unbound_settings::{SettingsEvent, SettingsViewState, apply_event};
use unbound_settings_core::SettingsStore;

pub use unbound_settings::reset::{
    InMemoryResetBridge, PendingResetConfirmation, ResetBridge, ResetRuntimeState,
    format_reset_bytes,
};
pub use unbound_settings_core::maintenance::{
    CURRENT_PENDING_RESET_PLAN_SCHEMA_VERSION, PendingResetPlan, PendingResetPlanError,
    RESET_TARGET_GPU_PIPELINE_CACHE, RESET_TARGET_GPU_REPLAY_CACHE, RESET_TARGET_POPUP_SIZES,
    RESET_TARGET_PROMPT_DECISIONS_DEDICATED, RESET_TARGET_PROMPT_DECISIONS_GENERIC,
    RESET_TARGET_REORDER_LAYOUT, RESET_TARGET_SCROLL_PERSISTENCE, RESET_TARGET_SETTINGS_ALL,
    RESET_TARGET_SNAPSHOT_CACHE, RESET_TARGET_WORKSPACE_CLOSED_HISTORY, ResetExecutionPhase,
    ResetExecutionReport, ResetPreset, ResetRiskTier, ResetTarget, ResetTargetOutcome,
    ResetTargetPlan, ResetTargetRegistry, ResetTargetStatus, builtin_framework_reset_targets,
    execute_settings_all_target,
};

use crate::settings::persistence::write_bytes_atomic;

pub type ResetTargetHandler = Box<dyn FnMut(&mut SettingsStore) -> ResetTargetStatus + Send + Sync>;

pub type ResetEstimateCallback = Box<dyn Fn(&str) -> Option<u64> + Send + Sync>;

static CLAIM_SEQ: AtomicU64 = AtomicU64::new(0);

pub struct DefaultResetBridge {
    registry: ResetTargetRegistry,
    handlers: BTreeMap<String, ResetTargetHandler>,
    estimated_bytes: BTreeMap<String, u64>,
    estimate_callback: Option<ResetEstimateCallback>,
    prompt_decisions: Option<Arc<Mutex<PromptDecisionStore>>>,
    prompt_decision_registry: PromptDecisionRegistry,
    popup_sizes: Option<Arc<Mutex<PopupSizeStore>>>,
    reorder_layouts: Option<Arc<Mutex<ReorderLayoutStore>>>,
    gpu_pipeline_cache_invalidator: Option<Box<dyn FnMut() -> io::Result<bool> + Send + Sync>>,
    now_ms_override: Option<i64>,
}

impl Default for DefaultResetBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl DefaultResetBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            registry: ResetTargetRegistry::with_builtin_framework_targets(),
            handlers: BTreeMap::new(),
            estimated_bytes: BTreeMap::new(),
            estimate_callback: None,
            prompt_decisions: None,
            prompt_decision_registry: PromptDecisionRegistry::with_builtins(),
            popup_sizes: None,
            reorder_layouts: None,
            gpu_pipeline_cache_invalidator: None,
            now_ms_override: None,
        }
    }

    pub fn bind_prompt_decisions(
        &mut self,
        store: Arc<Mutex<PromptDecisionStore>>,
        registry: PromptDecisionRegistry,
    ) -> &mut Self {
        self.prompt_decisions = Some(store);
        self.prompt_decision_registry = registry;
        self
    }

    pub fn bind_popup_sizes(&mut self, store: Arc<Mutex<PopupSizeStore>>) -> &mut Self {
        self.popup_sizes = Some(store);
        self
    }

    pub fn bind_reorder_layouts(&mut self, store: Arc<Mutex<ReorderLayoutStore>>) -> &mut Self {
        self.reorder_layouts = Some(store);
        self
    }

    pub fn bind_pipeline_cache_invalidator<F>(&mut self, invalidator: F) -> &mut Self
    where
        F: FnMut() -> io::Result<bool> + Send + Sync + 'static,
    {
        self.gpu_pipeline_cache_invalidator = Some(Box::new(invalidator));
        self
    }

    pub fn bind_pipeline_cache_guard(
        &mut self,
        save_lock: Arc<Mutex<()>>,
        skip_flush: Arc<AtomicBool>,
        path: Option<PathBuf>,
    ) -> &mut Self {
        self.bind_pipeline_cache_invalidator(move || {
            invalidate_pipeline_cache_with_guard(&save_lock, &skip_flush, path.as_deref())
        })
    }

    pub fn register_target(&mut self, target: ResetTarget) -> Option<ResetTarget> {
        self.registry.register(target)
    }

    pub fn register_handler(
        &mut self,
        target_id: impl Into<String>,
        handler: ResetTargetHandler,
    ) -> Option<ResetTargetHandler> {
        self.handlers.insert(target_id.into(), handler)
    }

    pub fn set_estimated_bytes(&mut self, target_id: impl Into<String>, bytes: u64) -> &mut Self {
        self.estimated_bytes.insert(target_id.into(), bytes);
        self
    }

    pub fn set_estimate_callback<F>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(&str) -> Option<u64> + Send + Sync + 'static,
    {
        self.estimate_callback = Some(Box::new(callback));
        self
    }

    pub fn set_now_unix_ms_override(&mut self, now_ms: Option<i64>) -> &mut Self {
        self.now_ms_override = now_ms;
        self
    }

    pub fn sync_to_state(&self, state: &mut ResetRuntimeState) {
        state.registry = self.registry.clone();
        state.estimated_bytes = self.estimated_bytes.clone();
    }

    fn execute_prompt_decisions_generic(&mut self) -> ResetTargetStatus {
        let Some(store_arc) = self.prompt_decisions.as_ref() else {
            return ResetTargetStatus::Skipped {
                reason: "prompt decision store is not bound".to_owned(),
            };
        };
        let mut store = store_arc.lock().unwrap_or_else(|e| e.into_inner());
        let cleared = store.clear_generic_list(&self.prompt_decision_registry);
        if cleared > 0 {
            ResetTargetStatus::Succeeded
        } else {
            ResetTargetStatus::Skipped {
                reason: "no generic prompt decisions to clear".to_owned(),
            }
        }
    }

    fn execute_prompt_decisions_dedicated(&mut self) -> ResetTargetStatus {
        let Some(store_arc) = self.prompt_decisions.as_ref() else {
            return ResetTargetStatus::Skipped {
                reason: "prompt decision store is not bound".to_owned(),
            };
        };
        let mut store = store_arc.lock().unwrap_or_else(|e| e.into_inner());
        let dedicated_ids: Vec<String> = store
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
            if store.forget(&prompt_id).is_some() {
                cleared += 1;
            }
        }
        if cleared > 0 {
            ResetTargetStatus::Succeeded
        } else {
            ResetTargetStatus::Skipped {
                reason: "no dedicated control decisions to clear".to_owned(),
            }
        }
    }

    fn execute_popup_sizes(&mut self) -> ResetTargetStatus {
        let Some(store_arc) = self.popup_sizes.as_ref() else {
            return ResetTargetStatus::Skipped {
                reason: "popup size store is not bound".to_owned(),
            };
        };
        let mut store = store_arc.lock().unwrap_or_else(|e| e.into_inner());
        if store.clear_all_persistent() {
            ResetTargetStatus::Succeeded
        } else {
            ResetTargetStatus::Skipped {
                reason: "no persistent popup sizes to clear".to_owned(),
            }
        }
    }

    fn execute_reorder_layouts(&mut self) -> ResetTargetStatus {
        let Some(store_arc) = self.reorder_layouts.as_ref() else {
            return ResetTargetStatus::Skipped {
                reason: "reorder layout store is not bound".to_owned(),
            };
        };
        let mut store = store_arc.lock().unwrap_or_else(|e| e.into_inner());
        if store.clear_all_persistent() {
            ResetTargetStatus::Succeeded
        } else {
            ResetTargetStatus::Skipped {
                reason: "no persistent reorder layouts to reset".to_owned(),
            }
        }
    }

    fn execute_gpu_pipeline_cache(&mut self) -> ResetTargetStatus {
        let Some(invalidator) = self.gpu_pipeline_cache_invalidator.as_mut() else {
            return ResetTargetStatus::Skipped {
                reason: "GPU pipeline cache invalidator is not bound".to_owned(),
            };
        };
        match invalidator() {
            Ok(true) => ResetTargetStatus::Succeeded,
            Ok(false) => ResetTargetStatus::Skipped {
                reason: "GPU pipeline cache invalidated (no disk file present)".to_owned(),
            },
            Err(err) => ResetTargetStatus::Failed {
                reason: format!("failed to invalidate GPU pipeline cache: {err}"),
            },
        }
    }
}

impl ResetBridge for DefaultResetBridge {
    fn registry(&self) -> &ResetTargetRegistry {
        &self.registry
    }

    fn estimate_bytes(&self, target_id: &str) -> Option<u64> {
        if let Some(bytes) = self.estimated_bytes.get(target_id).copied() {
            return Some(bytes);
        }
        self.estimate_callback
            .as_ref()
            .and_then(|callback| callback(target_id))
    }

    fn now_unix_ms(&self) -> i64 {
        if let Some(override_ms) = self.now_ms_override {
            return override_ms;
        }
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |dur| i64::try_from(dur.as_millis()).unwrap_or(i64::MAX))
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

        if let Some(handler) = self.handlers.get_mut(&target.id) {
            let status = handler(store);
            return ResetTargetOutcome {
                target_id: target.id,
                phase: target.phase,
                status,
            };
        }

        if target.id == RESET_TARGET_SETTINGS_ALL {
            return execute_settings_all_target(store);
        }

        let status = match target.id.as_str() {
            RESET_TARGET_PROMPT_DECISIONS_GENERIC => self.execute_prompt_decisions_generic(),
            RESET_TARGET_PROMPT_DECISIONS_DEDICATED => self.execute_prompt_decisions_dedicated(),
            RESET_TARGET_POPUP_SIZES => self.execute_popup_sizes(),
            RESET_TARGET_REORDER_LAYOUT => self.execute_reorder_layouts(),
            RESET_TARGET_GPU_PIPELINE_CACHE => self.execute_gpu_pipeline_cache(),
            _ => ResetTargetStatus::Skipped {
                reason: format!("no runtime handler bound for target: {}", target.id),
            },
        };

        ResetTargetOutcome {
            target_id: target.id,
            phase: target.phase,
            status,
        }
    }
}

pub fn handle_settings_reset_event<B: ResetBridge>(
    bridge: &mut B,
    event: &SettingsEvent,
    store: &mut SettingsStore,
    view_state: &mut SettingsViewState,
) -> bool {
    match event {
        SettingsEvent::ResetPresetRequested(preset) => {
            view_state.reset_runtime.sync_from_bridge(bridge);
            let plan = bridge.registry().plan_preset(*preset);
            if plan.is_empty() {
                apply_event(store, view_state, event);
                return true;
            }
            if ResetRuntimeState::plan_requires_confirmation(&plan) {
                if view_state.reset_runtime.pending_confirmation.is_none() {
                    apply_event(store, view_state, event);
                }
                return true;
            }
            let (report, pending_plan) = bridge.execute_plan(&plan, store);
            let executed = SettingsEvent::ResetTargetsExecuted {
                report,
                pending_plan,
            };
            apply_event(store, view_state, &executed);
            true
        }
        SettingsEvent::ResetTargetsRequested(target_ids) => {
            view_state.reset_runtime.sync_from_bridge(bridge);
            let plan = bridge.registry().plan_targets(target_ids);
            if plan.is_empty() {
                apply_event(store, view_state, event);
                return true;
            }
            if ResetRuntimeState::plan_requires_confirmation(&plan) {
                if view_state.reset_runtime.pending_confirmation.is_none() {
                    apply_event(store, view_state, event);
                }
                return true;
            }
            let (report, pending_plan) = bridge.execute_plan(&plan, store);
            let executed = SettingsEvent::ResetTargetsExecuted {
                report,
                pending_plan,
            };
            apply_event(store, view_state, &executed);
            true
        }
        SettingsEvent::ResetTargetsConfirmed(target_ids) => {
            if let Some(pending) = view_state.reset_runtime.pending_confirmation.as_ref()
                && pending.requires_irreversible_ack
                && !pending.irreversible_acked
            {
                return true;
            }
            view_state.reset_runtime.sync_from_bridge(bridge);
            view_state.close_modal();
            let plan = bridge.registry().plan_targets(target_ids);
            let (report, pending_plan) = bridge.execute_plan(&plan, store);
            let executed = SettingsEvent::ResetTargetsExecuted {
                report,
                pending_plan,
            };
            apply_event(store, view_state, &executed);
            true
        }
        _ => false,
    }
}

pub fn write_pending_reset_plan(path: &Path, plan: &PendingResetPlan) -> io::Result<()> {
    plan.validate()
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
    let json = serde_json::to_string_pretty(plan)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;
    write_bytes_atomic(path, json.as_bytes())
}

#[must_use]
pub fn claim_pending_reset_plan(path: &Path) -> Option<PendingResetPlan> {
    let raw = claim_and_read_file_text(path)?;
    PendingResetPlan::from_json_str(&raw).ok()
}

pub fn write_last_reset_report(path: &Path, report: &ResetExecutionReport) -> io::Result<()> {
    let json = serde_json::to_string_pretty(report)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;
    write_bytes_atomic(path, json.as_bytes())
}

#[must_use]
pub fn take_last_reset_report(path: &Path) -> Option<ResetExecutionReport> {
    let raw = claim_and_read_file_text(path)?;
    ResetExecutionReport::from_json_str(&raw).ok()
}

fn claim_and_read_file_text(path: &Path) -> Option<String> {
    let seq = CLAIM_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("reset_artifact");
    let claimed_name = format!(".{file_name}.claimed.{}.{seq}", std::process::id());
    let claimed_path = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(claimed_name),
        _ => PathBuf::from(claimed_name),
    };

    if fs::rename(path, &claimed_path).is_err() {
        return None;
    }

    let content = fs::read_to_string(&claimed_path).ok();
    let _ = fs::remove_file(&claimed_path);
    content
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    use unbound_app::prompt_decisions::{
        PROMPT_ACTION_WINDOW_CLOSE_EXIT, PromptDecisionRegistry, PromptDecisionStore,
        PromptDescriptor, PromptDisplayPlacement, PromptSuppressionScope,
    };
    use unbound_gpu::pipeline_cache::{
        PipelineCacheKey, flush_pipeline_cache_blob_with_guard, load_pipeline_cache_blob,
        save_pipeline_cache_blob, spirv_fingerprint,
    };
    use unbound_settings::{MODAL_ID_CONFIRM_RESET_TARGETS, SettingsEvent, SettingsViewState};
    use unbound_settings_core::ThemeMode;
    use unbound_settings_core::{BuiltinModuleId, ResetLevel, SettingsStore};

    use super::{
        DefaultResetBridge, PendingResetPlan, RESET_TARGET_GPU_PIPELINE_CACHE,
        RESET_TARGET_PROMPT_DECISIONS_DEDICATED, RESET_TARGET_PROMPT_DECISIONS_GENERIC,
        RESET_TARGET_SETTINGS_ALL, ResetBridge, ResetExecutionPhase, ResetExecutionReport,
        ResetPreset, ResetRiskTier, ResetTarget, ResetTargetOutcome, ResetTargetStatus,
        claim_pending_reset_plan, handle_settings_reset_event, take_last_reset_report,
        write_last_reset_report, write_pending_reset_plan,
    };

    fn unique_temp_dir(label: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "unbound-ui-reset-{label}-{}-{id}",
            std::process::id()
        ))
    }

    fn sample_pipeline_cache_key() -> PipelineCacheKey {
        PipelineCacheKey {
            vendor_id: 0x10DE,
            device_id: 0x2684,
            driver_version: 5_608_100,
            pipeline_cache_uuid: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
            spirv_sha256: spirv_fingerprint(),
        }
    }

    #[test]
    fn default_reset_bridge_isolates_generic_and_dedicated_prompt_decisions() {
        let mut prompt_registry = PromptDecisionRegistry::with_builtins();
        prompt_registry.register(
            PromptDescriptor::new("host.generic_tip", "Generic Tip", "Generic Tip")
                .action("dismiss", "Dismiss", "Dismiss")
                .scope(PromptSuppressionScope::Persistent)
                .placement(PromptDisplayPlacement::GenericList),
        );

        let mut prompts = PromptDecisionStore::new();
        prompts
            .set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT))
            .expect("remember window close dedicated control");
        prompts
            .remember_with_scope(
                "host.generic_tip",
                "dismiss",
                PromptSuppressionScope::Persistent,
            )
            .expect("remember generic prompt");
        prompts
            .remember_with_scope(
                "legacy.unregistered_prompt",
                "ok",
                PromptSuppressionScope::Persistent,
            )
            .expect("remember legacy prompt");
        let prompts = Arc::new(Mutex::new(prompts));

        let mut bridge = DefaultResetBridge::new();
        bridge.bind_prompt_decisions(Arc::clone(&prompts), prompt_registry);

        let mut store = SettingsStore::new();

        let (hard_report, _pending) = bridge.execute_preset(ResetPreset::HardReset, &mut store);
        assert!(hard_report.outcomes.iter().any(|o| {
            o.target_id == RESET_TARGET_PROMPT_DECISIONS_GENERIC
                && o.status == ResetTargetStatus::Succeeded
        }));
        assert!(
            !hard_report
                .outcomes
                .iter()
                .any(|o| { o.target_id == RESET_TARGET_PROMPT_DECISIONS_DEDICATED })
        );
        {
            let guard = prompts.lock().expect("lock prompts");
            assert_eq!(guard.get("host.generic_tip"), None);
            assert_eq!(guard.get("legacy.unregistered_prompt"), None);
            assert_eq!(
                guard.window_close_action(),
                Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
            );
        }

        let dedicated_outcome =
            bridge.execute_target(RESET_TARGET_PROMPT_DECISIONS_DEDICATED, &mut store);
        assert_eq!(dedicated_outcome.status, ResetTargetStatus::Succeeded);
        assert_eq!(
            prompts.lock().expect("lock prompts").window_close_action(),
            None
        );
    }

    #[test]
    fn default_reset_bridge_invalidates_gpu_pipeline_cache_and_blocks_flush() {
        let dir = unique_temp_dir("pipeline-cache");
        let cache_path = dir.join("pipeline_cache.bin");
        let _ = std::fs::remove_dir_all(&dir);

        let key = sample_pipeline_cache_key();
        let initial_blob = b"initial-pipeline-cache-blob-v1";
        assert!(save_pipeline_cache_blob(&cache_path, &key, initial_blob).expect("seed cache"));
        assert!(load_pipeline_cache_blob(&cache_path, &key).is_hit());

        let save_lock = Arc::new(Mutex::new(()));
        let skip_flush = Arc::new(AtomicBool::new(false));

        let mut bridge = DefaultResetBridge::new();
        bridge.bind_pipeline_cache_guard(
            Arc::clone(&save_lock),
            Arc::clone(&skip_flush),
            Some(cache_path.clone()),
        );

        let mut store = SettingsStore::new();
        let outcome = bridge.execute_target(RESET_TARGET_GPU_PIPELINE_CACHE, &mut store);
        assert_eq!(outcome.phase, ResetExecutionPhase::InvalidateAndSkipFlush);
        assert_eq!(outcome.status, ResetTargetStatus::Succeeded);
        assert!(skip_flush.load(std::sync::atomic::Ordering::Acquire));
        assert!(!cache_path.exists());

        let flushed = flush_pipeline_cache_blob_with_guard(
            &save_lock,
            &skip_flush,
            &cache_path,
            &key,
            b"stale-exit-blob",
        )
        .expect("guarded flush");
        assert!(!flushed);
        assert!(!cache_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_reset_bridge_delegates_settings_all_and_supports_custom_handlers() {
        let mut store = SettingsStore::new();
        let _ = store.update_builtin(BuiltinModuleId::Appearance, |data| {
            data.appearance.theme = ThemeMode::Light;
        });
        assert!(!store.modified_keys().is_empty());

        let mut bridge = DefaultResetBridge::new();
        bridge.set_now_unix_ms_override(Some(1_700_000_000_123));

        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let log_clone = Arc::clone(&log);
        bridge.register_target(ResetTarget {
            id: "host.cache.thumbs".to_owned(),
            domain: "host".to_owned(),
            title: unbound_i18n::LocalizedText::new("Thumbnail Cache"),
            description: unbound_i18n::LocalizedText::new("Clear host thumbnail cache."),
            risk_tier: ResetRiskTier::SafeCache,
            phase: ResetExecutionPhase::LiveHot,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: false,
            builtin: false,
        });
        bridge.register_handler(
            "host.cache.thumbs",
            Box::new(move |_| {
                log_clone
                    .lock()
                    .expect("lock log")
                    .push("host.cache.thumbs".to_owned());
                ResetTargetStatus::Succeeded
            }),
        );
        bridge.register_target(ResetTarget {
            id: "host.db.main".to_owned(),
            domain: "host".to_owned(),
            title: unbound_i18n::LocalizedText::new("Main Database"),
            description: unbound_i18n::LocalizedText::new("Reset host database on cold restart."),
            risk_tier: ResetRiskTier::DestructiveData,
            phase: ResetExecutionPhase::OnRestartCold,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: true,
            builtin: false,
        });

        let (report, pending) = bridge.execute_targets(
            [
                "host.db.main",
                RESET_TARGET_GPU_PIPELINE_CACHE,
                "host.cache.thumbs",
                RESET_TARGET_SETTINGS_ALL,
            ],
            &mut store,
        );

        let phases: Vec<ResetExecutionPhase> = report.outcomes.iter().map(|o| o.phase).collect();
        assert_eq!(
            phases,
            vec![
                ResetExecutionPhase::LiveHot,
                ResetExecutionPhase::LiveHot,
                ResetExecutionPhase::InvalidateAndSkipFlush,
                ResetExecutionPhase::OnRestartCold,
            ]
        );
        assert_eq!(store.builtin().appearance.theme, ThemeMode::default());
        assert_eq!(
            *log.lock().expect("lock log"),
            vec!["host.cache.thumbs".to_owned()]
        );

        let pending_plan = pending.expect("cold target should emit PendingResetPlan");
        assert_eq!(pending_plan.created_at_unix_ms, 1_700_000_000_123);
        assert_eq!(pending_plan.target_ids, vec!["host.db.main".to_owned()]);
        assert!(pending_plan.reset_boot_sentinel);

        let second = bridge.execute_target(RESET_TARGET_SETTINGS_ALL, &mut store);
        assert!(matches!(second.status, ResetTargetStatus::Skipped { .. }));
        let _ = ResetLevel::All;
    }

    #[test]
    fn handle_settings_reset_event_enforces_confirmation_gate_and_executes_presets() {
        let mut store = SettingsStore::new();
        let mut view_state = SettingsViewState::new();
        let mut bridge = DefaultResetBridge::new();
        bridge.register_target(ResetTarget {
            id: "host.db.main".to_owned(),
            domain: "host".to_owned(),
            title: unbound_i18n::LocalizedText::new("Main Database"),
            description: unbound_i18n::LocalizedText::new("Destructive cold restart target."),
            risk_tier: ResetRiskTier::DestructiveData,
            phase: ResetExecutionPhase::OnRestartCold,
            default_selected_in_hard_reset: true,
            requires_irreversible_ack: true,
            builtin: false,
        });

        let handled = handle_settings_reset_event(
            &mut bridge,
            &SettingsEvent::ResetPresetRequested(ResetPreset::Safe),
            &mut store,
            &mut view_state,
        );
        assert!(handled);
        assert!(view_state.active_modal.is_none());
        assert!(view_state.reset_runtime.last_report.is_some());

        let handled = handle_settings_reset_event(
            &mut bridge,
            &SettingsEvent::ResetTargetsRequested(vec!["host.db.main".to_owned()]),
            &mut store,
            &mut view_state,
        );
        assert!(handled);
        assert_eq!(
            view_state.active_modal.as_deref(),
            Some(MODAL_ID_CONFIRM_RESET_TARGETS)
        );
        assert!(handle_settings_reset_event(
            &mut bridge,
            &SettingsEvent::ResetTargetsConfirmed(vec!["host.db.main".to_owned()]),
            &mut store,
            &mut view_state,
        ));
        assert_eq!(
            view_state.active_modal.as_deref(),
            Some(MODAL_ID_CONFIRM_RESET_TARGETS)
        );
        assert!(view_state.reset_runtime.last_pending_plan.is_none());

        view_state
            .reset_runtime
            .pending_confirmation
            .as_mut()
            .expect("pending confirmation")
            .irreversible_acked = true;
        assert!(handle_settings_reset_event(
            &mut bridge,
            &SettingsEvent::ResetTargetsConfirmed(vec!["host.db.main".to_owned()]),
            &mut store,
            &mut view_state,
        ));
        assert!(view_state.active_modal.is_none());
        assert_eq!(
            view_state
                .reset_runtime
                .last_pending_plan
                .as_ref()
                .map(|p| p.target_ids.clone()),
            Some(vec!["host.db.main".to_owned()])
        );
    }

    #[test]
    fn pending_reset_plan_atomic_roundtrip_claim_once_and_corrupt_degradation() {
        let dir = unique_temp_dir("pending-plan");
        let plan_path = dir.join("pending-reset-plan.json");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(claim_pending_reset_plan(&plan_path), None);

        let plan = PendingResetPlan::new(1_700_000_001_000, vec!["host.db.main".to_owned()], true);
        write_pending_reset_plan(&plan_path, &plan).expect("write pending reset plan");
        assert!(plan_path.exists());

        let claimed = claim_pending_reset_plan(&plan_path);
        assert_eq!(claimed, Some(plan));
        assert!(!plan_path.exists());
        assert_eq!(claim_pending_reset_plan(&plan_path), None);

        std::fs::write(&plan_path, "{broken json").expect("write corrupt plan");
        assert_eq!(claim_pending_reset_plan(&plan_path), None);
        assert!(!plan_path.exists());

        std::fs::write(
            &plan_path,
            r#"{"schema_version":999,"created_at_unix_ms":1,"target_ids":["host.db.main"],"reset_boot_sentinel":true}"#,
        )
        .expect("write future schema plan");
        assert_eq!(claim_pending_reset_plan(&plan_path), None);
        assert!(!plan_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_reset_report_roundtrip_take_once_and_corrupt_degradation() {
        let dir = unique_temp_dir("last-report");
        let report_path = dir.join("last-reset-report.json");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(take_last_reset_report(&report_path), None);

        let mut report = ResetExecutionReport::new();
        report.push(ResetTargetOutcome {
            target_id: "host.db.main".to_owned(),
            phase: ResetExecutionPhase::OnRestartCold,
            status: ResetTargetStatus::Succeeded,
        });
        report.push(ResetTargetOutcome {
            target_id: "host.cache.thumbs".to_owned(),
            phase: ResetExecutionPhase::LiveHot,
            status: ResetTargetStatus::Failed {
                reason: "file locked".to_owned(),
            },
        });

        write_last_reset_report(&report_path, &report).expect("write last reset report");
        assert!(report_path.exists());

        assert_eq!(take_last_reset_report(&report_path), Some(report));
        assert!(!report_path.exists());
        assert_eq!(take_last_reset_report(&report_path), None);

        std::fs::write(&report_path, "not-valid-json").expect("write corrupt report");
        assert_eq!(take_last_reset_report(&report_path), None);
        assert!(!report_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
