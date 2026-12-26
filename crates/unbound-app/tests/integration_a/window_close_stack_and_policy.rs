use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_app::prelude::{
    AppContext, AppEvent, Application, DirtyFlags, EventOutcome, MockTrayBackend,
    MultiWindowCoordinator, TrayConfig, TrayIconSource, TrayStatus, ViewBuilder, WindowClosePolicy,
    WindowCommand, WindowConfig, WindowContext, WindowId, WindowedRunner,
};
use unbound_input::PointerButton;
use unbound_platform::{Extent, PlatformState, PresentWaitPolicy, WindowRole};
use unbound_widgets::{TITLE_BAR_CLOSE_ID, TitleBarDesc};

const LARGE_STATE_BYTES: usize = 64 * 1024;
const WINDOWS_DEFAULT_STACK_BYTES: usize = 1024 * 1024;
const TITLE_BAR_PAGE_KEY: u64 = 10_001;

struct SmallState {
    marker: u8,
}

struct SmallStateApp;

impl Application for SmallStateApp {
    type State = SmallState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SmallState { marker: 1 }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let _ = state.marker;
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

struct LargeState {
    payload: [u8; LARGE_STATE_BYTES],
}

struct LargeStateApp;

impl Application for LargeStateApp {
    type State = LargeState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        LargeState {
            payload: [0x5A; LARGE_STATE_BYTES],
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseBehavior {
    BubbleNoCommand,
    StopIntercept,
    BubbleHideVisibleFalse,
    BubbleHideAfterCleanPresent,
    BubbleExplicitHardClose,
    ReentrantRequestCloseStop,
    ReentrantRequestCloseBubble,
}

struct ClosePolicyState {
    close_requests: usize,
    behavior: CloseBehavior,
    mount_title_bar: bool,
}

struct ClosePolicyApp {
    policy: WindowClosePolicy,
    mount_tray_in_init: bool,
    behavior: CloseBehavior,
    mount_title_bar: bool,
    shared_close_requests: Arc<AtomicUsize>,
}

impl ClosePolicyApp {
    fn new(
        policy: WindowClosePolicy,
        mount_tray_in_init: bool,
        behavior: CloseBehavior,
        mount_title_bar: bool,
        shared_close_requests: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            policy,
            mount_tray_in_init,
            behavior,
            mount_title_bar,
            shared_close_requests,
        }
    }
}

impl Application for ClosePolicyApp {
    type State = ClosePolicyState;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.set_window_close_policy(self.policy);
        if self.mount_tray_in_init {
            let tray_cfg = TrayConfig::new("Close Policy Test Tray")
                .with_icon(TrayIconSource::app_default())
                .with_status(TrayStatus::Active);
            let _ = ctx.mount_tray(tray_cfg);
        }
        ClosePolicyState {
            close_requests: 0,
            behavior: self.behavior,
            mount_title_bar: self.mount_title_bar,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::CloseRequested) {
            state.close_requests += 1;
            self.shared_close_requests.fetch_add(1, Ordering::SeqCst);
            return match state.behavior {
                CloseBehavior::BubbleNoCommand => EventOutcome::new(DirtyFlags::NONE),
                CloseBehavior::StopIntercept => EventOutcome::stopping(DirtyFlags::PAINT),
                CloseBehavior::BubbleHideVisibleFalse => {
                    ctx.set_window_visible(false);
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                CloseBehavior::BubbleHideAfterCleanPresent => {
                    ctx.hide_window_after_present();
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                CloseBehavior::BubbleExplicitHardClose => {
                    ctx.push_window_command(WindowCommand::Close);
                    EventOutcome::new(DirtyFlags::NONE)
                }
                CloseBehavior::ReentrantRequestCloseStop => {
                    ctx.push_window_command(WindowCommand::RequestClose);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                CloseBehavior::ReentrantRequestCloseBubble => {
                    ctx.push_window_command(WindowCommand::RequestClose);
                    EventOutcome::new(DirtyFlags::NONE)
                }
            };
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        if state.mount_title_bar {
            ui.column(TITLE_BAR_PAGE_KEY, |col| {
                col.title_bar_with(TitleBarDesc::new("Policy Title Bar"));
            });
        }
    }
}

fn new_headless_platform_state(config: &WindowConfig) -> PlatformState {
    PlatformState::new(
        config,
        Extent::new(800, 600),
        PresentWaitPolicy::from_extensions(&[]),
    )
}

fn new_single_runner(
    policy: WindowClosePolicy,
    mount_tray_in_init: bool,
    behavior: CloseBehavior,
    mount_title_bar: bool,
) -> (WindowedRunner<ClosePolicyApp>, PlatformState) {
    let config = WindowConfig::default().with_title("Single Close Policy");
    let backend = MockTrayBackend::new();
    let shared_close_requests = Arc::new(AtomicUsize::new(0));
    let runner = WindowedRunner::with_tray_backend(
        ClosePolicyApp::new(
            policy,
            mount_tray_in_init,
            behavior,
            mount_title_bar,
            shared_close_requests,
        ),
        &config,
        Arc::new(backend),
    );
    let state = new_headless_platform_state(&config);
    (runner, state)
}

fn new_multi_coordinator(
    policy: WindowClosePolicy,
    mount_tray: bool,
    behavior: CloseBehavior,
    mount_title_bar: bool,
) -> (
    MultiWindowCoordinator<ClosePolicyApp>,
    WindowId,
    Arc<AtomicUsize>,
) {
    let main_cfg = WindowConfig::default().with_title("Multi Close Policy");
    let shared_close_requests = Arc::new(AtomicUsize::new(0));
    let factory_counter = Arc::clone(&shared_close_requests);
    let mut coord =
        MultiWindowCoordinator::new(main_cfg.clone(), move |_: WindowId, _: &WindowConfig| {
            ClosePolicyApp::new(
                policy,
                false,
                behavior,
                mount_title_bar,
                Arc::clone(&factory_counter),
            )
        });
    let main_id = WindowId(1);
    coord.register_headless_window(main_id, main_cfg);
    if mount_tray {
        let backend = MockTrayBackend::new();
        let main_ctx = coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window registered");
        main_ctx.runtime.set_tray_backend(Arc::new(backend));
        let tray_cfg = TrayConfig::new("Multi Policy Tray")
            .with_icon(TrayIconSource::app_default())
            .with_status(TrayStatus::Active);
        let _ = main_ctx
            .runtime
            .context_mut()
            .mount_tray(tray_cfg)
            .expect("mount tray on multi window");
    }
    (coord, main_id, shared_close_requests)
}

#[test]
fn window_context_size_is_independent_of_app_state_and_closes_on_256k_stack() {
    let large_state_size = std::mem::size_of::<LargeState>();
    let small_ctx_size = std::mem::size_of::<WindowContext<SmallStateApp>>();
    let large_ctx_size = std::mem::size_of::<WindowContext<LargeStateApp>>();

    assert!(
        large_state_size >= LARGE_STATE_BYTES,
        "LargeState must hold at least 64 KiB, got {large_state_size}"
    );
    assert_eq!(
        large_ctx_size, small_ctx_size,
        "WindowContext<A> size must not scale with A::State (small={small_ctx_size}, large={large_ctx_size})"
    );
    assert!(
        large_ctx_size < LARGE_STATE_BYTES,
        "WindowContext<LargeStateApp> must stay well below 64 KiB (got {large_ctx_size})"
    );

    let full_handle = std::thread::Builder::new()
        .name("win-default-stack-lifecycle".to_string())
        .stack_size(WINDOWS_DEFAULT_STACK_BYTES)
        .spawn(|| {
            let main_cfg = WindowConfig::default().with_title("Large State Main");
            let aux_std_cfg = WindowConfig::default().with_title("Large State Secondary");
            let mut aux_float_cfg = WindowConfig::default().with_title("Large State Floating");
            aux_float_cfg.role = WindowRole::FloatingIsland;

            let mut coord = MultiWindowCoordinator::new(
                main_cfg.clone(),
                |_id: WindowId, _cfg: &WindowConfig| LargeStateApp,
            );
            let main_id = WindowId(1);
            let aux_std_id = WindowId(2);
            let aux_float_id = WindowId(3);

            coord.register_headless_window(main_id, main_cfg);
            coord.register_headless_window(aux_std_id, aux_std_cfg);
            coord.register_headless_window(aux_float_id, aux_float_cfg);
            assert_eq!(coord.registry().len(), 3);
            assert_eq!(
                coord
                    .registry()
                    .get(main_id)
                    .expect("main window registered")
                    .runtime
                    .state()
                    .payload[0],
                0x5A
            );

            assert!(coord.close_window(aux_std_id));
            assert_eq!(coord.registry().len(), 2);
            assert!(coord.registry().get(main_id).is_some());
            assert!(coord.registry().get(aux_float_id).is_some());

            assert!(coord.close_window(main_id));
            assert!(coord.registry().is_empty());
            assert!(coord.registry().get(main_id).is_none());
            assert!(coord.registry().get(aux_float_id).is_none());
            assert!(!coord.close_window(main_id));
        })
        .expect("spawn 1 MiB stack lifecycle regression thread");
    full_handle
        .join()
        .expect("1 MiB stack thread must complete full lifecycle without stack overflow");
}

#[test]
fn exit_on_last_window_request_close_covers_bubble_stop_and_self_hide_multi_and_single() {
    assert_eq!(
        WindowClosePolicy::default(),
        WindowClosePolicy::ExitOnLastWindow
    );

    {
        let (mut coord, main_id, close_requests) = new_multi_coordinator(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::BubbleNoCommand,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert_eq!(to_close, vec![main_id]);
        assert!(coord.registry().get(main_id).is_none());
        assert_eq!(close_requests.load(Ordering::SeqCst), 1);

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::BubbleNoCommand,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(runner.step_tray_residency_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 1);
    }

    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::StopIntercept,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert!(to_close.is_empty());
        assert_eq!(coord.visible_window_count(), 1);
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays alive")
                .runtime
                .state()
                .close_requests,
            1
        );

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::StopIntercept,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(!runner.step_tray_residency_headless(&mut state));
        assert!(runner.residency().is_visible());
        assert_eq!(runner.runtime().state().close_requests, 1);
    }

    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::BubbleHideVisibleFalse,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert!(
            to_close.is_empty(),
            "SetVisible(false) inside CloseRequested must suppress ExitOnLastWindow fallback close"
        );
        assert_eq!(coord.visible_window_count(), 0);
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays registered while hidden")
                .runtime
                .state()
                .close_requests,
            1
        );

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            true,
            CloseBehavior::BubbleHideVisibleFalse,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(
            !runner.step_tray_residency_headless(&mut state),
            "SetVisible(false) with live tray must hide without triggering ExitOnLastWindow exit"
        );
        assert!(!runner.residency().is_visible());
        assert_eq!(runner.runtime().state().close_requests, 1);
    }

    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::BubbleHideAfterCleanPresent,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert!(
            to_close.is_empty(),
            "HideAfterCleanPresent inside CloseRequested must suppress ExitOnLastWindow fallback close"
        );
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays registered")
                .runtime
                .state()
                .close_requests,
            1
        );

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            true,
            CloseBehavior::BubbleHideAfterCleanPresent,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(
            !runner.step_tray_residency_headless(&mut state),
            "HideAfterCleanPresent must suppress ExitOnLastWindow fallback exit"
        );
        assert_eq!(runner.runtime().state().close_requests, 1);
    }
}

#[test]
fn hide_to_tray_request_close_hides_with_live_tray_and_exits_without_tray_multi_and_single() {
    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::HideToTray,
            true,
            CloseBehavior::BubbleNoCommand,
            false,
        );
        assert!(coord.has_live_tray());
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert!(to_close.is_empty());
        assert_eq!(coord.visible_window_count(), 0);
        let main_ctx = coord.registry().get(main_id).expect("main stays alive");
        assert!(main_ctx.is_suspended());
        assert_eq!(main_ctx.runtime.state().close_requests, 0);

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::HideToTray,
            true,
            CloseBehavior::BubbleNoCommand,
            false,
        );
        assert!(runner.runtime().has_live_tray());
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(!runner.step_tray_residency_headless(&mut state));
        assert!(!runner.residency().is_visible());
        assert!(state.pacer.is_suspended());
        assert_eq!(runner.runtime().state().close_requests, 0);
    }

    {
        let (mut coord, main_id, close_requests) = new_multi_coordinator(
            WindowClosePolicy::HideToTray,
            false,
            CloseBehavior::StopIntercept,
            false,
        );
        assert!(!coord.has_live_tray());
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert_eq!(to_close, vec![main_id]);
        assert!(coord.registry().get(main_id).is_none());
        assert_eq!(close_requests.load(Ordering::SeqCst), 0);

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::HideToTray,
            false,
            CloseBehavior::StopIntercept,
            false,
        );
        assert!(!runner.runtime().has_live_tray());
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(runner.step_tray_residency_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 0);
    }
}

#[test]
fn custom_policy_request_close_requires_explicit_close_multi_and_single() {
    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::Custom,
            false,
            CloseBehavior::BubbleNoCommand,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert!(to_close.is_empty());
        assert_eq!(coord.visible_window_count(), 1);
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays alive")
                .runtime
                .state()
                .close_requests,
            1
        );

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::Custom,
            false,
            CloseBehavior::BubbleNoCommand,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(!runner.step_tray_residency_headless(&mut state));
        assert!(runner.residency().is_visible());
        assert_eq!(runner.runtime().state().close_requests, 1);

        assert!(!runner.handle_close_requested_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 2);
    }

    {
        let (mut coord, main_id, close_requests) = new_multi_coordinator(
            WindowClosePolicy::Custom,
            false,
            CloseBehavior::BubbleExplicitHardClose,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert_eq!(to_close, vec![main_id]);
        assert!(coord.registry().get(main_id).is_none());
        assert_eq!(close_requests.load(Ordering::SeqCst), 1);

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::Custom,
            false,
            CloseBehavior::BubbleExplicitHardClose,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(runner.step_tray_residency_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 1);
    }
}

#[test]
fn title_bar_close_button_click_honors_close_policies_end_to_end() {
    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::HideToTray,
            true,
            CloseBehavior::BubbleNoCommand,
            true,
        );
        let close_point = {
            let rt = &mut coord
                .registry_mut()
                .get_mut(main_id)
                .expect("main window")
                .runtime;
            rt.frame(0.0);
            rt.widget_rect(TITLE_BAR_CLOSE_ID)
                .expect("title bar close button must be mounted")
                .center()
        };
        {
            let rt = &mut coord
                .registry_mut()
                .get_mut(main_id)
                .expect("main window")
                .runtime;
            rt.pointer_down(close_point, PointerButton::Left);
            rt.pointer_up(close_point, PointerButton::Left);
        }
        let to_close = coord.route_window_commands(main_id);
        assert!(to_close.is_empty());
        assert_eq!(coord.visible_window_count(), 0);
        assert!(
            coord
                .registry()
                .get(main_id)
                .expect("main window kept hidden")
                .is_suspended()
        );
    }

    {
        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::Custom,
            false,
            CloseBehavior::BubbleNoCommand,
            true,
        );
        runner.runtime_mut().frame(0.0);
        let close_point = runner
            .runtime()
            .widget_rect(TITLE_BAR_CLOSE_ID)
            .expect("title bar close button must be mounted")
            .center();
        runner
            .runtime_mut()
            .pointer_down(close_point, PointerButton::Left);
        runner
            .runtime_mut()
            .pointer_up(close_point, PointerButton::Left);
        assert!(!runner.step_tray_residency_headless(&mut state));
        assert!(runner.residency().is_visible());
        assert_eq!(runner.runtime().state().close_requests, 1);
    }
}

#[test]
fn reentrant_request_close_in_close_requested_dispatches_once_without_looping() {
    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::ReentrantRequestCloseStop,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert!(to_close.is_empty());
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays alive")
                .runtime
                .state()
                .close_requests,
            1
        );

        assert!(!coord.dispatch_close_requested(main_id));
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays alive")
                .runtime
                .state()
                .close_requests,
            2
        );

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::ReentrantRequestCloseStop,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(!runner.step_tray_residency_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 1);

        assert!(!runner.handle_close_requested_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 2);
    }

    {
        let (mut coord, main_id, close_requests) = new_multi_coordinator(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::ReentrantRequestCloseBubble,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert_eq!(to_close, vec![main_id]);
        assert!(coord.registry().get(main_id).is_none());
        assert_eq!(close_requests.load(Ordering::SeqCst), 1);

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::ReentrantRequestCloseBubble,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(runner.step_tray_residency_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 1);

        let (mut native_runner, mut native_state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::ReentrantRequestCloseBubble,
            false,
        );
        assert!(native_runner.handle_close_requested_headless(&mut native_state));
        assert_eq!(native_runner.runtime().state().close_requests, 1);
    }

    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::Custom,
            false,
            CloseBehavior::ReentrantRequestCloseBubble,
            false,
        );
        coord
            .registry_mut()
            .get_mut(main_id)
            .expect("main window")
            .runtime
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        let to_close = coord.route_window_commands(main_id);
        assert!(to_close.is_empty());
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays alive")
                .runtime
                .state()
                .close_requests,
            1
        );

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::Custom,
            false,
            CloseBehavior::ReentrantRequestCloseBubble,
            false,
        );
        runner
            .runtime_mut()
            .context_mut()
            .push_window_command(WindowCommand::RequestClose);
        assert!(!runner.step_tray_residency_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 1);
    }

    {
        let (mut coord, main_id, _) = new_multi_coordinator(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::StopIntercept,
            false,
        );
        {
            let ctx = coord
                .registry_mut()
                .get_mut(main_id)
                .expect("main window")
                .runtime
                .context_mut();
            ctx.push_window_command(WindowCommand::RequestClose);
            ctx.push_window_command(WindowCommand::RequestClose);
        }
        assert!(coord.route_window_commands(main_id).is_empty());
        assert_eq!(
            coord
                .registry()
                .get(main_id)
                .expect("main stays alive")
                .runtime
                .state()
                .close_requests,
            1
        );

        let (mut runner, mut state) = new_single_runner(
            WindowClosePolicy::ExitOnLastWindow,
            false,
            CloseBehavior::StopIntercept,
            false,
        );
        {
            let ctx = runner.runtime_mut().context_mut();
            ctx.push_window_command(WindowCommand::RequestClose);
            ctx.push_window_command(WindowCommand::RequestClose);
        }
        assert!(!runner.step_tray_residency_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 1);
    }
}

#[test]
fn hide_to_tray_multi_visible_windows_closes_aux_then_hides_last_primary() {
    let (mut coord, main_id, close_requests) = new_multi_coordinator(
        WindowClosePolicy::HideToTray,
        true,
        CloseBehavior::BubbleNoCommand,
        false,
    );
    let aux_id = WindowId(2);
    let aux_cfg = WindowConfig::default().with_title("Multi Policy Aux");
    coord.register_headless_window(aux_id, aux_cfg);
    assert!(coord.has_live_tray());
    assert_eq!(coord.visible_window_count(), 2);

    coord
        .registry_mut()
        .get_mut(aux_id)
        .expect("aux window")
        .runtime
        .context_mut()
        .push_window_command(WindowCommand::RequestClose);
    let to_close_aux = coord.route_window_commands(aux_id);
    assert_eq!(to_close_aux, vec![aux_id]);
    assert!(coord.registry().get(aux_id).is_none());
    assert!(coord.registry().get(main_id).is_some());
    assert_eq!(coord.visible_window_count(), 1);
    assert_eq!(close_requests.load(Ordering::SeqCst), 1);

    coord
        .registry_mut()
        .get_mut(main_id)
        .expect("main window")
        .runtime
        .context_mut()
        .push_window_command(WindowCommand::RequestClose);
    let to_close_main = coord.route_window_commands(main_id);
    assert!(to_close_main.is_empty());
    let main_ctx = coord
        .registry()
        .get(main_id)
        .expect("primary window stays registered while hidden to tray");
    assert_eq!(coord.visible_window_count(), 0);
    assert!(main_ctx.is_suspended());
    assert_eq!(close_requests.load(Ordering::SeqCst), 1);
}

struct ExitHookTraceApp {
    label: String,
    policy: WindowClosePolicy,
    mount_tray: bool,
    push_reentrant_in_hook: bool,
    exit_app_on_close_requested: bool,
    exit_order: Arc<std::sync::Mutex<Vec<String>>>,
    close_requests: Arc<AtomicUsize>,
}

impl Application for ExitHookTraceApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.set_window_close_policy(self.policy);
        if self.mount_tray {
            let tray_cfg = TrayConfig::new("ExitApp Test Tray")
                .with_icon(TrayIconSource::app_default())
                .with_status(TrayStatus::Active);
            let _ = ctx.mount_tray(tray_cfg);
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::CloseRequested) {
            self.close_requests.fetch_add(1, Ordering::SeqCst);
            if self.exit_app_on_close_requested {
                ctx.exit_app();
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}

    fn on_app_exit(&mut self, _state: &mut Self::State, ctx: &mut AppContext) {
        self.exit_order
            .lock()
            .expect("lock exit_order")
            .push(self.label.clone());
        if self.push_reentrant_in_hook {
            ctx.exit_app();
            ctx.open_window(WindowConfig::default().with_title("Must Not Open During Exit"));
            ctx.push_window_command(WindowCommand::Close);
        }
    }
}

type ExitTraceTuple = (
    MultiWindowCoordinator<ExitHookTraceApp>,
    WindowId,
    WindowId,
    WindowId,
    Arc<std::sync::Mutex<Vec<String>>>,
    Arc<AtomicUsize>,
);

fn new_exit_trace_multi_coordinator(push_reentrant_in_hook: bool) -> ExitTraceTuple {
    let exit_order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let close_requests = Arc::new(AtomicUsize::new(0));
    let factory_order = Arc::clone(&exit_order);
    let factory_close = Arc::clone(&close_requests);
    let primary_cfg = WindowConfig::default().with_title("primary");

    let mut coord = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        move |_: WindowId, cfg: &WindowConfig| ExitHookTraceApp {
            label: cfg.title.clone(),
            policy: WindowClosePolicy::HideToTray,
            mount_tray: false,
            push_reentrant_in_hook,
            exit_app_on_close_requested: false,
            exit_order: Arc::clone(&factory_order),
            close_requests: Arc::clone(&factory_close),
        },
    );

    let main_id = WindowId(1);
    let aux_id = WindowId(2);
    let ghost_id = WindowId(3);

    coord.register_headless_window(main_id, primary_cfg);
    {
        let main_ctx = coord
            .registry_mut()
            .get_mut(main_id)
            .expect("primary window registered");
        main_ctx
            .runtime
            .set_tray_backend(Arc::new(MockTrayBackend::new()));
        let tray_cfg = TrayConfig::new("ExitApp Test Tray")
            .with_icon(TrayIconSource::app_default())
            .with_status(TrayStatus::Active);
        let _ = main_ctx.runtime.context_mut().mount_tray(tray_cfg);
    }
    coord.register_headless_window(aux_id, WindowConfig::default().with_title("secondary"));
    let mut ghost_cfg = WindowConfig::default().with_title("ghost");
    ghost_cfg.role = WindowRole::Ghost;
    coord.register_headless_window(ghost_id, ghost_cfg);

    (coord, main_id, aux_id, ghost_id, exit_order, close_requests)
}

#[test]
fn exit_app_from_primary_skips_hide_to_tray_closes_all_windows_and_runs_hooks_in_order() {
    let (mut coord, main_id, aux_id, ghost_id, exit_order, close_requests) =
        new_exit_trace_multi_coordinator(false);
    assert!(coord.has_live_tray());
    assert_eq!(coord.registry().len(), 3);

    coord
        .registry_mut()
        .get_mut(main_id)
        .expect("primary")
        .runtime
        .context_mut()
        .exit_app();

    let should_exit = coord.step_tray_residency_headless(main_id);
    assert!(should_exit, "ExitApp must immediately signal process exit");
    assert!(coord.is_app_exit_requested());
    assert!(
        coord.registry().is_empty(),
        "ExitApp must drain all windows including secondary and ghost"
    );
    assert!(
        !coord.has_live_tray(),
        "ExitApp must drop runtime holding ManagedTrayHost"
    );
    assert_eq!(
        close_requests.load(Ordering::SeqCst),
        0,
        "ExitApp must bypass WindowClosePolicy and CloseRequested"
    );
    let _ = (aux_id, ghost_id);

    {
        let order = exit_order.lock().expect("lock exit_order");
        assert_eq!(
            order.len(),
            3,
            "each surviving window must run on_app_exit once"
        );
        assert_eq!(
            order.last().map(String::as_str),
            Some("primary"),
            "primary window must run on_app_exit last"
        );
        assert!(order[..2].contains(&"secondary".to_owned()));
        assert!(order[..2].contains(&"ghost".to_owned()));
    }

    drop(coord);
    assert_eq!(exit_order.lock().expect("lock exit_order").len(), 3);
}

#[test]
fn exit_app_from_secondary_closes_primary_tray_and_ghost_with_primary_hook_last() {
    let (mut coord, _main_id, aux_id, _ghost_id, exit_order, close_requests) =
        new_exit_trace_multi_coordinator(false);
    assert!(coord.has_live_tray());

    coord
        .registry_mut()
        .get_mut(aux_id)
        .expect("secondary")
        .runtime
        .context_mut()
        .exit_app();

    let closed = coord.route_window_commands(aux_id);
    assert_eq!(closed.len(), 3);
    assert!(coord.registry().is_empty());
    assert!(!coord.has_live_tray());
    assert_eq!(close_requests.load(Ordering::SeqCst), 0);

    let order = exit_order.lock().expect("lock exit_order");
    assert_eq!(order.len(), 3);
    assert_eq!(order.last().map(String::as_str), Some("primary"));
}

#[test]
fn on_app_exit_reentrant_commands_are_drained_and_ignored() {
    let (mut coord, main_id, _aux_id, _ghost_id, exit_order, _close_requests) =
        new_exit_trace_multi_coordinator(true);

    coord
        .registry_mut()
        .get_mut(main_id)
        .expect("primary")
        .runtime
        .exit_app();

    let closed = coord.route_window_commands(main_id);
    assert_eq!(closed.len(), 3);
    assert!(coord.registry().is_empty());
    assert_eq!(
        unbound_platform::PlatformApp::take_window_request(&mut coord),
        None,
        "OpenWindow pushed inside on_app_exit must be drained and ignored"
    );

    let order = exit_order.lock().expect("lock exit_order");
    assert_eq!(
        order.len(),
        3,
        "reentrant exit_app/Close inside on_app_exit must not re-enter hooks"
    );
    assert_eq!(order.last().map(String::as_str), Some("primary"));
}

#[test]
fn natural_close_last_standard_window_invokes_on_app_exit_before_destroy() {
    let (mut coord, main_id, aux_id, _ghost_id, exit_order, _close_requests) =
        new_exit_trace_multi_coordinator(false);

    coord
        .registry_mut()
        .get_mut(aux_id)
        .expect("secondary")
        .runtime
        .context_mut()
        .push_window_command(WindowCommand::Close);
    let closed_aux = coord.route_window_commands(aux_id);
    assert_eq!(closed_aux, vec![aux_id]);
    assert!(
        exit_order.lock().expect("lock exit_order").is_empty(),
        "closing a non-last standard window must not trigger on_app_exit"
    );

    coord
        .registry_mut()
        .get_mut(main_id)
        .expect("primary")
        .runtime
        .context_mut()
        .push_window_command(WindowCommand::Close);
    let _ = coord.route_window_commands(main_id);
    assert!(coord.registry().is_empty());
    assert!(!coord.has_live_tray());

    let order = exit_order.lock().expect("lock exit_order");
    assert_eq!(
        order.as_slice(),
        &["ghost".to_owned(), "primary".to_owned()]
    );
}

#[test]
fn single_window_runner_exit_app_skips_hide_to_tray_and_invokes_on_app_exit_once() {
    let exit_order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let close_requests = Arc::new(AtomicUsize::new(0));
    let config = WindowConfig::default().with_title("single-primary");
    let backend = Arc::new(MockTrayBackend::new());
    let mut runner = WindowedRunner::with_tray_backend(
        ExitHookTraceApp {
            label: "single-primary".to_owned(),
            policy: WindowClosePolicy::HideToTray,
            mount_tray: true,
            push_reentrant_in_hook: true,
            exit_app_on_close_requested: false,
            exit_order: Arc::clone(&exit_order),
            close_requests: Arc::clone(&close_requests),
        },
        &config,
        backend,
    );
    let mut state = new_headless_platform_state(&config);
    assert!(runner.runtime().has_live_tray());

    runner.runtime_mut().context_mut().exit_app();
    assert!(
        runner.step_tray_residency_headless(&mut state),
        "single-window runner must exit on ExitApp even with HideToTray + live tray"
    );
    assert_eq!(close_requests.load(Ordering::SeqCst), 0);
    assert!(
        runner.runtime_mut().drain_window_commands().is_empty(),
        "commands pushed inside on_app_exit must be drained"
    );
    assert_eq!(
        exit_order.lock().expect("lock exit_order").as_slice(),
        &["single-primary".to_owned()]
    );

    drop(runner);
    assert_eq!(
        exit_order.lock().expect("lock exit_order").len(),
        1,
        "dropping runner after ExitApp must not invoke on_app_exit twice"
    );
}

#[test]
fn coordinator_request_app_exit_drains_all_windows_via_deferred_close_hook() {
    let (mut coord, _main_id, _aux_id, _ghost_id, exit_order, _close_requests) =
        new_exit_trace_multi_coordinator(false);
    coord.request_app_exit();
    let closed = coord.drain_deferred_window_closes();
    assert_eq!(closed.len(), 3);
    assert!(coord.registry().is_empty());
    assert!(!coord.has_live_tray());
    let order = exit_order.lock().expect("lock exit_order");
    assert_eq!(order.len(), 3);
    assert_eq!(order.last().map(String::as_str), Some("primary"));
}

#[test]
fn nested_exit_app_in_request_close_preserves_closed_ids_and_aborts_trailing_commands() {
    let exit_order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let close_requests = Arc::new(AtomicUsize::new(0));
    let factory_order = Arc::clone(&exit_order);
    let factory_close = Arc::clone(&close_requests);
    let primary_cfg = WindowConfig::default().with_title("primary");

    let mut coord = MultiWindowCoordinator::new(
        primary_cfg.clone(),
        move |_: WindowId, cfg: &WindowConfig| ExitHookTraceApp {
            label: cfg.title.clone(),
            policy: WindowClosePolicy::Custom,
            mount_tray: false,
            push_reentrant_in_hook: false,
            exit_app_on_close_requested: true,
            exit_order: Arc::clone(&factory_order),
            close_requests: Arc::clone(&factory_close),
        },
    );

    let main_id = WindowId(1);
    let aux_id = WindowId(2);
    let ghost_id = WindowId(3);
    coord.register_headless_window(main_id, primary_cfg);
    coord.register_headless_window(aux_id, WindowConfig::default().with_title("secondary"));
    let mut ghost_cfg = WindowConfig::default().with_title("ghost");
    ghost_cfg.role = WindowRole::Ghost;
    coord.register_headless_window(ghost_id, ghost_cfg);

    {
        let ctx = coord
            .registry_mut()
            .get_mut(main_id)
            .expect("primary window")
            .runtime
            .context_mut();
        ctx.push_window_command(WindowCommand::RequestClose);
        ctx.open_window(WindowConfig::default().with_title("Must Not Open After Nested ExitApp"));
    }

    let closed = coord.route_window_commands(main_id);
    assert_eq!(
        closed.len(),
        3,
        "nested exit_app() inside RequestClose must preserve all closed window IDs"
    );
    assert!(coord.registry().is_empty());
    assert_eq!(close_requests.load(Ordering::SeqCst), 1);
    assert_eq!(
        unbound_platform::PlatformApp::take_window_request(&mut coord),
        None,
        "trailing OpenWindow after nested exit_app() must be aborted"
    );

    let order = exit_order.lock().expect("lock exit_order");
    assert_eq!(order.len(), 3);
    assert_eq!(order.last().map(String::as_str), Some("primary"));
}
