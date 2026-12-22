//! 统一重置与清理运行态（`ResetBridge`、`InMemoryResetBridge`、阶段排序、隔离红线与确认弹窗门禁）单元测试。

use unbound_app::AlertFocus;
use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PROMPT_ID_WINDOW_CLOSE, PromptDescriptor,
    PromptSuppressionScope,
};
use unbound_settings_core::SettingsStore;
use unbound_settings_core::maintenance::{
    RESET_TARGET_GPU_PIPELINE_CACHE, RESET_TARGET_GPU_REPLAY_CACHE,
    RESET_TARGET_PROMPT_DECISIONS_DEDICATED, RESET_TARGET_SETTINGS_ALL, ResetExecutionPhase,
    ResetPreset, ResetRiskTier, ResetTarget, ResetTargetStatus,
};

use crate::event::{MODAL_ID_CONFIRM_RESET_TARGETS, SettingsEvent, SettingsViewState, apply_event};
use crate::i18n::{LocalizedText, SettingsStrings};
use crate::module::SettingsRegistry;
use crate::reset::{InMemoryResetBridge, ResetBridge, ResetRuntimeState, format_reset_bytes};
use crate::view::keys::{
    SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY, SETTINGS_RESET_TARGETS_CANCEL_KEY,
    SETTINGS_RESET_TARGETS_OK_KEY,
};
use crate::view::{SettingsActionDecoder, build_reset_targets_confirm_dialog};

fn custom_host_target(
    id: &str,
    risk_tier: ResetRiskTier,
    phase: ResetExecutionPhase,
    default_selected_in_hard_reset: bool,
    requires_irreversible_ack: bool,
) -> ResetTarget {
    ResetTarget {
        id: id.to_owned(),
        domain: "host_app".to_owned(),
        title: LocalizedText::new(id),
        description: LocalizedText::new(format!("Host app reset target {id}")),
        risk_tier,
        phase,
        default_selected_in_hard_reset,
        requires_irreversible_ack,
        builtin: false,
    }
}

#[test]
fn cleanable_targets_unlock_reset_even_when_store_has_no_modified_keys() {
    let mut store = SettingsStore::new();
    assert!(
        store.modified_keys().is_empty(),
        "fresh store should have no modified keys"
    );

    let mut view_state = SettingsViewState::new();
    assert!(
        view_state.reset_runtime.has_cleanable_targets(),
        "built-in framework targets must exist even when store is clean"
    );

    // 即使 store.modified_keys().is_empty()，仍可触发统一重置请求。
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetAllRequested,
    );
    assert!(view_state.is_reset_all_confirm_open());

    apply_event(&mut store, &mut view_state, &SettingsEvent::ModalClosed);
    assert!(!view_state.is_reset_all_confirm_open());
}

#[test]
fn execute_targets_follows_strict_phase_order_and_emits_pending_cold_plan() {
    let mut store = SettingsStore::new();
    let mut bridge = InMemoryResetBridge::new();
    bridge.now_ms = 1_700_000_000_000;
    bridge.register_target(custom_host_target(
        "host.db.main",
        ResetRiskTier::DestructiveData,
        ResetExecutionPhase::OnRestartCold,
        true,
        true,
    ));

    // 故意乱序传入三个阶段的目标。
    let requested = [
        "host.db.main",
        RESET_TARGET_GPU_PIPELINE_CACHE,
        RESET_TARGET_GPU_REPLAY_CACHE,
    ];
    let (report, pending_plan) = bridge.execute_targets(requested, &mut store);

    let outcome_phases: Vec<ResetExecutionPhase> =
        report.outcomes.iter().map(|o| o.phase).collect();
    assert_eq!(
        outcome_phases,
        vec![
            ResetExecutionPhase::LiveHot,
            ResetExecutionPhase::InvalidateAndSkipFlush,
            ResetExecutionPhase::OnRestartCold,
        ]
    );
    assert_eq!(
        bridge.executed_log,
        vec![
            (
                RESET_TARGET_GPU_REPLAY_CACHE.to_owned(),
                ResetExecutionPhase::LiveHot,
            ),
            (
                RESET_TARGET_GPU_PIPELINE_CACHE.to_owned(),
                ResetExecutionPhase::InvalidateAndSkipFlush,
            ),
        ]
    );
    assert_eq!(report.succeeded_count(), 2);
    assert_eq!(report.deferred_count(), 1);
    assert!(!report.has_failures());

    let plan = pending_plan.expect("OnRestartCold target must produce PendingResetPlan");
    assert_eq!(plan.created_at_unix_ms, 1_700_000_000_000);
    assert_eq!(plan.target_ids, vec!["host.db.main".to_owned()]);
    assert!(plan.reset_boot_sentinel);
}

#[test]
fn prompt_decision_store_isolates_dedicated_control_from_presets() {
    let mut store = SettingsStore::new();
    let mut bridge = InMemoryResetBridge::new();

    // 注册一个 GenericList 描述符（默认即 GenericList + Persistent）。
    bridge.prompt_decision_registry.register(
        PromptDescriptor::new(
            "generic.confirm_delete",
            "Delete confirmation",
            "Delete confirmation",
        )
        .action("proceed", "Proceed", "Proceed"),
    );

    bridge
        .prompt_decisions
        .remember(
            &bridge.prompt_decision_registry,
            "generic.confirm_delete",
            "proceed",
        )
        .expect("remember generic decision");
    bridge
        .prompt_decisions
        .set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY))
        .expect("remember dedicated window close decision");

    // 1. Safe 预设：两者都不清理。
    let (safe_report, _) = bridge.execute_preset(ResetPreset::Safe, &mut store);
    assert!(!safe_report.has_failures());
    assert_eq!(
        bridge.prompt_decisions.get("generic.confirm_delete"),
        Some("proceed")
    );
    assert_eq!(
        bridge.prompt_decisions.window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );

    // 2. SoftReset 预设：清理 GenericList，严格保留 DedicatedControl。
    let (soft_report, _) = bridge.execute_preset(ResetPreset::SoftReset, &mut store);
    assert!(!soft_report.has_failures());
    assert_eq!(bridge.prompt_decisions.get("generic.confirm_delete"), None);
    assert_eq!(
        bridge.prompt_decisions.window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );

    // 3. HardReset 预设：同样严格排除 DedicatedControl。
    let _ = bridge.execute_preset(ResetPreset::HardReset, &mut store);
    assert_eq!(
        bridge.prompt_decisions.window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );
    assert!(
        !bridge
            .executed_log
            .iter()
            .any(|(id, _)| id == RESET_TARGET_PROMPT_DECISIONS_DEDICATED)
    );

    // 4. 仅当显式勾选 DedicatedControl 目标时才允许清理。
    let (explicit_report, _) =
        bridge.execute_targets([RESET_TARGET_PROMPT_DECISIONS_DEDICATED], &mut store);
    assert_eq!(explicit_report.succeeded_count(), 1);
    assert_eq!(bridge.prompt_decisions.get(PROMPT_ID_WINDOW_CLOSE), None);
}

#[test]
fn partial_failure_continues_best_effort_and_records_all_errors() {
    let mut store = SettingsStore::new();
    let mut bridge = InMemoryResetBridge::new();
    bridge.set_simulated_failure(RESET_TARGET_GPU_PIPELINE_CACHE, "simulated I/O error");

    let (report, pending_plan) = bridge.execute_targets(
        [
            RESET_TARGET_GPU_REPLAY_CACHE,
            RESET_TARGET_GPU_PIPELINE_CACHE,
            RESET_TARGET_SETTINGS_ALL,
            "host.nonexistent.target",
        ],
        &mut store,
    );

    assert!(pending_plan.is_none());
    assert!(report.has_failures());
    assert_eq!(report.succeeded_count(), 1);
    assert_eq!(report.skipped_count(), 1);
    assert_eq!(report.failed_count(), 2);

    assert!(report.outcomes.iter().any(|o| {
        o.target_id == RESET_TARGET_GPU_PIPELINE_CACHE
            && matches!(&o.status, ResetTargetStatus::Failed { reason } if reason == "simulated I/O error")
    }));
    assert!(report.outcomes.iter().any(|o| {
        o.target_id == "host.nonexistent.target"
            && matches!(&o.status, ResetTargetStatus::Failed { reason } if reason.contains("unknown reset target"))
    }));
}

#[test]
fn destructive_confirmation_dialog_enforces_cancel_focus_and_irreversible_ack_gate() {
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::new();
    let registry = SettingsRegistry::with_default_modules();

    // 触发显式包含 DedicatedControl（DestructiveData + requires_irreversible_ack）的清理请求。
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetTargetsRequested(vec![
            RESET_TARGET_PROMPT_DECISIONS_DEDICATED.to_owned(),
            RESET_TARGET_GPU_REPLAY_CACHE.to_owned(),
        ]),
    );
    assert_eq!(
        view_state.active_modal.as_deref(),
        Some(MODAL_ID_CONFIRM_RESET_TARGETS)
    );
    assert!(!view_state.reset_runtime.can_confirm_pending());

    // 验证确认弹窗属性：默认焦点 Cancel、无彩色圆标、未勾选前确认按钮禁用、复选框存在未被清空。
    let dialog_unacked =
        build_reset_targets_confirm_dialog(&view_state, &SettingsStrings::EN, Locale::EnUs);
    assert!(dialog_unacked.is_destructive());
    assert!(!dialog_unacked.show_severity_badge);
    assert_eq!(dialog_unacked.resolved_initial_focus(), AlertFocus::Cancel);
    assert!(dialog_unacked.confirm.disabled);
    assert!(dialog_unacked.effective_checkbox().is_some());

    // 未勾选前解码确认按钮必须被拦截，且直接派发确认事件也保持弹窗打开。
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            SETTINGS_RESET_TARGETS_OK_KEY,
            &store,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        None
    );
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetTargetsConfirmed(vec![
            RESET_TARGET_PROMPT_DECISIONS_DEDICATED.to_owned(),
        ]),
    );
    assert!(view_state.is_reset_targets_confirm_open());

    // 勾选「我已知晓此操作无法撤销」。
    let toggle_ev = SettingsActionDecoder::decode_with_locale(
        SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY,
        &store,
        &mut view_state,
        &registry,
        Locale::EnUs,
    );
    assert_eq!(
        toggle_ev,
        Some(SettingsEvent::ResetIrreversibleAckToggled(true))
    );
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetIrreversibleAckToggled(true),
    );
    assert!(view_state.reset_runtime.can_confirm_pending());

    let dialog_acked =
        build_reset_targets_confirm_dialog(&view_state, &SettingsStrings::EN, Locale::EnUs);
    assert!(!dialog_acked.confirm.disabled);
    assert_eq!(dialog_acked.resolved_initial_focus(), AlertFocus::Cancel);

    // 勾选后解码确认按钮与取消按钮均正常。
    assert_eq!(
        SettingsActionDecoder::decode_with_locale(
            SETTINGS_RESET_TARGETS_CANCEL_KEY,
            &store,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::ModalClosed)
    );
    assert!(matches!(
        SettingsActionDecoder::decode_with_locale(
            SETTINGS_RESET_TARGETS_OK_KEY,
            &store,
            &mut view_state,
            &registry,
            Locale::EnUs,
        ),
        Some(SettingsEvent::ResetTargetsConfirmed(_))
    ));

    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetTargetsConfirmed(vec![
            RESET_TARGET_PROMPT_DECISIONS_DEDICATED.to_owned(),
        ]),
    );
    assert!(!view_state.is_reset_targets_confirm_open());
    assert!(view_state.reset_runtime.pending_confirmation.is_none());
}

#[test]
fn destructive_target_without_irreversible_ack_uses_never_suppress() {
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::new();
    view_state
        .reset_runtime
        .registry
        .register(custom_host_target(
            "host.logs.archive",
            ResetRiskTier::DestructiveData,
            ResetExecutionPhase::LiveHot,
            true,
            false,
        ));

    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetTargetsRequested(vec!["host.logs.archive".to_owned()]),
    );
    assert!(view_state.is_reset_targets_confirm_open());
    assert!(view_state.reset_runtime.can_confirm_pending());

    let dialog =
        build_reset_targets_confirm_dialog(&view_state, &SettingsStrings::EN, Locale::EnUs);
    assert_eq!(
        dialog.suppression_scope,
        Some(PromptSuppressionScope::NeverSuppress)
    );
    assert!(dialog.effective_checkbox().is_none());
    assert!(!dialog.confirm.disabled);
    assert_eq!(dialog.resolved_initial_focus(), AlertFocus::Cancel);
}

#[test]
fn reset_targets_executed_updates_status_summary_and_byte_formatter() {
    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::new();
    let mut bridge = InMemoryResetBridge::new();
    bridge.set_estimated_bytes(RESET_TARGET_GPU_PIPELINE_CACHE, 2 * 1024 * 1024);
    bridge.sync_estimates_to_state(&mut view_state.reset_runtime);

    let (report, pending_plan) =
        bridge.execute_targets([RESET_TARGET_GPU_REPLAY_CACHE], &mut store);
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetTargetsExecuted {
            report: report.clone(),
            pending_plan,
        },
    );

    assert_eq!(view_state.reset_runtime.last_report, Some(report.clone()));
    assert!(view_state.reset_runtime.last_status_message.is_none());
    assert!(
        SettingsStrings::EN
            .format_reset_report(&report)
            .contains("1 succeeded")
    );
    assert_eq!(format_reset_bytes(2 * 1024 * 1024), "2.0 MiB");
    assert_eq!(format_reset_bytes(512), "512 B");
    assert!(!ResetRuntimeState::plan_requires_confirmation(
        &view_state.reset_runtime.plan_preset(ResetPreset::Safe)
    ));
}

#[test]
fn reset_confirm_dialog_and_report_localize_across_all_seven_locales_and_isolate_zh_tw() {
    use unbound_settings_core::maintenance::{ResetExecutionReport, ResetTargetOutcome};

    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::new();
    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetTargetsRequested(vec![
            RESET_TARGET_PROMPT_DECISIONS_DEDICATED.to_owned(),
        ]),
    );

    let mut report = ResetExecutionReport::new();
    report.push(ResetTargetOutcome {
        target_id: RESET_TARGET_GPU_REPLAY_CACHE.to_owned(),
        phase: ResetExecutionPhase::LiveHot,
        status: ResetTargetStatus::Succeeded,
    });
    report.push(ResetTargetOutcome {
        target_id: RESET_TARGET_GPU_PIPELINE_CACHE.to_owned(),
        phase: ResetExecutionPhase::InvalidateAndSkipFlush,
        status: ResetTargetStatus::Failed {
            reason: "io error".to_owned(),
        },
    });

    for locale in Locale::ALL {
        let strings = SettingsStrings::for_locale(locale);
        let dialog = build_reset_targets_confirm_dialog(&view_state, &strings, locale);
        assert!(!dialog.title.trim().is_empty());
        assert!(!dialog.message.trim().is_empty());
        assert!(!dialog.confirm.label.trim().is_empty());
        assert!(!dialog.cancel.label.trim().is_empty());
        let checkbox = dialog
            .effective_checkbox()
            .expect("dedicated control target requires ack checkbox");
        assert!(!checkbox.label.trim().is_empty());
        assert!(
            dialog.message.contains(
                view_state
                    .reset_runtime
                    .registry
                    .get(RESET_TARGET_PROMPT_DECISIONS_DEDICATED)
                    .expect("dedicated target")
                    .title
                    .resolve(locale)
            )
        );
        assert!(
            dialog
                .message
                .contains(strings.reset_risk_tier_label(ResetRiskTier::DestructiveData))
        );

        let summary = strings.format_reset_report(&report);
        assert!(!summary.trim().is_empty());
        assert!(summary.contains('1'));
    }

    let zh_cn = SettingsStrings::for_locale(Locale::ZhCn);
    let zh_tw = SettingsStrings::for_locale(Locale::ZhTw);
    let dialog_cn = build_reset_targets_confirm_dialog(&view_state, &zh_cn, Locale::ZhCn);
    let dialog_tw = build_reset_targets_confirm_dialog(&view_state, &zh_tw, Locale::ZhTw);
    assert_ne!(dialog_cn.title, dialog_tw.title);
    assert_ne!(dialog_cn.message, dialog_tw.message);
    assert_ne!(dialog_cn.confirm.label, dialog_tw.confirm.label);
    assert_ne!(
        zh_cn.format_reset_report(&report),
        zh_tw.format_reset_report(&report)
    );
    assert_ne!(
        SettingsStrings::ZH.storage_reset_no_preset_targets,
        SettingsStrings::ZH_TW.storage_reset_no_preset_targets
    );
    assert_ne!(
        SettingsStrings::ZH.storage_reset_no_targets_selected,
        SettingsStrings::ZH_TW.storage_reset_no_targets_selected
    );
}

#[test]
fn empty_reset_plan_sets_localized_notice_without_english_fallback() {
    use crate::reset::ResetStatusNotice;

    let mut store = SettingsStore::new();
    let mut view_state = SettingsViewState::default();

    apply_event(
        &mut store,
        &mut view_state,
        &SettingsEvent::ResetTargetsRequested(Vec::new()),
    );
    assert_eq!(
        view_state.reset_runtime.last_status_notice,
        Some(ResetStatusNotice::NoTargetsSelected)
    );
    assert!(view_state.reset_runtime.last_status_message.is_none());

    for locale in Locale::ALL {
        let strings = SettingsStrings::for_locale(locale);
        assert!(!strings.storage_reset_no_preset_targets.is_empty());
        assert!(!strings.storage_reset_no_targets_selected.is_empty());
    }
}
