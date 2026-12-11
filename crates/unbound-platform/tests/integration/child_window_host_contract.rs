//! 安全区子窗口宿主、主窗焦点与中文 IME 让渡及 `PopupHostRegistry` Airspace 避让集成契约测试。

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
    // 顶部融合标题栏 40lp、右侧触发区 56lp、底部导航栏 48lp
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

    // 验证 Win32 子窗口基础与扩展样式位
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

    // 1.25x DPI: top = 50px, right = 70px, bottom = 60px -> width = 1850, height = 970
    let expected_safe = ChildWindowRect::new(0, 50, 1850, 970);
    assert_eq!(host.safe_area_rect(), expected_safe);
    assert_eq!(host.clipped_rect(), expected_safe);

    // 更新为逻辑像素矩形（故意超出顶部标题栏与右下边界）-> 严格裁剪至安全区
    host.set_desired_logical_rect(80.0, 10.0, 2000.0, 1000.0);
    assert_eq!(
        host.desired_rect(),
        logical_rect_to_physical(80.0, 10.0, 2000.0, 1000.0, 1.25)
    );
    assert_eq!(
        host.clipped_rect(),
        ChildWindowRect::new(100, 50, 1750, 970)
    );

    // 父窗口缩放到 1280x720 @ 1.0x DPI -> 安全区重算并自动联动裁剪
    host.on_parent_resized(1280, 720, 1.0);
    assert_eq!(
        host.safe_area_rect(),
        ChildWindowRect::new(0, 40, 1224, 632)
    );
    assert_eq!(
        host.clipped_rect(),
        ChildWindowRect::new(100, 40, 1124, 632)
    );

    // 即时显隐切换：`visible = false` 立即下发隐藏事件
    host.set_visible(false);
    assert!(!host.is_visible());
    assert!(!host.is_requested_visible());
    let events = ops.snapshot_events();
    assert!(matches!(
        events.last(),
        Some(MockChildWindowEvent::VisibilityChanged { visible: false, .. })
    ));

    // 显式销毁幂等且零句柄泄漏
    host.destroy();
    assert!(host.is_destroyed());
    assert!(host.hwnd().is_none());
    assert!(!host.is_visible());
    assert_eq!(ops.live_handle_count(), 0);

    // 重复销毁无副作用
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

    // 1. 主窗口初始持焦：键盘与中文 IME 均由主窗口处理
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

    // 2. 子窗口 A 持焦：主窗口必须让渡全部键盘、字符与 WM_IME_* 消息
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
    // 非键盘/IME 消息（例如 WM_MOUSEMOVE = 0x0200）不受让渡影响
    assert!(!should_yield_parent_message_to_child(true, 0x0200));
    assert_eq!(
        state.classify_win32_message(0x0200),
        MessageDisposition::HandleInParent
    );

    // 3. 另一子窗口 B 失焦通知不应错误撤销子窗口 A 的持焦状态
    let unrelated = state.on_child_focus_lost(child_b);
    assert!(!unrelated.changed());
    assert_eq!(state.focused_child(), Some(child_a));

    // 4. 切回主窗口画布 -> 立即恢复主窗口快捷键与 IME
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

    // 5. 子窗口 B 持焦后被隐藏/销毁 -> 撤销让渡并指示归还父窗口原生焦点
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

    // 1. FloatPopupTopmost 默认策略：弹出窗强制置顶浮于子窗口之上，子窗口保持可见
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
    // 即使调用方传入 topmost = false，只要归属宿主存在活跃子窗口，协同层必须强制提升为 topmost = true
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

    // 注册另一宿主的弹出窗，确认协同计划严格按 owner 隔离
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

    // 2. SuspendChildOnOverlap 策略：弹出窗与子窗口安全区重叠时临时挂起，关闭后无残留恢复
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

    // 关闭重叠弹出窗后，再次协同应产出 ResumeChild 并完整恢复显示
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

    // 验证边界裁剪函数在完全不相交时返回空矩形
    let disjoint = clip_rect_to_safe_area(
        ChildWindowRect::new(0, 0, 100, 30),
        ChildWindowRect::new(0, 44, 1280, 628),
    );
    assert!(disjoint.is_empty());
}
