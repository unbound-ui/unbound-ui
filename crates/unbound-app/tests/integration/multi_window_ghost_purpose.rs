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
