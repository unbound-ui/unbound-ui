//! Showcase 默认托管系统托盘与系统集成页交互控台 L2 无头端到端集成测试。
//!
//! 借助并发安全的 [`MockTrayBackend`] 在 `AppRuntime::with_tray_backend` 初始化前注入测试双替，
//! 完整验证启动自动挂载、控台按钮与声明式菜单 diff、关闭策略切换、托盘事件流同步与零锁急救回调。

use std::sync::Arc;

use unbound_a11y::A11yAction;
use unbound_app::{AppRuntime, TrayMenuPresentationOutcome, WindowClosePolicy, WindowCommand};
use unbound_headless::Harness;
use unbound_math::Vec2;
use unbound_platform::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, MockTrayBackend, TrayBackend, TrayEvent, TrayIconSource,
    TrayMenuId, TrayMenuPresentationPolicy, TrayNotificationSeverity, TrayStatus, TrayThemeMode,
};

use showcase::pages::PageId;
use showcase::pages::systems::{
    TRAY_PART_CYCLE_ICON, TRAY_PART_CYCLE_STATUS, TRAY_PART_CYCLE_TOOLTIP, TRAY_PART_HIDE_WINDOW,
    TRAY_PART_SEND_NOTIFICATION, TRAY_PART_TOGGLE_CHECK_ITEM, TRAY_PART_TOGGLE_CLOSE_POLICY,
    TRAY_PART_TOGGLE_DYNAMIC_ITEM, TRAY_PART_TOGGLE_HEARTBEAT_STALL, TRAY_PART_TOGGLE_MENU_MODE,
};
use showcase::runtime_app::GalleryRuntime;
use showcase::state::{ThemeKind, TrayIconMode};
use showcase::target::{self, Target};
use showcase::tray::{
    MENU_CHECK_NOTIFICATIONS, MENU_NAV_BACKDROP, MENU_NAV_COMPONENTS, MENU_NAV_HOME,
    MENU_NAV_SYSTEMS, MENU_QUIT, MENU_THEME_DARK, MENU_THEME_LIGHT, MENU_TOGGLE_WINDOW,
    MENU_USE_NATIVE_TRAY_MENU, RESCUE_FORCE_EXIT, RESCUE_RESUME_HEARTBEAT, TOOLTIP_PRESETS,
    build_showcase_rescue_menu,
};

/// 构造注入 `MockTrayBackend` 的无头 `AppRuntime<GalleryRuntime>` 并导航至系统集成页。
fn runtime_with_mock_tray() -> (AppRuntime<GalleryRuntime>, MockTrayBackend) {
    let backend = MockTrayBackend::new();
    let mut rt = AppRuntime::with_tray_backend(
        GalleryRuntime::new(),
        Vec2::new(1280.0, 800.0),
        Arc::new(backend.clone()),
    );
    let backend_name = rt.tray_host().backend_name().to_owned();
    rt.application_mut().state.tray.backend_name = backend_name;
    rt.application_mut().navigate(PageId::Systems);
    rt.invalidate();
    let _ = rt.frame(0.0);
    (rt, backend)
}

/// 经由无障碍点击触发系统集成页第 4 张卡片（System Tray 控台）的指定部件。
fn click_tray_console_part(rt: &mut AppRuntime<GalleryRuntime>, part: u16) {
    let node = target::id(Target::Demo(PageId::Systems.index() as u8, 3, part));
    rt.a11y(node, A11yAction::Click, None);
    let _ = rt.frame(0.0);
}

#[test]
fn showcase_mounts_default_managed_tray_and_passes_headless_sanitizers() {
    let (rt, backend) = runtime_with_mock_tray();

    assert!(
        rt.has_live_tray(),
        "showcase must mount default tray on init"
    );
    let live_ids = backend.live_ids();
    assert_eq!(
        live_ids.len(),
        1,
        "expected exactly one managed tray instance"
    );
    let tray_id = live_ids[0];
    assert_eq!(rt.app().state.tray.tray_id, Some(tray_id));
    assert!(rt.app().state.tray.mounted);
    assert!(rt.app().state.tray.visible);

    let snapshot = backend.snapshot(tray_id).expect("tray snapshot must exist");
    assert_eq!(snapshot.tooltip, TOOLTIP_PRESETS[0]);
    assert_eq!(snapshot.status, TrayStatus::Active);
    assert_eq!(snapshot.theme, TrayThemeMode::Dark);
    assert!(
        matches!(snapshot.icon, TrayIconSource::Rgba { ref frames, .. } if frames.len() == 2),
        "default icon must provide 16x16 and 32x32 multi-DPI RGBA frames"
    );
    assert!(
        !snapshot.menu.is_empty(),
        "default tray menu must be populated"
    );
    assert_eq!(
        snapshot.rescue_menu,
        build_showcase_rescue_menu(),
        "rescue menu must be installed on startup"
    );
    assert_eq!(
        rt.app().state.tray.menu_presentation_policy,
        TrayMenuPresentationPolicy::CustomWithNativeFallback
    );
    assert_eq!(
        rt.app().state.tray.custom_menu_timeout_ms,
        DEFAULT_CUSTOM_MENU_TIMEOUT_MS
    );
    assert_eq!(
        rt.app().state.tray.supports_custom_menu,
        backend.supports_custom_menu()
    );
    assert_eq!(rt.app().state.tray.last_presentation_outcome, None);
    assert_eq!(
        snapshot.menu_presentation_policy,
        TrayMenuPresentationPolicy::CustomWithNativeFallback
    );
    assert_eq!(
        snapshot.custom_menu_timeout_ms,
        DEFAULT_CUSTOM_MENU_TIMEOUT_MS
    );

    let report = Harness::run(&rt.app().frame());
    assert!(
        report.is_clean(),
        "PageId::Systems with tray console failed headless sanitizers: {}",
        report.summary()
    );
}

#[test]
fn systems_tray_console_controls_sync_mock_backend_menu_policy_and_rescue_state() {
    let (mut rt, backend) = runtime_with_mock_tray();
    let tray_id = rt.app().state.tray.tray_id.expect("mounted tray id");
    let initial_rev = backend
        .snapshot(tray_id)
        .expect("initial snapshot")
        .menu_revision;

    // 1. 循环切换 Tooltip 预设
    click_tray_console_part(&mut rt, TRAY_PART_CYCLE_TOOLTIP);
    assert_eq!(
        backend.snapshot(tray_id).expect("snapshot").tooltip,
        TOOLTIP_PRESETS[1]
    );

    // 2. 循环切换图标来源（RGBA -> ThemeName -> AppDefault）
    click_tray_console_part(&mut rt, TRAY_PART_CYCLE_ICON);
    assert_eq!(rt.app().state.tray.icon_mode, TrayIconMode::ThemeName);
    assert!(matches!(
        backend.snapshot(tray_id).expect("snapshot").icon,
        TrayIconSource::ThemeName { .. }
    ));
    click_tray_console_part(&mut rt, TRAY_PART_CYCLE_ICON);
    assert_eq!(rt.app().state.tray.icon_mode, TrayIconMode::AppDefault);
    assert_eq!(
        backend.snapshot(tray_id).expect("snapshot").icon,
        TrayIconSource::AppDefault
    );

    // 3. 循环切换托盘状态（Active -> Passive -> NeedsAttention）
    click_tray_console_part(&mut rt, TRAY_PART_CYCLE_STATUS);
    assert_eq!(
        backend.snapshot(tray_id).expect("snapshot").status,
        TrayStatus::Passive
    );
    click_tray_console_part(&mut rt, TRAY_PART_CYCLE_STATUS);
    assert_eq!(
        backend.snapshot(tray_id).expect("snapshot").status,
        TrayStatus::NeedsAttention
    );

    // 4. 开关 Close-to-Tray 策略并验证 AppRuntime::window_close_policy 同步切换
    assert_eq!(
        rt.window_close_policy(),
        WindowClosePolicy::ExitOnLastWindow
    );
    click_tray_console_part(&mut rt, TRAY_PART_TOGGLE_CLOSE_POLICY);
    assert!(rt.app().state.tray.close_to_tray);
    assert_eq!(rt.window_close_policy(), WindowClosePolicy::HideToTray);

    // 5. 动态增删菜单项：验证声明式菜单 diff 与 revision 单调递增
    click_tray_console_part(&mut rt, TRAY_PART_TOGGLE_DYNAMIC_ITEM);
    let rev_after_add = backend.snapshot(tray_id).expect("snapshot").menu_revision;
    assert!(
        rev_after_add > initial_rev,
        "adding dynamic item must increment menu revision: {rev_after_add} <= {initial_rev}"
    );
    assert_eq!(rt.app().state.tray.menu_revision, rev_after_add);

    // 6. 切换可勾选菜单项：再次递增 revision
    click_tray_console_part(&mut rt, TRAY_PART_TOGGLE_CHECK_ITEM);
    let rev_after_check = backend.snapshot(tray_id).expect("snapshot").menu_revision;
    assert!(
        rev_after_check > rev_after_add,
        "toggling check item must increment menu revision"
    );

    // 7. 发送测试通知：验证 MockTrayBackend 记录通知且计数递增
    click_tray_console_part(&mut rt, TRAY_PART_SEND_NOTIFICATION);
    let notifications = backend.notifications();
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].tray_id, tray_id);
    assert_eq!(notifications[0].severity, TrayNotificationSeverity::Info);
    assert_eq!(rt.app().state.tray.notification_count, 1);

    // 8. 模拟主线程心跳停滞：验证后端激活菜单自动切换为急救菜单
    click_tray_console_part(&mut rt, TRAY_PART_TOGGLE_HEARTBEAT_STALL);
    assert!(rt.app().state.tray.heartbeat_stalled);
    assert!(
        backend
            .snapshot(tray_id)
            .expect("snapshot")
            .heartbeat_stalled
    );
    assert_eq!(
        backend.active_menu(tray_id),
        Some(build_showcase_rescue_menu()),
        "stalled heartbeat must switch active menu to rescue menu"
    );

    // 9. 点击隐藏主窗至托盘：验证 WindowCommand::SetVisible(false) 已排入运行时
    click_tray_console_part(&mut rt, TRAY_PART_HIDE_WINDOW);
    assert!(rt.app().state.tray.window_hidden_to_tray);
    let cmds = rt.drain_window_commands();
    assert!(
        cmds.contains(&WindowCommand::SetVisible(false)),
        "hide-to-tray console button must enqueue SetVisible(false), got {cmds:?}"
    );
}

#[test]
fn tray_events_drive_theme_navigation_window_toggle_and_event_log() {
    let (mut rt, backend) = runtime_with_mock_tray();
    let tray_id = rt.app().state.tray.tray_id.expect("mounted tray id");

    // 1. 托盘菜单切换浅/深色主题并同步后端主题模式
    assert!(!backend.simulate_menu_command(tray_id, MENU_THEME_LIGHT));
    let _ = rt.drain_tray_events();
    assert_eq!(rt.app().state.theme, ThemeKind::Light);
    assert_eq!(
        backend.snapshot(tray_id).expect("snapshot").theme,
        TrayThemeMode::Light
    );

    assert!(!backend.simulate_menu_command(tray_id, MENU_THEME_DARK));
    let _ = rt.drain_tray_events();
    assert_eq!(rt.app().state.theme, ThemeKind::Dark);
    assert_eq!(
        backend.snapshot(tray_id).expect("snapshot").theme,
        TrayThemeMode::Dark
    );

    // 2. 托盘菜单跳转核心页面
    for (menu_id, expected_page) in [
        (MENU_NAV_HOME, PageId::Home),
        (MENU_NAV_COMPONENTS, PageId::Components),
        (MENU_NAV_BACKDROP, PageId::Backdrop),
        (MENU_NAV_SYSTEMS, PageId::Systems),
    ] {
        assert!(!backend.simulate_menu_command(tray_id, menu_id));
        let _ = rt.drain_tray_events();
        assert_eq!(rt.app().state.active_page, expected_page);
    }

    // 3. 托盘菜单切换勾选状态
    let prev_checked = rt.app().state.tray.menu_checked_option;
    assert!(!backend.simulate_menu_command(tray_id, MENU_CHECK_NOTIFICATIONS));
    let _ = rt.drain_tray_events();
    assert_eq!(rt.app().state.tray.menu_checked_option, !prev_checked);

    // 4. 托盘激活与菜单显隐窗口切换
    let _ = rt.drain_window_commands();
    let _ = backend.simulate_activate(tray_id);
    let _ = rt.drain_tray_events();
    assert!(rt.app().state.tray.window_hidden_to_tray);
    assert!(
        rt.drain_window_commands()
            .contains(&WindowCommand::SetVisible(false))
    );

    assert!(!backend.simulate_menu_command(tray_id, MENU_TOGGLE_WINDOW));
    let _ = rt.drain_tray_events();
    assert!(!rt.app().state.tray.window_hidden_to_tray);
    let restore_cmds = rt.drain_window_commands();
    assert!(restore_cmds.contains(&WindowCommand::SetVisible(true)));
    assert!(restore_cmds.contains(&WindowCommand::ActivateForeground));

    // 5. 面板重启自愈事件（Reattached）与 Quit 命令
    let reattached = backend.simulate_reattach_all();
    assert_eq!(reattached, vec![tray_id]);
    let _ = rt.drain_tray_events();
    assert!(
        rt.app()
            .state
            .tray
            .event_log
            .iter()
            .any(|line| line.contains("Reattached")),
        "event log must record Reattached event"
    );

    assert!(!backend.simulate_menu_command(tray_id, MENU_QUIT));
    let _ = rt.drain_tray_events();
    let quit_cmds = rt.drain_window_commands();
    assert!(
        quit_cmds.contains(&WindowCommand::ExitApp),
        "Quit menu command must enqueue WindowCommand::ExitApp"
    );
    assert!(
        !quit_cmds.contains(&WindowCommand::Close),
        "Quit menu command must not enqueue single-window WindowCommand::Close"
    );
}

#[test]
fn zero_lock_rescue_callbacks_execute_synchronously_and_recover_stalled_heartbeat() {
    let (mut rt, backend) = runtime_with_mock_tray();
    let tray_id = rt.app().state.tray.tray_id.expect("mounted tray id");

    // 先进入心跳停滞态，确认急救菜单生效
    click_tray_console_part(&mut rt, TRAY_PART_TOGGLE_HEARTBEAT_STALL);
    assert!(
        backend
            .snapshot(tray_id)
            .expect("snapshot")
            .heartbeat_stalled
    );

    // 触发「Rescue: Resume Heartbeat」：命中零锁急救回调，同步返回 true 且不压入常规事件队列
    assert!(
        backend.simulate_menu_command(tray_id, RESCUE_RESUME_HEARTBEAT),
        "RESCUE_RESUME_HEARTBEAT must execute registered zero-lock rescue callback"
    );
    assert_eq!(rt.app().tray_rescue_atomic_count(), 1);
    assert!(
        backend.drain_events().is_empty(),
        "rescue callback must not enqueue regular TrayEvent"
    );

    // 主线程下一次 tick 轮询原子信号后自动解除停滞覆写并恢复常规菜单
    rt.tick(0.016);
    assert!(!rt.app().state.tray.heartbeat_stalled);
    assert_eq!(rt.app().state.tray.rescue_trigger_count, 1);
    assert!(
        !backend
            .snapshot(tray_id)
            .expect("snapshot")
            .heartbeat_stalled
    );

    // 触发「Rescue: Force Exit」（无头测试模式未武装真实 exit，仅递增急救计数）
    assert!(
        backend.simulate_menu_command(tray_id, RESCUE_FORCE_EXIT),
        "RESCUE_FORCE_EXIT must execute registered zero-lock rescue callback"
    );
    assert_eq!(rt.app().tray_rescue_atomic_count(), 2);

    // 注入任意未匹配急救的自定义菜单命令，验证走常规 TrayEvent 队列
    let custom_id = TrayMenuId::new(7777);
    assert!(!backend.simulate_menu_command(tray_id, custom_id));
    let (_, events) = rt.drain_tray_events_with_list();
    assert_eq!(
        events,
        vec![TrayEvent::MenuCommand {
            id: tray_id,
            menu_id: custom_id,
        }]
    );
}

#[test]
fn dual_mode_tray_menu_policy_syncs_from_console_and_menu_command() {
    let (mut rt, backend) = runtime_with_mock_tray();
    let tray_id = rt.app().state.tray.tray_id.expect("mounted tray id");

    // 1. 初始状态应同步自绘能力位与默认呈现策略及超时
    assert!(rt.app().state.tray.supports_custom_menu);
    assert_eq!(
        rt.app().state.tray.menu_presentation_policy,
        TrayMenuPresentationPolicy::CustomWithNativeFallback
    );
    assert_eq!(
        backend
            .snapshot(tray_id)
            .expect("snapshot")
            .menu_presentation_policy,
        TrayMenuPresentationPolicy::CustomWithNativeFallback
    );
    assert_eq!(
        backend
            .snapshot(tray_id)
            .expect("snapshot")
            .custom_menu_timeout_ms,
        DEFAULT_CUSTOM_MENU_TIMEOUT_MS
    );

    // 2. 通过控台按钮切换呈现策略并同步至 MockTrayBackend，同时递增菜单修订号
    let rev_before = backend.snapshot(tray_id).expect("snapshot").menu_revision;
    click_tray_console_part(&mut rt, TRAY_PART_TOGGLE_MENU_MODE);
    assert_eq!(
        rt.app().state.tray.menu_presentation_policy,
        TrayMenuPresentationPolicy::NativeOnly
    );
    let snap_native = backend.snapshot(tray_id).expect("snapshot");
    assert_eq!(
        snap_native.menu_presentation_policy,
        TrayMenuPresentationPolicy::NativeOnly
    );
    assert!(
        snap_native.menu_revision > rev_before,
        "toggling menu presentation policy must update tray menu check state"
    );
    assert!(
        rt.app()
            .state
            .tray
            .event_log
            .iter()
            .any(|line| line.contains("Console: menu_mode -> Native Only")),
        "console toggle must log policy change"
    );

    // 3. 通过托盘菜单勾选项 MENU_USE_NATIVE_TRAY_MENU 切回自绘优先策略并同步后端
    assert!(!backend.simulate_menu_command(tray_id, MENU_USE_NATIVE_TRAY_MENU));
    let _ = rt.drain_tray_events();
    assert_eq!(
        rt.app().state.tray.menu_presentation_policy,
        TrayMenuPresentationPolicy::CustomWithNativeFallback
    );
    assert_eq!(
        backend
            .snapshot(tray_id)
            .expect("snapshot")
            .menu_presentation_policy,
        TrayMenuPresentationPolicy::CustomWithNativeFallback
    );
    assert!(
        rt.app()
            .state
            .tray
            .event_log
            .iter()
            .any(|line| line.contains("Menu: Menu Mode -> Custom + Fallback")),
        "menu command toggle must log policy change"
    );

    // 4. 修改超时配置与记录最近一次呈现结果后，sync_tray 与帧视图应完整同步状态并通过无头检视
    rt.application_mut().state.tray.custom_menu_timeout_ms = 350;
    rt.application_mut().state.bump();
    rt.record_presentation_outcome(TrayMenuPresentationOutcome::NativeFallback);
    rt.tick(0.016);
    let _ = rt.frame(0.0);

    assert_eq!(
        backend
            .snapshot(tray_id)
            .expect("snapshot")
            .custom_menu_timeout_ms,
        350
    );
    assert_eq!(
        rt.app().state.tray.last_presentation_outcome,
        Some(TrayMenuPresentationOutcome::NativeFallback)
    );

    rt.record_presentation_outcome(TrayMenuPresentationOutcome::Custom);
    rt.tick(0.016);
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.app().state.tray.last_presentation_outcome,
        Some(TrayMenuPresentationOutcome::Custom)
    );

    let report = Harness::run(&rt.app().frame());
    assert!(
        report.is_clean(),
        "dual-mode tray console readout failed headless sanitizers: {}",
        report.summary()
    );
}
