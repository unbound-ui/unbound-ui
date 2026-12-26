use unbound_platform::{
    ActiveChildSnapshot, AirspaceSyncAction, ChildAirspaceCoordinator, ChildAirspacePolicy,
    ChildFocusYieldState, ChildWindowConfig, ChildWindowHost, ChildWindowId, ChildWindowRect,
    FocusOwner, MainWindowMessageKind, MessageDisposition, MockChildWindowEvent, PopupHostRegistry,
    PopupSyncAction, PopupWindowConfig, SafeAreaInsets, ScreenRect, SharedMockChildWindowOps,
    WindowId, child_window_style_bits, classify_win32_message_kind, clip_rect_to_safe_area,
    logical_rect_to_physical, popup_host::popup_style_bits, should_yield_parent_message_to_child,
};

#[test]
fn child_window_host_clips_to_safe_area_and_tracks_parent_resize_and_dpi() {
    let ops = SharedMockChildWindowOps::new();
    let owner = WindowId(100);
    let insets = SafeAreaInsets::logical(40.0, 56.0, 48.0, 0.0);
    let config = ChildWindowConfig::new(
        owner,
        0x1234,
        1920,
        1080,
        ChildWindowRect::new(0, 0, 1920, 1080),
    )
    .with_scale_factor(1.25)
    .with_safe_area_insets(insets)
    .with_visible(true);

    let style = config.win32_style_bits(true);
    assert_ne!(style & child_window_style_bits::WS_CHILD, 0);
    assert_ne!(style & child_window_style_bits::WS_CLIPCHILDREN, 0);
    assert_ne!(style & child_window_style_bits::WS_CLIPSIBLINGS, 0);
    assert_ne!(style & child_window_style_bits::WS_VISIBLE, 0);
    assert_eq!(
        config.win32_ex_style_bits(),
        child_window_style_bits::WS_EX_NOPARENTNOTIFY
    );

    let mut host =
        ChildWindowHost::create_with_ops(config, ops.clone()).expect("create child window host");
    assert_eq!(ops.live_handle_count(), 1);
    assert!(host.hwnd().is_some());
    assert!(host.is_visible());

    let expected_safe = ChildWindowRect::new(0, 50, 1850, 970);
    assert_eq!(host.safe_area_rect(), expected_safe);
    assert_eq!(host.clipped_rect(), expected_safe);

    host.set_desired_logical_rect(80.0, 10.0, 2000.0, 1000.0);
    assert_eq!(
        host.desired_rect(),
        logical_rect_to_physical(80.0, 10.0, 2000.0, 1000.0, 1.25)
    );
    assert_eq!(
        host.clipped_rect(),
        ChildWindowRect::new(100, 50, 1750, 970)
    );

    host.on_parent_resized(1280, 720, 1.0);
    assert_eq!(
        host.safe_area_rect(),
        ChildWindowRect::new(0, 40, 1224, 632)
    );
    assert_eq!(
        host.clipped_rect(),
        ChildWindowRect::new(100, 40, 1124, 632)
    );

    host.set_visible(false);
    assert!(!host.is_visible());
    assert!(!host.is_requested_visible());
    let events = ops.snapshot_events();
    assert!(matches!(
        events.last(),
        Some(MockChildWindowEvent::VisibilityChanged { visible: false, .. })
    ));

    host.destroy();
    assert!(host.is_destroyed());
    assert!(host.hwnd().is_none());
    assert!(!host.is_visible());
    assert_eq!(ops.live_handle_count(), 0);

    host.destroy();
    assert_eq!(ops.live_handle_count(), 0);
}

#[test]
fn child_window_host_drop_releases_handle_with_zero_leak() {
    let ops = SharedMockChildWindowOps::new();
    let cfg_a = ChildWindowConfig::new(
        WindowId(1),
        0x1000,
        1280,
        720,
        ChildWindowRect::new(10, 10, 800, 600),
    );
    let cfg_b = ChildWindowConfig::new(
        WindowId(1),
        0x1000,
        1280,
        720,
        ChildWindowRect::new(20, 20, 640, 480),
    )
    .with_visible(false);

    {
        let _host_a = ChildWindowHost::create_with_ops(cfg_a, ops.clone()).expect("host a");
        let _host_b = ChildWindowHost::create_with_ops(cfg_b, ops.clone()).expect("host b");
        assert_eq!(ops.live_handle_count(), 2);
    }

    assert_eq!(ops.live_handle_count(), 0);
    let destroyed_count = ops
        .snapshot_events()
        .iter()
        .filter(|ev| matches!(ev, MockChildWindowEvent::Destroyed { .. }))
        .count();
    assert_eq!(destroyed_count, 2);
}

#[test]
fn focus_and_cjk_ime_yield_state_machine_full_transition_contract() {
    let mut state = ChildFocusYieldState::new();
    let child_a = ChildWindowId(11);
    let child_b = ChildWindowId(22);

    assert_eq!(state.owner(), FocusOwner::Parent);
    assert!(!state.is_yielded_to_child());
    assert_eq!(state.focused_child(), None);
    assert_eq!(
        classify_win32_message_kind(0x0100),
        MainWindowMessageKind::KeyInput
    );
    assert_eq!(
        classify_win32_message_kind(0x0102),
        MainWindowMessageKind::CharInput
    );
    assert_eq!(
        classify_win32_message_kind(0x010F),
        MainWindowMessageKind::Ime
    );
    assert_eq!(
        classify_win32_message_kind(0x0200),
        MainWindowMessageKind::Other
    );
    assert!(!should_yield_parent_message_to_child(false, 0x010F));

    let tr = state.on_child_focus_gained(child_a);
    assert!(tr.changed());
    assert!(!tr.should_restore_parent_focus);
    assert_eq!(state.focused_child(), Some(child_a));
    assert!(should_yield_parent_message_to_child(true, 0x0100));
    assert!(should_yield_parent_message_to_child(true, 0x010D));
    assert!(should_yield_parent_message_to_child(true, 0x010E));
    assert!(should_yield_parent_message_to_child(true, 0x010F));
    assert!(should_yield_parent_message_to_child(true, 0x0281));
    assert!(should_yield_parent_message_to_child(true, 0x0282));
    assert!(should_yield_parent_message_to_child(true, 0x0286));
    assert!(should_yield_parent_message_to_child(true, 0x0288));
    assert!(should_yield_parent_message_to_child(true, 0x0290));
    assert!(should_yield_parent_message_to_child(true, 0x0291));
    assert!(!should_yield_parent_message_to_child(true, 0x0200));
    assert_eq!(
        state.classify_win32_message(0x0200),
        MessageDisposition::HandleInParent
    );

    let unrelated = state.on_child_focus_lost(child_b);
    assert!(!unrelated.changed());
    assert_eq!(state.focused_child(), Some(child_a));

    let back_to_parent = state.on_parent_focus_gained();
    assert!(back_to_parent.changed());
    assert_eq!(state.owner(), FocusOwner::Parent);
    assert_eq!(
        state.classify_win32_message(0x0100),
        MessageDisposition::HandleInParent
    );
    assert_eq!(
        state.classify_win32_message(0x010F),
        MessageDisposition::HandleInParent
    );

    state.on_child_focus_gained(child_b);
    let destroyed = state.on_child_hidden_or_destroyed(child_b);
    assert!(destroyed.changed());
    assert!(destroyed.should_restore_parent_focus);
    assert_eq!(state.owner(), FocusOwner::Parent);
}

#[test]
fn popup_host_registry_airspace_coordination_floats_topmost_and_avoids_occlusion_residue() {
    let ops = SharedMockChildWindowOps::new();
    let owner = WindowId(7);
    let other_owner = WindowId(8);
    let parent_origin = (100, 80);

    let float_cfg = ChildWindowConfig::new(
        owner,
        0x700,
        1280,
        720,
        ChildWindowRect::new(0, 44, 1280, 628),
    )
    .with_safe_area_insets(SafeAreaInsets::physical(44, 0, 48, 0))
    .with_airspace_policy(ChildAirspacePolicy::FloatPopupTopmost);
    let mut float_host =
        ChildWindowHost::create_with_ops(float_cfg, ops.clone()).expect("float child host");

    let mut popups = PopupHostRegistry::new();
    let raw_popup_cfg = PopupWindowConfig {
        topmost: false,
        ..PopupWindowConfig::new(owner, ScreenRect::new(260, 200, 300, 220))
    };
    let action =
        ChildAirspaceCoordinator::sync_popup_with_children(&mut popups, 101, raw_popup_cfg, true)
            .expect("create elevated popup");
    let PopupSyncAction::Create {
        id: 101,
        window_id: popup_win_id,
        config: effective_cfg,
    } = action
    else {
        panic!("expected Create action");
    };
    assert!(effective_cfg.topmost);
    assert_ne!(
        effective_cfg.win32_ex_style_bits() & popup_style_bits::WS_EX_TOPMOST,
        0
    );

    let _ = popups.sync_popup(
        202,
        PopupWindowConfig::new(other_owner, ScreenRect::new(260, 200, 200, 150)),
    );

    let float_snapshot = ActiveChildSnapshot {
        id: float_host.id(),
        parent_window: owner,
        screen_rect: float_host.screen_rect(parent_origin),
        active_or_suspended: float_host.is_requested_visible(),
        policy: float_host.airspace_policy(),
    };
    let plan = ChildAirspaceCoordinator::plan_for_owner(&popups, owner, &[float_snapshot]);
    assert_eq!(plan.elevated_popups.len(), 1);
    assert_eq!(plan.elevated_popups[0].id, 101);
    assert!(
        plan.actions
            .contains(&AirspaceSyncAction::RaisePopupTopmost {
                popup_id: 101,
                window_id: popup_win_id,
            })
    );
    ChildAirspaceCoordinator::apply_to_host(&mut float_host, &plan);
    assert!(float_host.is_visible());
    assert!(!float_host.is_airspace_suppressed());

    let suspend_cfg = ChildWindowConfig::new(
        owner,
        0x700,
        1280,
        720,
        ChildWindowRect::new(0, 44, 1280, 628),
    )
    .with_safe_area_insets(SafeAreaInsets::physical(44, 0, 48, 0))
    .with_airspace_policy(ChildAirspacePolicy::SuspendChildOnOverlap);
    let mut suspend_host =
        ChildWindowHost::create_with_ops(suspend_cfg, ops.clone()).expect("suspend child host");

    let suspend_snapshot = ActiveChildSnapshot {
        id: suspend_host.id(),
        parent_window: owner,
        screen_rect: suspend_host.screen_rect(parent_origin),
        active_or_suspended: suspend_host.is_requested_visible(),
        policy: suspend_host.airspace_policy(),
    };
    let overlap_plan =
        ChildAirspaceCoordinator::plan_for_owner(&popups, owner, &[suspend_snapshot]);
    assert!(
        overlap_plan
            .actions
            .contains(&AirspaceSyncAction::SuspendChild {
                child_id: suspend_host.id(),
            })
    );
    ChildAirspaceCoordinator::apply_to_host(&mut suspend_host, &overlap_plan);
    assert!(suspend_host.is_airspace_suppressed());
    assert!(!suspend_host.is_visible());

    let _ = popups.close_popup(101);
    let clear_plan = ChildAirspaceCoordinator::plan_for_owner(&popups, owner, &[suspend_snapshot]);
    assert!(clear_plan.elevated_popups.is_empty());
    assert!(
        clear_plan
            .actions
            .contains(&AirspaceSyncAction::ResumeChild {
                child_id: suspend_host.id(),
            })
    );
    ChildAirspaceCoordinator::apply_to_host(&mut suspend_host, &clear_plan);
    assert!(!suspend_host.is_airspace_suppressed());
    assert!(suspend_host.is_visible());

    let disjoint = clip_rect_to_safe_area(
        ChildWindowRect::new(0, 0, 100, 30),
        ChildWindowRect::new(0, 44, 1280, 628),
    );
    assert!(disjoint.is_empty());
}
