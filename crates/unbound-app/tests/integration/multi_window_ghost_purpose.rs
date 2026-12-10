//! 多窗口 `GhostPurpose`、`WindowLaunchToken` 与帧尾延迟销毁公开契约集成测试。

use unbound_app::{
    AppContext, AppEvent, Application, DirtyFlags, EventOutcome, GhostPurpose,
    MultiWindowCoordinator, ViewBuilder, WindowAcquireStrategy, WindowLaunchToken,
};
use unbound_platform::backend::PlatformApp;
use unbound_platform::{
    FloatingWindowCapabilities, ScreenRect, WindowConfig, WindowId, WindowRole,
};

struct NoopApp;

impl Application for NoopApp {
    type State = ();

    fn init(&mut self, _: &mut AppContext) {}

    fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
}

#[test]
fn close_pending_drag_proxy_preserves_custom_ghost_with_same_title() {
    let primary_cfg = WindowConfig::default().with_title("Primary");
    let mut coord =
        MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| NoopApp)
            .with_window_acquire_strategy(WindowAcquireStrategy::OnDemand);
    coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
    let main_id = WindowId(1);
    coord.register_headless_window(main_id, primary_cfg);

    // 即使业务自定义幽灵窗与拖拽代理窗标题完全相同，关闭拖拽代理也不得误删自定义幽灵窗。
    coord.sync_drag_proxy_ghost_state_with_purpose(
        main_id,
        "Shared Title",
        ScreenRect::new(80, 90, 220, 48),
        true,
        GhostPurpose::DragProxy,
    );
    let custom_token = WindowLaunchToken::next();
    coord.queue_window(
        WindowConfig::default()
            .ghost()
            .with_title("Shared Title")
            .with_ghost_purpose(GhostPurpose::Custom(12))
            .with_launch_token(custom_token),
    );

    coord.close_drag_proxy_ghost_window();
    assert!(coord.drag_proxy_ghost().is_none());

    let remaining = coord
        .take_pending_window_by_token(custom_token)
        .expect("custom ghost request must remain intact after closing drag proxy");
    assert_eq!(remaining.role, WindowRole::Ghost);
    assert_eq!(remaining.ghost_purpose, Some(GhostPurpose::Custom(12)));
    assert_eq!(remaining.launch_token, Some(custom_token));
}

#[test]
fn platform_take_window_close_requests_drains_deferred_closes_at_frame_end() {
    let primary_cfg = WindowConfig::default().with_title("Primary");
    let mut coord =
        MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| NoopApp);
    let main_id = WindowId(10);
    let empty_aux_id = WindowId(20);
    coord.register_headless_window(main_id, primary_cfg);
    coord.register_headless_window(
        empty_aux_id,
        WindowConfig::default().with_title("Secondary"),
    );

    assert!(coord.schedule_deferred_window_close(empty_aux_id));
    assert!(coord.registry().get(empty_aux_id).is_some());

    // 平台事件循环帧尾拉取关窗请求时自动排空延迟销毁队列。
    let platform_closes = PlatformApp::take_window_close_requests(&mut coord);
    assert_eq!(platform_closes, vec![empty_aux_id]);
    assert!(coord.registry().get(empty_aux_id).is_none());
    assert!(coord.registry().get(main_id).is_some());
    assert!(!coord.has_deferred_window_closes());
}

#[test]
fn persistent_pooled_drag_proxy_hides_on_close_reuses_id_and_suppresses_local_overlay() {
    use unbound_app::{
        DragCompositeLayout, DragCompositeLayoutConfig, DragFeedbackHudSpec,
        DragProxyCompositePayload,
    };
    use unbound_math::{Rect, Vec2};

    let primary_cfg = WindowConfig::default().with_title("Primary");
    let mut coord =
        MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| NoopApp)
            .with_window_acquire_strategy(WindowAcquireStrategy::OnDemand);
    coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
    let main_id = WindowId(1);
    coord.register_headless_window(main_id, primary_cfg);

    // Before drag proxy is active, local drag overlay is allowed.
    assert!(coord.should_draw_local_drag_overlay());

    // First drag spawns a DragProxy ghost window and binds it.
    coord.sync_drag_proxy_ghost_state_with_purpose(
        main_id,
        "Drag Item",
        ScreenRect::new(120, 140, 220, 64),
        true,
        GhostPurpose::DragProxy,
    );
    let pending = coord
        .take_window_request()
        .expect("initial drag proxy must be queued");
    let proxy_id = WindowId(99);
    coord.register_headless_window(proxy_id, pending);
    assert!(
        coord
            .drag_proxy_ghost()
            .is_some_and(|g| g.window_id == Some(proxy_id))
    );
    assert!(!coord.should_draw_local_drag_overlay());

    // Closing the drag proxy pools & hides it (`SW_HIDE`) instead of destroying it.
    coord.close_drag_proxy_ghost_window();
    assert!(coord.drag_proxy_ghost().is_none());
    assert!(coord.should_draw_local_drag_overlay());
    assert_eq!(coord.pooled_drag_proxy_window_id(), Some(proxy_id));
    assert!(!coord.registry().get(proxy_id).unwrap().config.visible);
    assert!(coord.take_window_request().is_none());

    // Second drag reuses the pooled `WindowId(99)` without queueing a new window creation!
    coord.set_active_drag_composite(Some(DragProxyCompositePayload {
        snapshot: None,
        hud_spec: DragFeedbackHudSpec::tab_drag("Copy to Desktop"),
        preview_size: Vec2::new(180.0, 96.0),
        total_count: 3,
        corner_radius: 8.0,
        opacity: 0.9,
    }));
    coord.sync_drag_proxy_ghost_state_with_purpose(
        main_id,
        "Drag Item 2",
        ScreenRect::new(300, 260, 240, 80),
        true,
        GhostPurpose::DragProxy,
    );
    assert!(coord.take_window_request().is_none());
    assert_eq!(
        coord.drag_proxy_ghost().and_then(|g| g.window_id),
        Some(proxy_id)
    );
    assert!(!coord.should_draw_local_drag_overlay());

    let layout = DragCompositeLayout::solve(
        Vec2::new(400.0, 300.0),
        Rect::new(0.0, 0.0, 1920.0, 1080.0),
        Vec2::new(180.0, 96.0),
        3,
        &coord.active_drag_composite().unwrap().hud_spec,
        &DragCompositeLayoutConfig::default(),
        10,
    );
    assert!(!layout.preview_rect.intersects(&layout.hud_rect));
    assert!(layout.count_badge.is_some());
}
