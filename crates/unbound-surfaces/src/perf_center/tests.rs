//! 性能诊断中心单元测试：快照消费、扩展槽、纯内存实验开关、空态/高负载态与 7 语种词典校验。

use unbound_app::performance::{TelemetryConsumer, TelemetryConsumers};
use unbound_i18n::Locale;
use unbound_widgets::performance_monitor::telemetry_types::{
    DroppedFrameSpike, MetricAvailability, RamLedger, TelemetryMode, VramLedgerSnapshot,
};
use unbound_widgets::{
    CpuStageTiming, PerfSeverity, PerformanceFrameSample, PerformanceSnapshot, ScrollPersistence,
};

use crate::i18n::SurfaceStrings;

use super::*;

#[test]
fn empty_snapshot_produces_idle_summary_without_fake_zeros() {
    let perf = PerformanceSnapshot::default();
    let snapshot = PerfCenterSnapshot {
        mode: TelemetryMode::Off,
        consumers: TelemetryConsumers::NONE,
        performance: &perf,
        ram_ledger: None,
        vram_ledger: None,
        incidents: &[],
        extension_kpis: &[],
        extension_cards: &[],
    };

    let summary = compute_overview_summary(&snapshot);
    assert!(summary.is_empty);
    assert!(!summary.is_over_budget);
    assert_eq!(summary.severity, PerfSeverity::Idle);
    assert_eq!(summary.compliance_percent, None);
    assert_eq!(summary.dropped_in_history, 0);
    assert_eq!(summary.incident_count, 0);
    assert_eq!(summary.ram_working_set_bytes, None);
    assert_eq!(summary.vram_usage_bytes, None);
}

#[test]
fn snapshot_consumption_computes_compliance_and_ledgers() {
    let perf = PerformanceSnapshot {
        is_idle: false,
        fps: 60.0,
        frame_ms: 12.0,
        budget_ms: 16.67,
        cpu: CpuStageTiming {
            tick_ms: 1.0,
            view_ms: 3.0,
            layout_ms: 2.0,
            upload_ms: 1.5,
            render_ms: 4.5,
        },
        history: vec![
            PerformanceFrameSample {
                work_ms: 10.0,
                is_idle_wake: false,
                ..Default::default()
            },
            PerformanceFrameSample {
                work_ms: 12.0,
                is_idle_wake: false,
                ..Default::default()
            },
            PerformanceFrameSample {
                work_ms: 20.0,
                is_idle_wake: false,
                ..Default::default()
            },
            PerformanceFrameSample {
                work_ms: 300.0,
                is_idle_wake: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let ram = RamLedger {
        process_availability: MetricAvailability::Available,
        working_set_bytes: Some(256 * 1024 * 1024),
        ui_world_bytes: 1024,
        layout_cache_bytes: 2048,
        ..Default::default()
    };
    let mut vram = VramLedgerSnapshot::unavailable("extension_unsupported");
    vram.vram.usage_bytes = 999;

    let mut consumers = TelemetryConsumers::NONE;
    consumers.set(TelemetryConsumer::DevToolsPerf, true);

    let snapshot = PerfCenterSnapshot {
        mode: TelemetryMode::Live,
        consumers,
        performance: &perf,
        ram_ledger: Some(&ram),
        vram_ledger: Some(&vram),
        incidents: &[],
        extension_kpis: &[],
        extension_cards: &[],
    };

    let summary = compute_overview_summary(&snapshot);
    assert!(!summary.is_empty);
    assert!(summary.is_over_budget);
    assert_eq!(summary.severity, PerfSeverity::Caution);
    assert_eq!(summary.dropped_in_history, 1);
    assert!((summary.compliance_percent.unwrap_or(0.0) - 66.666_67).abs() < 0.01);
    assert_eq!(summary.ram_working_set_bytes, Some(256 * 1024 * 1024));
    assert_eq!(summary.ram_framework_tracked_bytes, Some(3072));
    // 驱动预算不可用时严禁伪造或透出未验证 usage_bytes。
    assert_eq!(summary.vram_usage_bytes, None);
}

#[test]
fn high_load_snapshot_escalates_to_critical_and_tracks_incidents() {
    let perf = PerformanceSnapshot {
        is_idle: false,
        fps: 24.0,
        frame_ms: 32.0,
        budget_ms: 16.0,
        history: vec![PerformanceFrameSample {
            work_ms: 32.0,
            is_idle_wake: false,
            ..Default::default()
        }],
        ..Default::default()
    };

    let spikes = vec![DroppedFrameSpike {
        frame_index: 42,
        timestamp_ms: 1000.0,
        work_ms: 32.0,
        gpu_ms: Some(18.5),
        primitives: 1500,
        draw_calls: 12,
    }];

    let snapshot = PerfCenterSnapshot {
        mode: TelemetryMode::Recording,
        consumers: TelemetryConsumers::F9_HUD,
        performance: &perf,
        ram_ledger: None,
        vram_ledger: None,
        incidents: &spikes,
        extension_kpis: &[],
        extension_cards: &[],
    };

    let summary = compute_overview_summary(&snapshot);
    assert!(!summary.is_empty);
    assert!(summary.is_over_budget);
    assert_eq!(summary.severity, PerfSeverity::Critical);
    assert_eq!(summary.incident_count, 1);
    assert_eq!(summary.compliance_percent, Some(0.0));
}

#[test]
fn extension_slots_hold_host_kpis_and_cards_without_business_coupling() {
    let kpis = [PerfExtensionKpi::new("custom.queue", "Queue Depth", "4")
        .with_detail("active jobs")
        .with_severity(PerfSeverityKey::Info)];
    let cards = [PerfExtensionCard::new("custom.cache", "Host Cache")
        .with_summary("Read-only diagnostic summary")
        .with_severity(PerfSeverityKey::Good)
        .with_row(PerfExtensionMetricRow::new("Hit Rate", "98.2%"))];

    assert_eq!(kpis[0].id, "custom.queue");
    assert_eq!(kpis[0].detail.as_deref(), Some("active jobs"));
    assert_eq!(cards[0].rows.len(), 1);
    assert_eq!(cards[0].rows[0].value, "98.2%");
}

#[test]
fn experiment_flags_toggle_and_reset_purely_in_memory() {
    let mut state = PerformanceCenterViewState::new().with_experiment_flags(vec![
        PerfExperimentFlag::new("exp.a", "Flag A", false),
        PerfExperimentFlag::new("exp.b", "Flag B", true).with_description("desc"),
    ]);

    assert_eq!(
        state.content_scroll_persistence,
        ScrollPersistence::Ephemeral
    );
    assert_eq!(state.experiment_flag_enabled("exp.a"), Some(false));
    assert_eq!(state.experiment_flag_enabled("exp.b"), Some(true));
    assert_eq!(state.experiment_flag_enabled("exp.missing"), None);

    let key_a = PerformanceCenterActionDecoder::experiment_flag_key(0);
    let ev = PerformanceCenterActionDecoder::decode_key(key_a, &state);
    assert_eq!(
        ev,
        Some(PerformanceCenterEvent::ToggleExperimentFlag(
            "exp.a".to_owned()
        ))
    );
    assert!(apply_performance_center_event(&mut state, &ev.unwrap()));
    assert_eq!(state.experiment_flag_enabled("exp.a"), Some(true));

    // 切换未注册 ID 不会改变状态。
    assert!(!apply_performance_center_event(
        &mut state,
        &PerformanceCenterEvent::ToggleExperimentFlag("exp.unknown".to_owned())
    ));

    // 重置恢复默认值。
    let reset_ev = PerformanceCenterActionDecoder::decode_key(PERF_CENTER_RESET_FLAGS_KEY, &state);
    assert_eq!(reset_ev, Some(PerformanceCenterEvent::ResetExperimentFlags));
    assert!(apply_performance_center_event(
        &mut state,
        &reset_ev.unwrap()
    ));
    assert_eq!(state.experiment_flag_enabled("exp.a"), Some(false));
    assert_eq!(state.experiment_flag_enabled("exp.b"), Some(true));
    assert!(!apply_performance_center_event(
        &mut state,
        &PerformanceCenterEvent::ResetExperimentFlags
    ));
}

#[test]
fn action_decoder_round_trips_sections_and_commands_and_rejects_foreign_keys() {
    let mut state = PerformanceCenterViewState::new();

    for section in PerformanceCenterSection::ALL {
        let key = PerformanceCenterActionDecoder::select_section_key(section);
        let decoded = PerformanceCenterActionDecoder::decode_key(key, &state);
        assert_eq!(
            decoded,
            Some(PerformanceCenterEvent::SelectSection(section))
        );
        let _ = apply_performance_center_event(&mut state, &decoded.unwrap());
        assert_eq!(state.selected_section, section);
    }

    let checkup =
        PerformanceCenterActionDecoder::decode_key(PERF_CENTER_TRIGGER_CHECKUP_KEY, &state);
    assert_eq!(checkup, Some(PerformanceCenterEvent::TriggerCheckup));
    assert!(apply_performance_center_event(
        &mut state,
        &checkup.unwrap()
    ));
    assert_eq!(state.checkup_request_count, 1);

    let clear = PerformanceCenterActionDecoder::decode_key(PERF_CENTER_CLEAR_INCIDENTS_KEY, &state);
    assert_eq!(clear, Some(PerformanceCenterEvent::ClearIncidents));
    assert!(apply_performance_center_event(&mut state, &clear.unwrap()));
    assert_eq!(state.clear_incidents_count, 1);

    assert_eq!(
        PerformanceCenterActionDecoder::decode_key(0xDEAD_BEEF_0000_0001, &state),
        None
    );
}

#[test]
fn perf_center_i18n_keys_are_populated_across_all_seven_locales() {
    for locale in Locale::ALL {
        let s = SurfaceStrings::for_locale(locale);
        assert!(!s.perf_center_section_overview.trim().is_empty());
        assert!(!s.perf_center_section_details.trim().is_empty());
        assert!(!s.perf_center_section_experiments.trim().is_empty());
        assert!(!s.perf_center_kpi_fps_label.trim().is_empty());
        assert!(!s.perf_center_kpi_budget_label.trim().is_empty());
        assert!(!s.perf_center_kpi_stutter_label.trim().is_empty());
        assert!(!s.perf_center_kpi_memory_label.trim().is_empty());
        assert!(!s.perf_center_empty_title.trim().is_empty());
        assert!(!s.perf_center_high_load_title.trim().is_empty());
        assert!(!s.perf_center_experiments_note.trim().is_empty());
        assert!(!s.perf_center_checkup_action.trim().is_empty());
        assert!(!s.perf_center_incidents_clear.trim().is_empty());
        assert!(!s.perf_center_title.trim().is_empty());
        assert!(!s.perf_center_landmark_label.trim().is_empty());
        assert!(!s.perf_center_checkup_running.trim().is_empty());
        assert!(!s.perf_center_checkup_completed.trim().is_empty());
        assert!(!s.perf_center_incidents_show_all.trim().is_empty());
        assert!(!s.perf_center_incidents_show_less.trim().is_empty());
        assert!(!s.perf_center_incidents_filter_all.trim().is_empty());
        assert!(!s.perf_center_incidents_filter_severe.trim().is_empty());
        assert!(!s.perf_center_experiments_modified.trim().is_empty());
    }
}

#[test]
fn modified_flags_and_checkup_in_progress_and_incident_controls_work() {
    let mut state = PerformanceCenterViewState::new().with_experiment_flags(vec![
        PerfExperimentFlag::new("exp.alpha", "Alpha", false),
        PerfExperimentFlag::new("exp.beta", "Beta", true),
    ]);

    assert!(!state.has_modified_experiment_flags());
    assert_eq!(state.modified_experiment_flag_count(), 0);
    assert!(!state.checkup_in_progress);

    // 稳定 flag_id 哈希键与下标无关。
    let key_beta = PerformanceCenterActionDecoder::experiment_flag_id_key("exp.beta");
    let decoded_beta = PerformanceCenterActionDecoder::decode_key(key_beta, &state);
    assert_eq!(
        decoded_beta,
        Some(PerformanceCenterEvent::ToggleExperimentFlag(
            "exp.beta".to_owned()
        ))
    );
    assert!(apply_performance_center_event(
        &mut state,
        &decoded_beta.unwrap()
    ));
    assert!(state.has_modified_experiment_flags());
    assert_eq!(state.modified_experiment_flag_count(), 1);

    // 体检请求置位 checkup_in_progress。
    assert!(apply_performance_center_event(
        &mut state,
        &PerformanceCenterEvent::TriggerCheckup
    ));
    assert!(state.checkup_in_progress);
    assert_eq!(state.checkup_request_count, 1);

    // 卡顿列表展开/收起与严重度筛选键。
    let toggle_ev =
        PerformanceCenterActionDecoder::decode_key(PERF_CENTER_TOGGLE_INCIDENTS_KEY, &state);
    assert_eq!(
        toggle_ev,
        Some(PerformanceCenterEvent::ToggleIncidentsExpanded)
    );
    assert!(apply_performance_center_event(
        &mut state,
        &toggle_ev.unwrap()
    ));
    assert!(state.incidents_expanded);

    let severe_ev =
        PerformanceCenterActionDecoder::decode_key(PERF_CENTER_INCIDENTS_FILTER_SEVERE_KEY, &state);
    assert_eq!(
        severe_ev,
        Some(PerformanceCenterEvent::SetSevereIncidentsOnly(true))
    );
    assert!(apply_performance_center_event(
        &mut state,
        &severe_ev.unwrap()
    ));
    assert!(state.severe_incidents_only);
    assert!(!apply_performance_center_event(
        &mut state,
        &PerformanceCenterEvent::SetSevereIncidentsOnly(true)
    ));

    let all_ev =
        PerformanceCenterActionDecoder::decode_key(PERF_CENTER_INCIDENTS_FILTER_ALL_KEY, &state);
    assert_eq!(
        all_ev,
        Some(PerformanceCenterEvent::SetSevereIncidentsOnly(false))
    );
    assert!(apply_performance_center_event(&mut state, &all_ev.unwrap()));
    assert!(!state.severe_incidents_only);
}

#[test]
fn non_finite_metrics_are_sanitized_in_overview_summary_and_flag_collisions_return_none() {
    let perf = PerformanceSnapshot {
        is_idle: false,
        fps: f32::NAN,
        frame_ms: f32::INFINITY,
        budget_ms: f32::NAN,
        ..PerformanceSnapshot::default()
    };

    let snapshot = PerfCenterSnapshot {
        mode: TelemetryMode::Live,
        consumers: TelemetryConsumers::default(),
        performance: &perf,
        ram_ledger: None,
        vram_ledger: None,
        incidents: &[],
        extension_kpis: &[],
        extension_cards: &[],
    };
    let summary = compute_overview_summary(&snapshot);
    assert!(summary.fps.is_finite() && summary.fps >= 0.0);
    assert!(summary.frame_ms.is_finite() && summary.frame_ms >= 0.0);
    assert!(summary.budget_ms.is_finite() && summary.budget_ms >= 0.1);

    // 重复 ID 触发哈希冲突守卫时返回 None，避免误切换。
    let state = PerformanceCenterViewState::new().with_experiment_flags(vec![
        PerfExperimentFlag::new("dup_flag", "Flag A", false),
        PerfExperimentFlag::new("dup_flag", "Flag B", true),
    ]);
    let key = PerformanceCenterActionDecoder::experiment_flag_id_key("dup_flag");
    assert_eq!(
        PerformanceCenterActionDecoder::decode_key(key, &state),
        None
    );
}
