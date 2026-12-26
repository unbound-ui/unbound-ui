use std::time::{Duration, Instant};

use unbound_app::prelude::PointerButton;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FramePacingConfig,
    FrameRateCap, InteractiveFrameRateCap, PresentShortCircuitInput, PresentSyncMode, ViewBuilder,
    apply_pointer_move_frame_pacing, should_short_circuit_identical_present,
};
use unbound_math::Vec2;
use unbound_platform::{
    FramePacer, compute_global_next_wake, evaluate_window_render_gate, resolve_display_refresh_hz,
};
use unbound_widgets::ButtonDesc;
use unbound_widgets::diff::SceneDiff;

struct HoverTestApp {
    clicks: u32,
}

impl Application for HoverTestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { .. } = event {
            self.clicks += 1;
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let label = format!("Clicks {}", self.clicks);
        view.button(10, ButtonDesc::label(label));
    }
}

#[test]
fn pointer_move_over_empty_area_produces_zero_dirty_flags_and_zero_redraws() {
    let mut rt = AppRuntime::new(HoverTestApp { clicks: 0 }, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);

    for step in 0..100 {
        let pos = Vec2::new(300.0 + (step % 50) as f32, 250.0 + (step / 50) as f32);
        let dirty = rt.pointer_move(pos);
        assert_eq!(
            dirty,
            DirtyFlags::NONE,
            "empty-area pointer_move at step {step} must not dirty the scene"
        );
    }

    let enter_dirty = rt.pointer_move(Vec2::new(24.0, 16.0));
    assert_eq!(
        enter_dirty,
        DirtyFlags::PAINT,
        "entering a button must mark PAINT dirty once"
    );

    for dx in 1..10 {
        let inside_dirty = rt.pointer_move(Vec2::new(24.0 + dx as f32, 16.0));
        assert_eq!(
            inside_dirty,
            DirtyFlags::NONE,
            "moving inside the same hovered button without cursor/target change must stay clean"
        );
    }

    let leave_dirty = rt.pointer_move(Vec2::new(450.0, 320.0));
    assert_eq!(
        leave_dirty,
        DirtyFlags::PAINT,
        "leaving a hovered button must mark PAINT dirty once"
    );
    let after_leave = rt.pointer_move(Vec2::new(455.0, 325.0));
    assert_eq!(
        after_leave,
        DirtyFlags::NONE,
        "moving in empty area after leaving button must produce zero dirty flags"
    );
}

#[test]
fn high_polling_rate_1000hz_hover_produces_zero_presents_and_drag_is_capped_with_tail_frame() {
    let mut rt = AppRuntime::new(HoverTestApp { clicks: 0 }, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);

    let cfg = FramePacingConfig {
        base_cap: FrameRateCap::MatchDisplay,
        interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
        interactive_tail_ms: 150,
        present_sync_mode: PresentSyncMode::Auto,
        ..FramePacingConfig::default()
    };
    let mut pacer = FramePacer::with_config(cfg, 60.0);
    let t0 = Instant::now();
    pacer.on_present(t0);
    pacer.set_animating(false);

    let mut hover_presents = 0u32;
    for ms in 1..=1000u64 {
        let now = t0 + Duration::from_millis(ms);
        let dirty = rt.pointer_move(Vec2::new(350.0 + (ms % 80) as f32, 260.0));
        if dirty != DirtyFlags::NONE {
            pacer.note_dirty();
        }
        if evaluate_window_render_gate(&mut pacer, false, false, now) {
            hover_presents += 1;
            pacer.on_present(now);
        }
    }
    assert_eq!(
        hover_presents, 0,
        "1000 Hz empty-area hover must produce 0 GPU presents"
    );

    let drag_start = t0 + Duration::from_secs(2);
    let mut drag_presents = 0u32;
    let mut last_presented_seq = 0u32;
    for ms in 1..=1000u64 {
        let now = drag_start + Duration::from_millis(ms);
        pacer.note_interaction(now);
        pacer.note_dirty();
        if evaluate_window_render_gate(&mut pacer, false, false, now) {
            drag_presents += 1;
            last_presented_seq = ms as u32;
            pacer.on_present(now);
        }
    }
    assert!(
        (200..=245).contains(&drag_presents),
        "1000 Hz drag under FollowInputWithCap(240) must cap near 240 FPS, got {drag_presents}"
    );
    let settle_now = drag_start + Duration::from_millis(1010);
    if last_presented_seq < 1000 {
        assert!(
            evaluate_window_render_gate(&mut pacer, false, false, settle_now),
            "pending tail frame must be presented once interactive interval elapses"
        );
        pacer.on_present(settle_now);
    }
    assert!(
        pacer.next_wake(settle_now).is_none(),
        "after tail frame settles with no animation, pacer must return to 0-FPS sleep"
    );
}

#[test]
fn zero_fps_idle_sleep_and_zero_latency_first_frame_wake() {
    let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
    let t0 = Instant::now();
    pacer.on_present(t0);
    pacer.set_animating(false);

    assert_eq!(pacer.next_wake(t0), None);
    assert!(!pacer.should_render(t0 + Duration::from_millis(50)));

    let wake_now = t0 + Duration::from_millis(500);
    pacer.note_dirty();
    assert!(
        pacer.should_render(wake_now),
        "first frame after idle sleep >= frame interval must render with zero latency"
    );
    pacer.on_present(wake_now);
    assert_eq!(pacer.next_wake(wake_now), None);
}

#[test]
fn discrete_timer_wake_marks_dirty_without_bypassing_should_render() {
    let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
    let t0 = Instant::now();
    pacer.on_present(t0);
    pacer.set_animating(false);

    let too_early = t0 + Duration::from_millis(2);
    assert!(
        !evaluate_window_render_gate(&mut pacer, false, true, too_early),
        "discrete timer wake must not bypass FramePacer::should_render"
    );
    assert!(
        pacer.pending_frame(),
        "discrete timer wake must keep pending_frame armed for the next budget slot"
    );

    let on_budget = t0 + Duration::from_millis(18);
    assert!(
        evaluate_window_render_gate(&mut pacer, false, false, on_budget),
        "armed pending frame must render once frame interval elapses"
    );
}

#[test]
fn scene_diff_identical_short_circuit_contract_and_runtime_verification() {
    let base = PresentShortCircuitInput {
        diff_identical: true,
        first_frame_presented: true,
        swapchain_recreated_or_dirty: false,
        frame_dropped: false,
        aux_changed: false,
        theme_changed: false,
        blur_backfilled: false,
        has_gpu_resource_or_atlas_ops: false,
        has_pending_window_transition_or_splash: false,
        has_pending_render_capture: false,
        has_active_live_motion: false,
    };
    assert!(should_short_circuit_identical_present(base));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            diff_identical: false,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            first_frame_presented: false,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            swapchain_recreated_or_dirty: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            frame_dropped: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            aux_changed: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            theme_changed: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            blur_backfilled: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            has_gpu_resource_or_atlas_ops: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            has_pending_window_transition_or_splash: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            has_pending_render_capture: true,
            ..base
        }
    ));
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            has_active_live_motion: true,
            ..base
        }
    ));

    let mut rt = AppRuntime::new(HoverTestApp { clicks: 0 }, Vec2::new(400.0, 240.0));
    let _ = rt.frame(0.0);

    let report_same = rt.frame(0.0);
    assert!(
        matches!(report_same.diff, SceneDiff::Identical),
        "re-evaluating an unchanged runtime must produce SceneDiff::Identical"
    );
    assert!(should_short_circuit_identical_present(
        PresentShortCircuitInput {
            diff_identical: matches!(report_same.diff, SceneDiff::Identical),
            ..base
        }
    ));

    let _ = rt.pointer_down(Vec2::new(24.0, 16.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(24.0, 16.0), PointerButton::Left);
    let report_changed = rt.frame(0.0);
    assert!(
        !matches!(report_changed.diff, SceneDiff::Identical),
        "mutating UI text must produce a non-Identical SceneDiff"
    );
}

#[test]
fn multi_window_heterogeneous_refresh_rates_and_monitor_changed_sync() {
    let t0 = Instant::now();
    let mut win_60 = FramePacer::with_config(
        FramePacingConfig::default(),
        resolve_display_refresh_hz(Some(60.0)),
    );
    let mut win_144 = FramePacer::with_config(
        FramePacingConfig::default(),
        resolve_display_refresh_hz(Some(144.0)),
    );
    win_60.set_animating(true);
    win_144.set_animating(true);
    win_60.on_present(t0);
    win_144.on_present(t0);

    let global_wake = compute_global_next_wake([&win_60, &win_144], None, t0);
    assert_eq!(global_wake, win_144.next_wake(t0));

    let mut presents_60 = 0u32;
    let mut presents_144 = 0u32;
    for ms in 1..=1000u64 {
        let now = t0 + Duration::from_millis(ms);
        if win_60.should_render(now) {
            presents_60 += 1;
            win_60.on_present(now);
        }
        if win_144.should_render(now) {
            presents_144 += 1;
            win_144.on_present(now);
        }
    }
    assert!(
        (55..=62).contains(&presents_60),
        "60 Hz window should present ~60 frames/s, got {presents_60}"
    );
    assert!(
        (135..=146).contains(&presents_144),
        "144 Hz window should present ~144 frames/s, got {presents_144}"
    );

    win_60.set_display_refresh_hz(resolve_display_refresh_hz(Some(240.0)));
    let telemetry = win_60.telemetry(t0 + Duration::from_secs(1));
    assert!((telemetry.display_refresh_hz - 240.0).abs() < 0.01);
    assert!((telemetry.effective_cap_hz.unwrap_or_default() - 240.0).abs() < 0.01);
}

#[test]
fn app_context_frame_pacing_config_and_sync_mode_recreate_contract() {
    let mut rt = AppRuntime::new(HoverTestApp { clicks: 0 }, Vec2::new(400.0, 240.0));
    assert_eq!(
        rt.context().frame_pacing_config(),
        FramePacingConfig::default()
    );

    let custom = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(90),
        interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(180),
        interactive_tail_ms: 200,
        present_sync_mode: PresentSyncMode::StrictVSync,
        ..FramePacingConfig::default()
    };
    rt.context_mut().set_frame_pacing_config(custom);
    rt.context_mut().notify_interactive();

    assert_eq!(rt.context().frame_pacing_config(), custom);
    assert_eq!(
        rt.context().frame_pacing_telemetry().effective_cap_hz,
        Some(60.0)
    );

    assert!(!PresentSyncMode::Auto.needs_swapchain_recreate(PresentSyncMode::Auto));
    assert!(PresentSyncMode::Auto.needs_swapchain_recreate(PresentSyncMode::StrictVSync));
    assert!(
        PresentSyncMode::StrictVSync.needs_swapchain_recreate(PresentSyncMode::LowLatencyTearing)
    );
}

#[test]
fn animating_scene_diff_identical_short_circuit_avoids_busy_loop_and_preserves_measured_fps() {
    let mut rt = AppRuntime::new(HoverTestApp { clicks: 0 }, Vec2::new(400.0, 240.0));
    let _ = rt.frame(0.0);

    let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
    pacer.set_animating(true);
    let t0 = Instant::now();
    pacer.on_present(t0);
    let t1 = t0 + Duration::from_micros(16_667);
    pacer.on_present(t1);
    let real_fps = pacer.telemetry(t1).measured_present_fps;
    assert!(real_fps > 50.0 && real_fps < 70.0, "got {real_fps}");

    let t2 = t1 + Duration::from_micros(16_667);
    assert!(pacer.should_render(t2));
    let report = rt.frame(0.016);
    let short_circuit = should_short_circuit_identical_present(PresentShortCircuitInput {
        diff_identical: matches!(report.diff, SceneDiff::Identical),
        first_frame_presented: true,
        swapchain_recreated_or_dirty: false,
        frame_dropped: false,
        aux_changed: report.aux_changed,
        theme_changed: false,
        blur_backfilled: false,
        has_gpu_resource_or_atlas_ops: !report.atlas_uploads.is_empty(),
        has_pending_window_transition_or_splash: false,
        has_pending_render_capture: false,
        has_active_live_motion: false,
    });
    assert!(short_circuit);

    pacer.on_skipped_present(t2);
    assert!(!pacer.should_render(t2));
    assert!(
        pacer.next_wake(t2).is_some_and(|next| next > t2),
        "animating short-circuit must sleep until next frame slot instead of 0ms spin"
    );
    assert_eq!(pacer.telemetry(t2).measured_present_fps, real_fps);
}

#[test]
fn virtual_desktop_harness_runs_deterministically_with_zero_sleep_under_frame_pacing() {
    use unbound_app::testing::VirtualDesktopHarness;
    use unbound_platform::{DEFAULT_DISPLAY_REFRESH_HZ, WindowConfig, WindowId};

    let cfg = WindowConfig::default();
    assert_eq!(
        unbound_platform::initial_refresh_hz_from_interval(cfg.refresh),
        DEFAULT_DISPLAY_REFRESH_HZ
    );

    let started = Instant::now();
    let mut harness = VirtualDesktopHarness::new(cfg, |_id: WindowId, _c: &WindowConfig| {
        HoverTestApp { clicks: 0 }
    });
    let primary_id = harness.primary_window_id();

    for step in 0..20 {
        let report = harness
            .coordinator_mut()
            .registry_mut()
            .get_mut(primary_id)
            .expect("primary window")
            .runtime
            .frame(0.016);
        if step >= 2 {
            assert!(
                matches!(report.diff, SceneDiff::Identical),
                "headless steady frame {step} should converge to SceneDiff::Identical"
            );
        }
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "headless VirtualDesktopHarness must stay deterministic with zero real-time sleep"
    );
}

#[test]
fn default_unlimited_interactive_cap_unblocks_1000hz_drag_while_idle_sleeps() {
    let default_cfg = FramePacingConfig::default();
    assert_eq!(
        default_cfg.interactive_cap,
        InteractiveFrameRateCap::Unlimited,
        "default FramePacingConfig must use InteractiveFrameRateCap::Unlimited"
    );

    let mut pacer = FramePacer::with_config(default_cfg, 60.0);
    let t0 = Instant::now();
    pacer.on_present(t0);
    pacer.set_animating(false);

    let drag_start = t0 + Duration::from_secs(1);
    let mut drag_presents = 0u32;
    for ms in 1..=1000u64 {
        let now = drag_start + Duration::from_millis(ms);
        pacer.note_interaction(now);
        pacer.note_dirty();
        if evaluate_window_render_gate(&mut pacer, false, false, now) {
            drag_presents += 1;
            pacer.on_present(now);
        }
    }
    assert!(
        drag_presents >= 950,
        "1000 Hz drag under default Unlimited must follow input rate without 240 FPS cap, got {drag_presents}"
    );
    let active_telemetry = pacer.telemetry(drag_start + Duration::from_millis(1000));
    assert!(active_telemetry.interactive_boost_active);
    assert_eq!(active_telemetry.effective_cap_hz, None);

    assert!(
        pacer
            .next_wake(drag_start + Duration::from_millis(1010))
            .is_none(),
        "pacer must return to 0-FPS sleep once drag stops and no animation is active"
    );
}

#[test]
fn effective_hover_dirty_auto_upgrades_to_interactive_while_empty_hover_stays_zero_redraw() {
    let mut rt = AppRuntime::new(HoverTestApp { clicks: 0 }, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);

    let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
    let t0 = Instant::now();
    pacer.on_present(t0);
    pacer.set_animating(false);

    let mut empty_presents = 0u32;
    for ms in 1..=100u64 {
        let now = t0 + Duration::from_millis(ms);
        let dirty = rt.pointer_move(Vec2::new(350.0 + (ms % 40) as f32, 280.0));
        assert_eq!(dirty, DirtyFlags::NONE);
        assert!(
            !apply_pointer_move_frame_pacing(&mut pacer, dirty, now),
            "empty-area pointer_move must not auto-upgrade to interactive boost"
        );
        if dirty != DirtyFlags::NONE {
            pacer.note_dirty();
        }
        if evaluate_window_render_gate(&mut pacer, false, false, now) {
            empty_presents += 1;
            pacer.on_present(now);
        }
    }
    assert_eq!(empty_presents, 0);
    assert!(
        !pacer
            .telemetry(t0 + Duration::from_millis(100))
            .interactive_boost_active,
        "empty-area hover must keep interactive_boost_active == false"
    );

    let enter_at = t0 + Duration::from_millis(105);
    let enter_dirty = rt.pointer_move(Vec2::new(24.0, 16.0));
    assert_eq!(enter_dirty, DirtyFlags::PAINT);
    assert!(
        apply_pointer_move_frame_pacing(&mut pacer, enter_dirty, enter_at),
        "effective hover state change must auto-upgrade via note_interaction"
    );
    let enter_telemetry = pacer.telemetry(enter_at);
    assert!(enter_telemetry.interactive_boost_active);
    assert_eq!(enter_telemetry.effective_cap_hz, None);
    pacer.note_dirty();
    assert!(evaluate_window_render_gate(
        &mut pacer, false, false, enter_at
    ));
    pacer.on_present(enter_at);

    let inside_at = enter_at + Duration::from_millis(2);
    let inside_dirty = rt.pointer_move(Vec2::new(26.0, 16.0));
    assert_eq!(inside_dirty, DirtyFlags::NONE);
    assert!(!apply_pointer_move_frame_pacing(
        &mut pacer,
        inside_dirty,
        inside_at
    ));

    let leave_at = enter_at + Duration::from_millis(300);
    assert!(
        !pacer.telemetry(leave_at).interactive_boost_active,
        "interactive boost window must have expired after 300ms idle"
    );
    let leave_dirty = rt.pointer_move(Vec2::new(450.0, 320.0));
    assert_eq!(leave_dirty, DirtyFlags::PAINT);
    assert!(apply_pointer_move_frame_pacing(
        &mut pacer,
        leave_dirty,
        leave_at
    ));
    assert!(pacer.telemetry(leave_at).interactive_boost_active);
}
