//! 通用窗口内容护盾（`WindowContentShield`）、DWM Cloak 遮挡区分与 Iconic 占位位图公开契约测试。

use std::time::Instant;

use unbound_math::Rect;
use unbound_platform::{
    ContentShieldSyncDecision, ContentShieldTrigger, DwmCloakState, Extent, IconicPlaceholderCache,
    IconicPlaceholderEmblem, IconicPlaceholderSpec, MAX_ICONIC_BITMAP_DIMENSION,
    MAX_ICONIC_CACHE_ENTRIES, OcclusionMonitor, PlatformEvent, PlatformState, PresentWaitPolicy,
    RenderThrottleState, WIN32_DWM_CLOAKED_APP, WIN32_DWM_CLOAKED_INHERITED,
    WIN32_DWM_CLOAKED_SHELL, Win32NcMinButtonAction, WindowConfig, WindowContentShieldControl,
    WindowContentShieldPolicy, apply, clamp_iconic_bitmap_size,
    decode_dwm_iconic_thumbnail_max_size, evaluate_content_shield_trigger,
    is_dwm_cloak_occluding_target, render_iconic_placeholder_bgra,
    resolve_win32_nc_min_button_action,
};

#[test]
fn disabled_policy_keeps_ordinary_windows_free_of_cloak_and_iconic_takeover() {
    let mut control = WindowContentShieldControl::new();
    assert_eq!(control.policy, WindowContentShieldPolicy::disabled());
    assert!(!control.cloaked);
    assert!(!control.needs_clean_present_before_uncloak);
    assert!(!control.iconic_representation_enabled);

    for trigger in [
        ContentShieldTrigger::Minimized,
        ContentShieldTrigger::SessionLocked,
        ContentShieldTrigger::PowerSuspending,
    ] {
        let decision = control.apply_sync_trigger(trigger);
        assert_eq!(decision, ContentShieldSyncDecision::none());
        assert!(!decision.is_active());
    }

    assert!(!control.cloaked);
    assert!(!control.needs_clean_present_before_uncloak);
    assert!(!control.iconic_representation_enabled);
    assert_eq!(
        resolve_win32_nc_min_button_action(false, control.policy),
        Win32NcMinButtonAction::DirectMinimize
    );
}

#[test]
fn enabled_policy_triggers_sync_cloak_clean_present_flag_and_iconic_activation() {
    let mut control = WindowContentShieldControl::new();
    control.policy = WindowContentShieldPolicy {
        cloak_on_minimize: true,
        cloak_on_session_lock: true,
        cloak_on_power_suspend: true,
        intercept_nc_minimize_button: true,
        enable_iconic_placeholder_on_trigger: true,
    };

    for trigger in [
        ContentShieldTrigger::Minimized,
        ContentShieldTrigger::SessionLocked,
        ContentShieldTrigger::PowerSuspending,
    ] {
        let decision = evaluate_content_shield_trigger(control.policy, trigger);
        assert_eq!(
            decision,
            ContentShieldSyncDecision {
                apply_cloak: true,
                mark_needs_clean_present: true,
                activate_iconic_placeholder: true,
            }
        );
    }

    let applied = control.apply_sync_trigger(ContentShieldTrigger::SessionLocked);
    assert!(applied.apply_cloak);
    assert!(control.cloaked);
    assert!(control.needs_clean_present_before_uncloak);
    assert!(control.iconic_representation_enabled);
}

#[test]
fn nc_min_button_and_minimize_requested_event_pass_through_platform_state_losslessly() {
    let policy = WindowContentShieldPolicy {
        cloak_on_minimize: true,
        ..WindowContentShieldPolicy::disabled()
    };
    assert_eq!(
        resolve_win32_nc_min_button_action(false, policy),
        Win32NcMinButtonAction::EmitMinimizeRequested
    );

    let cfg = WindowConfig::default();
    let mut state = PlatformState::new(
        &cfg,
        Extent::new(1280, 720),
        PresentWaitPolicy::from_extensions(&[]),
    );
    let out = apply(
        &mut state,
        &PlatformEvent::MinimizeRequested,
        Instant::now(),
    );
    assert_eq!(out, vec![PlatformEvent::MinimizeRequested]);
}

#[test]
fn occlusion_probe_treats_app_cloak_as_active_and_shell_or_inherited_as_suspended() {
    let rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut monitor = OcclusionMonitor::new();

    assert!(!is_dwm_cloak_occluding_target(WIN32_DWM_CLOAKED_APP));
    assert!(is_dwm_cloak_occluding_target(WIN32_DWM_CLOAKED_SHELL));
    assert!(is_dwm_cloak_occluding_target(WIN32_DWM_CLOAKED_INHERITED));
    assert!(DwmCloakState::from_raw_bits(WIN32_DWM_CLOAKED_APP).is_app_only_cloaked());

    assert_eq!(
        monitor.evaluate_occlusion_with_cloak_bits(
            rect,
            false,
            true,
            true,
            WIN32_DWM_CLOAKED_APP,
            &[],
        ),
        RenderThrottleState::Active
    );
    assert!(!monitor.is_occluded());

    assert_eq!(
        monitor.evaluate_occlusion_with_cloak_bits(
            rect,
            false,
            true,
            true,
            WIN32_DWM_CLOAKED_SHELL,
            &[],
        ),
        RenderThrottleState::Suspended
    );
    assert!(monitor.is_occluded());

    assert_eq!(
        monitor.evaluate_occlusion_with_cloak_bits(
            rect,
            false,
            true,
            true,
            WIN32_DWM_CLOAKED_INHERITED,
            &[],
        ),
        RenderThrottleState::Suspended
    );
    assert!(monitor.is_occluded());
}

#[test]
fn iconic_placeholder_bitmap_generator_and_bounded_cache_contract() {
    assert_eq!(
        decode_dwm_iconic_thumbnail_max_size(((200usize << 16) | 120usize) as isize),
        (200, 120)
    );
    assert_eq!(
        clamp_iconic_bitmap_size(0, MAX_ICONIC_BITMAP_DIMENSION + 500),
        (1, MAX_ICONIC_BITMAP_DIMENSION)
    );

    let spec_a = IconicPlaceholderSpec::new(
        [24, 28, 36, 255],
        [200, 210, 224, 255],
        IconicPlaceholderEmblem::ShieldOutline,
    );
    let direct = render_iconic_placeholder_bgra(spec_a, 200, 120);
    assert_eq!(direct.bgra.len(), 200 * 120 * 4);
    assert_eq!(&direct.bgra[0..4], &[36, 28, 24, 255]);
    assert!(
        direct
            .bgra
            .chunks_exact(4)
            .any(|px| px != [36, 28, 24, 255])
    );

    let mut cache = IconicPlaceholderCache::new();
    let _ = cache.get_or_render(spec_a, 200, 120);
    let _ = cache.get_or_render(spec_a, 200, 120);
    assert_eq!(cache.render_count(), 1);
    assert_eq!(cache.hit_count(), 1);

    // 连续写入超过上限的不同尺寸时，缓存条目数严格受限且不泄漏。
    for idx in 0..(MAX_ICONIC_CACHE_ENTRIES as u32 + 3) {
        let _ = cache.get_or_render(spec_a, 64 + idx * 16, 48 + idx * 8);
    }
    assert_eq!(cache.len(), MAX_ICONIC_CACHE_ENTRIES);
    cache.clear();
    assert!(cache.is_empty());
}
