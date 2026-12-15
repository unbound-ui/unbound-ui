//! 托管系统托盘与零窗后台常驻 L2 无头集成测试：
//! 验证 `MockTrayBackend` + `CountingWaker` 注入、声明式菜单提交、事件唤醒与
//! `AppEvent::Tray` 派发、主题同步、心跳上报、`WindowClosePolicy`（`HideToTray` /
//! `Custom` / `ExitOnLastWindow`）零窗 0 FPS 休眠与唤醒恢复、无托盘防僵尸退出、
//! 以及主线程停滞下的零锁急救回调全链路。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use unbound_app::prelude::{
    AppContext, AppEvent, AppRuntime, AppWaker, Application, CloseAction, ContextKey,
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, DirtyFlags, EventOutcome, MockTrayBackend,
    MultiWindowCoordinator, RenderThrottleState, ScreenRect, ThemeKind, TrayActivationPolicy,
    TrayConfig, TrayCustomMenuPresentResult, TrayEvent, TrayIconSource, TrayId, TrayMenuAnchor,
    TrayMenuClaimState, TrayMenuDispatchKind, TrayMenuId, TrayMenuModel, TrayMenuNode,
    TrayMenuPresentationOutcome, TrayNotificationSeverity, TrayStatus, TrayThemeMode, Vec2,
    ViewBuilder, WindowClosePolicy, WindowConfig, WindowId, WindowedRunner,
    compute_tray_menu_popup_rect, decide_window_close, should_exit_windowless,
};
use unbound_platform::{Extent, PlatformState, PresentWaitPolicy};

#[derive(Debug)]
struct CountingWaker(Arc<AtomicUsize>);

impl AppWaker for CountingWaker {
    fn wake(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct TrayTestState {
    tray_id: Option<TrayId>,
    received_events: Vec<TrayEvent>,
    auto_sync_enabled: bool,
}

struct TrayTestApp;

impl Application for TrayTestApp {
    type State = TrayTestState;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        let initial_menu = TrayMenuModel::new(vec![
            TrayMenuNode::action(1, "Show Window").with_shortcut_hint("Ctrl+Shift+S"),
            TrayMenuNode::check_item(2, "Auto Sync", true),
            TrayMenuNode::separator(),
            TrayMenuNode::action(99, "Quit"),
        ]);
        let rescue_menu = TrayMenuModel::new(vec![TrayMenuNode::action(900, "Force Quit")]);
        let config = TrayConfig::new("Unbound Headless Tray")
            .with_icon(TrayIconSource::app_default())
            .with_status(TrayStatus::Active)
            .with_activation_policy(TrayActivationPolicy::LeftActivateRightMenu)
            .with_menu(initial_menu)
            .with_rescue_menu(rescue_menu);
        let tray_id = ctx.mount_tray(config).ok();
        TrayTestState {
            tray_id,
            received_events: Vec::new(),
            auto_sync_enabled: true,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Tray(tray_event) => {
                state.received_events.push(tray_event);
                if let TrayEvent::MenuCommand { id, menu_id } = tray_event {
                    if menu_id == TrayMenuId(2) {
                        state.auto_sync_enabled = !state.auto_sync_enabled;
                        let updated_menu = TrayMenuModel::new(vec![
                            TrayMenuNode::action(1, "Show Window")
                                .with_shortcut_hint("Ctrl+Shift+S"),
                            TrayMenuNode::check_item(2, "Auto Sync", state.auto_sync_enabled),
                            TrayMenuNode::separator(),
                            TrayMenuNode::action(99, "Quit"),
                        ]);
                        let _ = ctx.tray_set_menu(id, updated_menu);
                    }
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CustomCloseMode {
    Cancel,
    HideToTray,
    ExplicitExit,
}

struct ResidencyTestState {
    tray_id: Option<TrayId>,
    close_requests: usize,
    received_tray_events: Vec<TrayEvent>,
    custom_mode: CustomCloseMode,
}

struct ResidencyTestApp {
    policy: WindowClosePolicy,
    mount_in_init: bool,
    custom_mode: CustomCloseMode,
}

impl ResidencyTestApp {
    fn new(policy: WindowClosePolicy, mount_in_init: bool, custom_mode: CustomCloseMode) -> Self {
        Self {
            policy,
            mount_in_init,
            custom_mode,
        }
    }
}

impl Application for ResidencyTestApp {
    type State = ResidencyTestState;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.set_window_close_policy(self.policy);
        let tray_id = if self.mount_in_init {
            let menu = TrayMenuModel::new(vec![
                TrayMenuNode::action(1, "Show Window"),
                TrayMenuNode::action(99, "Quit"),
            ]);
            let rescue_menu = TrayMenuModel::new(vec![TrayMenuNode::action(900, "Force Quit")]);
            let config = TrayConfig::new("Unbound Residency Tray")
                .with_icon(TrayIconSource::app_default())
                .with_status(TrayStatus::Active)
                .with_menu(menu)
                .with_rescue_menu(rescue_menu);
            ctx.mount_tray(config).ok()
        } else {
            None
        };
        ResidencyTestState {
            tray_id,
            close_requests: 0,
            received_tray_events: Vec::new(),
            custom_mode: self.custom_mode,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::CloseRequested => {
                state.close_requests += 1;
                match state.custom_mode {
                    CustomCloseMode::Cancel => {}
                    CustomCloseMode::HideToTray => {
                        ctx.set_window_visible(false);
                    }
                    CustomCloseMode::ExplicitExit => {
                        ctx.close_window(ctx.window_id());
                    }
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Tray(tray_event) => {
                state.received_tray_events.push(tray_event);
                if let TrayEvent::MenuCommand { menu_id, .. } = tray_event {
                    if menu_id == TrayMenuId(1) {
                        ctx.set_window_visible(true);
                        ctx.activate_window_foreground();
                    } else if menu_id == TrayMenuId(99) {
                        ctx.close_window(ctx.window_id());
                    }
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Custom { id: 10, .. } => {
                state.custom_mode = CustomCloseMode::Cancel;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Custom { id: 11, .. } => {
                state.custom_mode = CustomCloseMode::HideToTray;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::Custom { id: 12, .. } => {
                state.custom_mode = CustomCloseMode::ExplicitExit;
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

#[test]
fn managed_tray_end_to_end_waker_events_theme_and_raii_drop() {
    let backend = MockTrayBackend::new();
    let wakes = Arc::new(AtomicUsize::new(0));

    let mut runtime = AppRuntime::with_tray_backend(
        TrayTestApp,
        Vec2::new(640.0, 480.0),
        Arc::new(backend.clone()),
    );
    runtime.set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));

    let tray_id = runtime.state().tray_id.expect("tray mounted in init");
    assert!(runtime.has_live_tray());
    assert_eq!(backend.live_ids(), vec![tray_id]);

    let initial_snap = backend.snapshot(tray_id).expect("initial snapshot");
    assert_eq!(initial_snap.tooltip, "Unbound Headless Tray");
    assert_eq!(initial_snap.menu_revision, 1);

    // 注册同步急救回调：命中时在后台直接执行，不唤醒主循环也不产生 AppEvent::Tray。
    let rescue_hits = Arc::new(AtomicUsize::new(0));
    let rescue_hits_clone = Arc::clone(&rescue_hits);
    assert!(
        runtime
            .context()
            .tray_register_rescue_callback(tray_id, TrayMenuId(900), move || {
                rescue_hits_clone.fetch_add(1, Ordering::SeqCst);
            })
    );
    assert!(backend.simulate_menu_command(tray_id, TrayMenuId(900)));
    assert_eq!(rescue_hits.load(Ordering::SeqCst), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);

    // 模拟左键激活与勾选菜单项点击：触发 waker 唤醒并通过 drain_tray_events 派发 AppEvent::Tray。
    let activated = backend.simulate_activate(tray_id);
    assert_eq!(activated, Some(TrayEvent::Activated { id: tray_id }));
    assert!(!backend.simulate_menu_command(tray_id, TrayMenuId(2)));
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    assert_eq!(backend.wake_count(), 2);

    let dirty = runtime.drain_tray_events();
    assert_ne!(dirty, DirtyFlags::NONE);
    assert_eq!(
        runtime.state().received_events,
        vec![
            TrayEvent::Activated { id: tray_id },
            TrayEvent::MenuCommand {
                id: tray_id,
                menu_id: TrayMenuId(2),
            },
        ]
    );
    assert!(!runtime.state().auto_sync_enabled);
    let after_menu_snap = backend.snapshot(tray_id).expect("after menu update");
    assert_eq!(after_menu_snap.menu_revision, 2);

    // 主题切换自动同步至存活托盘实例。
    let _ = runtime.set_theme(ThemeKind::Light);
    assert_eq!(
        backend.snapshot(tray_id).expect("light snap").theme,
        TrayThemeMode::Light
    );
    let _ = runtime.set_theme(ThemeKind::Dark);
    assert_eq!(
        backend.snapshot(tray_id).expect("dark snap").theme,
        TrayThemeMode::Dark
    );

    // 帧推进自动上报心跳并支持发送托盘通知。
    let _ = runtime.frame(0.016);
    assert!(backend.snapshot(tray_id).expect("hb snap").heartbeat_count >= 1);
    assert!(runtime.context().tray_show_notification(
        tray_id,
        "Sync Ready",
        "All items synced",
        TrayNotificationSeverity::Info,
    ));
    assert_eq!(backend.notifications().len(), 1);

    // 面板重启重挂事件同样经由 waker 唤醒并派发。
    assert_eq!(backend.simulate_reattach_all(), vec![tray_id]);
    assert_eq!(wakes.load(Ordering::SeqCst), 3);
    let _ = runtime.drain_tray_events();
    assert_eq!(
        runtime.state().received_events.last(),
        Some(&TrayEvent::Reattached { id: tray_id })
    );

    // 运行时销毁时通过 RAII Drop 自动注销全部存活托盘实例。
    drop(runtime);
    assert!(backend.live_ids().is_empty());
    assert!(backend.snapshot(tray_id).is_none());
}

#[test]
fn set_tray_backend_preserves_waker_and_unmount_cleans_up_instance() {
    let backend = MockTrayBackend::new();
    let wakes = Arc::new(AtomicUsize::new(0));

    let mut runtime = AppRuntime::new(TrayTestApp, Vec2::new(320.0, 240.0));
    runtime.set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));
    runtime.set_tray_backend(Arc::new(backend.clone()));

    let tray_id = runtime
        .context_mut()
        .mount_tray(TrayConfig::new("Swapped Backend"))
        .expect("mounted on swapped backend");
    assert!(runtime.has_live_tray());
    assert_eq!(backend.live_ids(), vec![tray_id]);

    backend.inject_event(TrayEvent::SecondaryActivated { id: tray_id });
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let _ = runtime.drain_tray_events();
    assert_eq!(
        runtime.state().received_events,
        vec![TrayEvent::SecondaryActivated { id: tray_id }]
    );

    assert!(runtime.context_mut().unmount_tray(tray_id));
    assert!(!runtime.has_live_tray());
    assert!(backend.live_ids().is_empty());
}

#[test]
fn hide_to_tray_enters_zero_fps_sleep_and_wakes_on_tray_activate() {
    let backend = MockTrayBackend::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let config = WindowConfig::default().with_title("HideToTray Runner");

    let mut runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::HideToTray, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(backend.clone()),
    );
    runner
        .runtime_mut()
        .set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));
    let mut state = PlatformState::new(
        &config,
        Extent::new(800, 600),
        PresentWaitPolicy::from_extensions(&[]),
    );

    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("tray mounted in init");
    assert_eq!(
        runner.runtime().window_close_policy(),
        WindowClosePolicy::HideToTray
    );
    assert!(runner.residency().is_visible());
    assert!(!state.pacer.is_suspended());
    assert!(!runner.should_skip_frame_for_throttle(&state));

    // 点击关闭按钮：存在存活托盘时自动隐藏进入 0 FPS 休眠，不退出进程。
    assert!(!runner.handle_close_requested_headless(&mut state));
    assert!(!runner.residency().is_visible());
    assert!(runner.residency().is_hidden_to_tray());
    assert!(state.pacer.is_suspended());
    assert_eq!(
        state.pacer.throttle_state(Instant::now()),
        RenderThrottleState::Suspended
    );
    assert!(runner.should_skip_frame_for_throttle(&state));

    // 注入托盘 Activated 事件：先触发 waker 唤醒休眠事件循环，再恢复可见并解除 0 FPS 休眠。
    assert_eq!(
        backend.simulate_activate(tray_id),
        Some(TrayEvent::Activated { id: tray_id })
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(!runner.step_tray_residency_headless(&mut state));
    assert!(runner.residency().is_visible());
    assert!(!runner.residency().is_hidden_to_tray());
    assert!(!state.pacer.is_suspended());
    assert!(!runner.should_skip_frame_for_throttle(&state));
    assert_eq!(
        runner.runtime().state().received_tray_events,
        vec![TrayEvent::Activated { id: tray_id }]
    );

    // 若无任何存活托盘，`HideToTray` 关闭请求应直接安全退出，避免僵尸进程。
    assert!(runner.runtime_mut().context_mut().unmount_tray(tray_id));
    assert!(!runner.runtime().has_live_tray());
    assert!(runner.handle_close_requested_headless(&mut state));
}

#[test]
fn custom_close_policy_dispatches_to_app_for_cancel_hide_or_exit() {
    let backend = MockTrayBackend::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let config = WindowConfig::default().with_title("Custom Close Runner");

    let mut runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::Custom, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(backend.clone()),
    );
    runner
        .runtime_mut()
        .set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));
    let mut state = PlatformState::new(
        &config,
        Extent::new(800, 600),
        PresentWaitPolicy::from_extensions(&[]),
    );
    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("tray mounted in init");

    // 1. 取消关闭：派发 AppEvent::CloseRequested，宿主保持窗口可见且不休眠。
    assert!(!runner.handle_close_requested_headless(&mut state));
    assert_eq!(runner.runtime().state().close_requests, 1);
    assert!(runner.residency().is_visible());
    assert!(!state.pacer.is_suspended());

    // 2. 宿主决定隐藏到托盘：下发 SetVisible(false) 进入 0 FPS 休眠。
    let _ = runner.runtime_mut().dispatch(AppEvent::Custom {
        id: 11,
        payload: String::new(),
    });
    assert!(!runner.handle_close_requested_headless(&mut state));
    assert_eq!(runner.runtime().state().close_requests, 2);
    assert!(!runner.residency().is_visible());
    assert!(state.pacer.is_suspended());

    // 宿主通过托盘菜单项 "Show Window"（id = 1）显式恢复显示。
    assert!(!backend.simulate_menu_command(tray_id, TrayMenuId(1)));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(!runner.step_tray_residency_headless(&mut state));
    assert!(runner.residency().is_visible());
    assert!(!state.pacer.is_suspended());

    // 3. 宿主决定显式退出：下发 CloseWindow 命令后运行器返回退出。
    let _ = runner.runtime_mut().dispatch(AppEvent::Custom {
        id: 12,
        payload: String::new(),
    });
    assert!(runner.handle_close_requested_headless(&mut state));
    assert_eq!(runner.runtime().state().close_requests, 3);
}

#[test]
fn windowless_exits_cleanly_when_all_trays_unmounted_single_and_multi_window() {
    // 校验纯逻辑决策函数与僵尸防线契约。
    assert_eq!(
        decide_window_close(WindowClosePolicy::ExitOnLastWindow, 1, true),
        CloseAction::DispatchToApp
    );
    assert_eq!(
        decide_window_close(WindowClosePolicy::HideToTray, 2, true),
        CloseAction::DispatchToApp
    );
    assert_eq!(
        decide_window_close(WindowClosePolicy::HideToTray, 1, true),
        CloseAction::HideToTray
    );
    assert_eq!(
        decide_window_close(WindowClosePolicy::HideToTray, 1, false),
        CloseAction::Exit
    );
    assert!(should_exit_windowless(0, false));
    assert!(!should_exit_windowless(0, true));
    assert!(!should_exit_windowless(1, false));

    // 单窗场景：隐藏到托盘期间存活，销毁最后一个托盘后干净退出。
    let single_backend = MockTrayBackend::new();
    let config = WindowConfig::default().with_title("Single Zombie Guard");
    let mut runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::HideToTray, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(single_backend),
    );
    let mut state = PlatformState::new(
        &config,
        Extent::new(640, 480),
        PresentWaitPolicy::from_extensions(&[]),
    );
    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("single tray mounted");

    assert!(!runner.handle_close_requested_headless(&mut state));
    assert!(!runner.residency().is_visible());
    assert!(state.pacer.is_suspended());
    assert!(!runner.step_tray_residency_headless(&mut state));

    assert!(runner.runtime_mut().context_mut().unmount_tray(tray_id));
    assert!(runner.step_tray_residency_headless(&mut state));

    // 多窗场景：关闭最后一个可见主窗隐藏休眠；托盘唤醒恢复；再次隐藏后销毁全部托盘干净退出。
    let multi_backend = MockTrayBackend::new();
    let main_cfg = WindowConfig::default().with_title("Multi Main");
    let aux_cfg = WindowConfig::default().with_title("Multi Aux");
    let mut coord =
        MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
            ResidencyTestApp::new(
                WindowClosePolicy::HideToTray,
                false,
                CustomCloseMode::ExplicitExit,
            )
        });
    let main_id = WindowId(1);
    let aux_id = WindowId(2);
    coord.register_headless_window(main_id, main_cfg);
    coord.register_headless_window(aux_id, aux_cfg);

    let main_tray_id = {
        let main_ctx = coord.registry_mut().get_mut(main_id).expect("main window");
        main_ctx
            .runtime
            .set_tray_backend(Arc::new(multi_backend.clone()));
        main_ctx
            .runtime
            .context_mut()
            .mount_tray(TrayConfig::new("Multi Residency Tray"))
            .expect("mount multi tray")
    };
    assert_eq!(coord.visible_window_count(), 2);
    assert!(coord.has_live_tray());

    // 仍有 2 个可见窗口时，关闭辅助窗走应用派发路径正常关闭。
    assert!(coord.dispatch_close_requested(aux_id));
    assert_eq!(coord.visible_window_count(), 1);

    // 关闭最后一个可见窗口时进入 HideToTray 零窗休眠。
    assert!(!coord.dispatch_close_requested(main_id));
    assert_eq!(coord.visible_window_count(), 0);
    assert!(
        coord
            .registry()
            .get(main_id)
            .expect("main alive")
            .pacer
            .is_suspended()
    );
    assert!(!coord.step_tray_residency_headless(main_id));

    // 托盘 Activated 唤醒恢复主窗。
    assert_eq!(
        multi_backend.simulate_activate(main_tray_id),
        Some(TrayEvent::Activated { id: main_tray_id })
    );
    assert!(!coord.step_tray_residency_headless(main_id));
    assert_eq!(coord.visible_window_count(), 1);
    assert!(
        !coord
            .registry()
            .get(main_id)
            .expect("main restored")
            .pacer
            .is_suspended()
    );

    // 再次隐藏后卸载最后一个托盘：协调器判定零窗无托盘，干净退出。
    assert!(!coord.dispatch_close_requested(main_id));
    assert_eq!(coord.visible_window_count(), 0);
    assert!(
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main hidden")
            .runtime
            .context_mut()
            .unmount_tray(main_tray_id)
    );
    assert!(!coord.has_live_tray());
    assert!(coord.step_tray_residency_headless(main_id));
}

#[test]
fn stalled_main_thread_triggers_lock_free_rescue_callback_without_main_loop() {
    let backend = MockTrayBackend::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let mut runtime = AppRuntime::with_tray_backend(
        TrayTestApp,
        Vec2::new(640.0, 480.0),
        Arc::new(backend.clone()),
    );
    runtime.set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));

    let tray_id = runtime.state().tray_id.expect("tray mounted in init");
    let rescue_hits = Arc::new(AtomicUsize::new(0));
    let rescue_hits_clone = Arc::clone(&rescue_hits);
    assert!(
        runtime
            .context()
            .tray_register_rescue_callback(tray_id, TrayMenuId(900), move || {
                rescue_hits_clone.fetch_add(1, Ordering::SeqCst);
            })
    );

    // 模拟主线程心跳停滞：完全不调用 `drain_tray_events` 或 `frame`，验证急救回调可零阻塞直达。
    assert!(
        runtime
            .context()
            .tray_set_heartbeat_stalled_override(tray_id, Some(true))
    );
    assert!(runtime.context().tray_is_heartbeat_stalled(tray_id));

    assert!(backend.simulate_menu_command(tray_id, TrayMenuId(900)));
    assert_eq!(rescue_hits.load(Ordering::SeqCst), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert!(runtime.state().received_events.is_empty());
}

#[test]
fn custom_tray_menu_claim_keyboard_and_pointer_submenu_dispatch() {
    let backend = MockTrayBackend::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let config = WindowConfig::default().with_title("Custom Tray Menu Runner");

    let mut runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::HideToTray, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(backend.clone()),
    );
    runner
        .runtime_mut()
        .set_waker(Arc::new(CountingWaker(Arc::clone(&wakes))));

    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("tray mounted in init");

    // 提交包含子菜单、勾选、单选与分隔线的声明式菜单树。
    let rich_menu = TrayMenuModel::new(vec![
        TrayMenuNode::action(1, "Show Window").with_shortcut_hint("Ctrl+Shift+S"),
        TrayMenuNode::check_item(2, "Auto Sync", true),
        TrayMenuNode::separator(),
        TrayMenuNode::submenu(
            10,
            "Theme",
            vec![
                TrayMenuNode::radio_item(11, "Light", "theme", false),
                TrayMenuNode::radio_item(12, "Dark", "theme", true),
            ],
        ),
        TrayMenuNode::action(99, "Quit"),
    ]);
    assert!(
        runner
            .runtime()
            .context()
            .tray_set_menu(tray_id, rich_menu)
            .is_some()
    );

    // 1. 正常右键触发自定义菜单请求 -> 认领成功 -> 打开自绘菜单 -> 键盘导航进入子菜单并回车派发命令 12。
    let anchor = TrayMenuAnchor::new((1820, 1020))
        .with_icon_rect(ScreenRect::new(1800, 1044, 32, 32))
        .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
        .with_scale_factor(1.0);
    assert_eq!(
        backend.simulate_context_menu(tray_id, anchor),
        Some(TrayMenuDispatchKind::RequestCustom)
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    let results = runner.step_custom_tray_menu_headless(true);
    assert_eq!(results.len(), 1);
    assert!(matches!(
        results[0],
        TrayCustomMenuPresentResult::PresentedCustom { .. }
    ));
    assert!(runner.tray_menu_host().is_open());
    assert_eq!(
        runner.runtime().last_presentation_outcome(),
        Some(TrayMenuPresentationOutcome::Custom)
    );
    let snap = backend.snapshot(tray_id).expect("claimed snap");
    assert_eq!(snap.custom_claimed_count, 1);
    assert!(matches!(
        snap.claim_state,
        TrayMenuClaimState::ClaimedByCustom(_)
    ));

    // Down(0: Show) -> Down(1: Auto Sync) -> Down(3: Theme, 自动跳过分隔线 2) -> Right(进入子菜单 0: Light) -> Down(1: Dark) -> Enter。
    assert_eq!(runner.handle_tray_menu_key_headless(ContextKey::Down), None);
    assert_eq!(runner.handle_tray_menu_key_headless(ContextKey::Down), None);
    assert_eq!(runner.handle_tray_menu_key_headless(ContextKey::Down), None);
    assert_eq!(
        runner.handle_tray_menu_key_headless(ContextKey::Right),
        None
    );
    assert_eq!(runner.handle_tray_menu_key_headless(ContextKey::Down), None);
    assert_eq!(
        runner.handle_tray_menu_key_headless(ContextKey::Enter),
        Some(TrayMenuId(12))
    );
    assert!(!runner.tray_menu_host().is_open());

    let _ = runner.runtime_mut().drain_tray_events();
    assert_eq!(
        runner.runtime().state().received_tray_events.last(),
        Some(&TrayEvent::MenuCommand {
            id: tray_id,
            menu_id: TrayMenuId(12),
        })
    );

    // 2. 再次右键 -> 鼠标悬停并左键点击顶层命令项 "Show Window"（索引 0）。
    assert_eq!(
        backend.simulate_context_menu(tray_id, anchor),
        Some(TrayMenuDispatchKind::RequestCustom)
    );
    let results2 = runner.step_custom_tray_menu_headless(true);
    assert!(matches!(
        results2.as_slice(),
        [TrayCustomMenuPresentResult::PresentedCustom { .. }]
    ));
    let first_item_center = runner
        .tray_menu_host()
        .active_desc()
        .expect("active desc")
        .item_rect(0)
        .center();
    assert!(
        runner
            .tray_menu_host_mut()
            .handle_pointer_move(first_item_center)
    );
    let clicked = runner.handle_tray_menu_click_headless(first_item_center);
    assert_eq!(clicked, Some(TrayMenuId(1)));
    assert!(!runner.tray_menu_host().is_open());

    let _ = runner.runtime_mut().drain_tray_events();
    assert_eq!(
        runner.runtime().state().received_tray_events.last(),
        Some(&TrayEvent::MenuCommand {
            id: tray_id,
            menu_id: TrayMenuId(1),
        })
    );
}

#[test]
fn custom_tray_menu_timeout_fallback_silently_aborts_late_claim() {
    let backend = MockTrayBackend::new();
    let config = WindowConfig::default().with_title("Timeout Fallback Runner");
    let mut runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::HideToTray, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(backend.clone()),
    );
    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("tray mounted in init");

    assert_eq!(
        backend.simulate_context_menu(tray_id, TrayMenuAnchor::new((300, 300))),
        Some(TrayMenuDispatchKind::RequestCustom)
    );

    // 虚拟时钟推进超过 200ms 认领超时阈值 -> 后端自动切回原生常规菜单。
    let expired = backend.advance_claim_clock_ms(DEFAULT_CUSTOM_MENU_TIMEOUT_MS + 10);
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].0, tray_id);

    // 主线程事后尝试认领：必须静默放弃，绝不打开自绘窗，杜绝双菜单并发弹出。
    let results = runner.step_custom_tray_menu_headless(true);
    assert_eq!(
        results,
        vec![TrayCustomMenuPresentResult::SupersededOrTimedOut]
    );
    assert!(!runner.tray_menu_host().is_open());
    assert_eq!(
        runner.runtime().last_presentation_outcome(),
        Some(TrayMenuPresentationOutcome::NativeFallback)
    );

    let snap = backend.snapshot(tray_id).expect("timeout snap");
    assert_eq!(snap.custom_claimed_count, 0);
    assert_eq!(snap.native_normal_fallback_count, 1);
    assert!(matches!(
        snap.claim_state,
        TrayMenuClaimState::FallbackToNative(_)
    ));
}

#[test]
fn custom_tray_menu_prepare_failure_rejects_immediately_to_native() {
    let backend = MockTrayBackend::new();
    let config = WindowConfig::default().with_title("Reject Fallback Runner");
    let mut runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::HideToTray, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(backend.clone()),
    );
    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("tray mounted in init");

    assert_eq!(
        backend.simulate_context_menu(tray_id, TrayMenuAnchor::new((500, 500))),
        Some(TrayMenuDispatchKind::RequestCustom)
    );

    // 模拟弹窗/渲染表面准备失败：宿主立即调用 reject_custom_menu，0ms 回退原生且自绘窗保持关闭。
    let results = runner.step_custom_tray_menu_headless(false);
    assert_eq!(results, vec![TrayCustomMenuPresentResult::RejectedToNative]);
    assert!(!runner.tray_menu_host().is_open());
    assert_eq!(
        runner.runtime().last_presentation_outcome(),
        Some(TrayMenuPresentationOutcome::NativeFallback)
    );

    let snap = backend.snapshot(tray_id).expect("rejected snap");
    assert_eq!(snap.custom_claimed_count, 0);
    assert_eq!(snap.native_normal_fallback_count, 1);
    assert!(matches!(
        snap.claim_state,
        TrayMenuClaimState::FallbackToNative(_)
    ));
}

#[test]
fn stalled_heartbeat_short_circuits_to_native_rescue_without_custom_request() {
    let backend = MockTrayBackend::new();
    let config = WindowConfig::default().with_title("Rescue Short-Circuit Runner");
    let runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::HideToTray, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(backend.clone()),
    );
    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("tray mounted in init");

    assert!(
        runner
            .runtime()
            .context()
            .tray_set_heartbeat_stalled_override(tray_id, Some(true))
    );
    assert_eq!(
        backend.simulate_context_menu(tray_id, TrayMenuAnchor::new((600, 600))),
        Some(TrayMenuDispatchKind::ImmediateNativeRescue)
    );

    // 心跳停滞时 0ms 直弹原生急救菜单，不产生任何自定义菜单请求。
    assert!(runner.runtime().drain_custom_menu_requests().is_empty());
    assert!(!runner.tray_menu_host().is_open());
    let snap = backend.snapshot(tray_id).expect("rescue snap");
    assert_eq!(snap.native_rescue_count, 1);
    assert_eq!(snap.custom_claimed_count, 0);
    assert_eq!(snap.native_normal_fallback_count, 0);
}

#[test]
fn tray_menu_popup_rect_respects_dpi_and_work_area_across_monitors() {
    let logical_size = Vec2::new(240.0, 160.0);

    // 1. 右下角任务栏（150% DPI）：物理尺寸 360x240，绝不越界也不遮挡底部 40px 任务栏。
    let bottom_right = TrayMenuAnchor::new((1860, 1060))
        .with_icon_rect(ScreenRect::new(1840, 1044, 32, 32))
        .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
        .with_scale_factor(1.5);
    let r1 = compute_tray_menu_popup_rect(&bottom_right, logical_size);
    assert_eq!((r1.width, r1.height), (360, 240));
    assert!(r1.x >= 0 && r1.x + r1.width as i32 <= 1920);
    assert!(r1.y >= 0 && r1.y + r1.height as i32 <= 1040);

    // 2. 顶部任务栏（100% DPI）：绝不侵入顶部 48px 任务栏区域。
    let top_bar = TrayMenuAnchor::new((1700, 20))
        .with_icon_rect(ScreenRect::new(1684, 8, 32, 32))
        .with_work_area(ScreenRect::new(0, 48, 1920, 1032))
        .with_scale_factor(1.0);
    let r2 = compute_tray_menu_popup_rect(&top_bar, logical_size);
    assert!(r2.y >= 48);
    assert!(r2.y + r2.height as i32 <= 1080);

    // 3. 多屏负坐标副屏（125% DPI）：严格保持在 [-1920, 0) x [0, 1040) 内部。
    let left_monitor = TrayMenuAnchor::new((-80, 1056))
        .with_icon_rect(ScreenRect::new(-96, 1044, 32, 32))
        .with_work_area(ScreenRect::new(-1920, 0, 1920, 1040))
        .with_scale_factor(1.25);
    let r3 = compute_tray_menu_popup_rect(&left_monitor, logical_size);
    assert_eq!((r3.width, r3.height), (300, 200));
    assert!(r3.x >= -1920 && r3.x + r3.width as i32 <= 0);
    assert!(r3.y >= 0 && r3.y + r3.height as i32 <= 1040);
}

#[test]
fn zero_fps_hidden_tray_presents_custom_menu_dismisses_on_blur_and_restores_on_command() {
    let backend = MockTrayBackend::new();
    let config = WindowConfig::default().with_title("Zero-FPS Custom Tray Menu");
    let mut runner = WindowedRunner::with_tray_backend(
        ResidencyTestApp::new(WindowClosePolicy::HideToTray, true, CustomCloseMode::Cancel),
        &config,
        Arc::new(backend.clone()),
    );
    let mut state = PlatformState::new(
        &config,
        Extent::new(800, 600),
        PresentWaitPolicy::from_extensions(&[]),
    );
    let tray_id = runner
        .runtime()
        .state()
        .tray_id
        .expect("tray mounted in init");

    // 关闭主窗进入零窗 0 FPS 休眠态。
    assert!(!runner.handle_close_requested_headless(&mut state));
    assert!(!runner.residency().is_visible());
    assert!(state.pacer.is_suspended());

    // 休眠态下收到自定义菜单请求：无需唤醒主窗即可弹出自绘菜单，主窗仍保持隐藏 0 FPS。
    let anchor = TrayMenuAnchor::new((1820, 1020))
        .with_work_area(ScreenRect::new(0, 0, 1920, 1040))
        .with_scale_factor(1.0);
    assert_eq!(
        backend.simulate_context_menu(tray_id, anchor),
        Some(TrayMenuDispatchKind::RequestCustom)
    );
    let results = runner.step_custom_tray_menu_headless(true);
    assert!(matches!(
        results.as_slice(),
        [TrayCustomMenuPresentResult::PresentedCustom { .. }]
    ));
    assert!(runner.tray_menu_host().is_open());
    assert!(!runner.residency().is_visible());
    assert!(state.pacer.is_suspended());

    // 失焦后自绘菜单自动收起，主窗仍维持 0 FPS 休眠。
    assert!(runner.tray_menu_host_mut().handle_focus_lost());
    assert!(!runner.tray_menu_host().is_open());
    assert!(!runner.residency().is_visible());
    assert!(state.pacer.is_suspended());

    // 再次弹出并选中 "Show Window"（menu_id = 1），随后推进常驻循环才恢复主窗可见。
    assert_eq!(
        backend.simulate_context_menu(tray_id, anchor),
        Some(TrayMenuDispatchKind::RequestCustom)
    );
    let _ = runner.step_custom_tray_menu_headless(true);
    assert!(runner.tray_menu_host().is_open());
    assert_eq!(runner.handle_tray_menu_key_headless(ContextKey::Down), None);
    assert_eq!(
        runner.handle_tray_menu_key_headless(ContextKey::Enter),
        Some(TrayMenuId(1))
    );
    assert!(!runner.tray_menu_host().is_open());

    assert!(!runner.step_tray_residency_headless(&mut state));
    assert!(runner.residency().is_visible());
    assert!(!state.pacer.is_suspended());

    // 同步验证 MultiWindowCoordinator 无头自定义菜单入口与零窗休眠一致性。
    let multi_backend = MockTrayBackend::new();
    let main_cfg = WindowConfig::default().with_title("Multi Custom Tray");
    let mut coord =
        MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
            ResidencyTestApp::new(
                WindowClosePolicy::HideToTray,
                false,
                CustomCloseMode::Cancel,
            )
        });
    let main_id = WindowId(1);
    coord.register_headless_window(main_id, main_cfg);
    let multi_tray_id = {
        let ctx = coord.registry_mut().get_mut(main_id).expect("main window");
        ctx.runtime
            .set_tray_backend(Arc::new(multi_backend.clone()));
        ctx.runtime
            .context_mut()
            .mount_tray(
                TrayConfig::new("Multi Custom Tray").with_menu(TrayMenuModel::new(vec![
                    TrayMenuNode::action(1, "Show Window"),
                ])),
            )
            .expect("mount multi tray")
    };
    assert!(!coord.dispatch_close_requested(main_id));
    assert_eq!(coord.visible_window_count(), 0);
    assert_eq!(
        multi_backend.simulate_context_menu(multi_tray_id, anchor),
        Some(TrayMenuDispatchKind::RequestCustom)
    );
    let multi_results = coord.step_custom_tray_menu_headless(main_id, true);
    assert!(matches!(
        multi_results.as_slice(),
        [TrayCustomMenuPresentResult::PresentedCustom { .. }]
    ));
    assert!(coord.tray_menu_host().is_open());
    assert_eq!(coord.visible_window_count(), 0);
}
