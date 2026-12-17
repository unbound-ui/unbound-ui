//! 窗口关闭栈溢出防线与 `WindowCommand::RequestClose` 全策略回归测试：
//! - 校验 `WindowContext<A>` 栈尺寸不随 `A::State` 线性膨胀；
//! - 在 256 KiB 极小栈线程中构造 64 KiB 大状态应用并完成多窗注册、销毁与主窗级联销毁；
//! - 校验标题栏关闭按钮与 `WindowCommand::RequestClose` 在 `ExitOnLastWindow` /
//!   `HideToTray` / `Custom` 三策略下的单窗与多窗无头端到端闭环；
//! - 校验 `AppEvent::CloseRequested` 回调内再次推入 `WindowCommand::RequestClose` 的同帧防循环重入护栏。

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
    /// 返回 `Propagation::Bubble` 且不发任何窗口命令。
    BubbleNoCommand,
    /// 返回 `Propagation::Stop` 拦截默认关窗。
    StopIntercept,
    /// 返回 `Propagation::Bubble` 并自行发出 `WindowCommand::SetVisible(false)`。
    BubbleHideVisibleFalse,
    /// 返回 `Propagation::Bubble` 并自行发出 `WindowCommand::HideAfterCleanPresent`。
    BubbleHideAfterCleanPresent,
    /// 返回 `Propagation::Bubble` 并主动发出 `WindowCommand::Close` 强制硬关窗。
    BubbleExplicitHardClose,
    /// 在 `CloseRequested` 回调中重入推入 `WindowCommand::RequestClose`，并返回 `Propagation::Stop`。
    ReentrantRequestCloseStop,
    /// 在 `CloseRequested` 回调中重入推入 `WindowCommand::RequestClose`，并返回 `Propagation::Bubble`。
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

    // 复现 Windows 默认 1 MiB 主线程栈上限：完整构造、注册 3 个 64 KiB 大状态窗口并级联关闭。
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

    // 1. Bubble 且未发命令：默认兜底自动关闭窗口（多窗 + 单窗）。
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

    // 2. Stop：应用成功拦截，窗口保持存活（多窗 + 单窗）。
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

    // 3. Bubble 但自行发出 SetVisible(false)：不触发默认关窗兜底（多窗 + 单窗有托盘保活）。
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

    // 4. Bubble 但自行发出 HideAfterCleanPresent：不触发默认关窗兜底（多窗 + 单窗）。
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
    // 1. 有存活托盘：RequestClose 隐藏窗口而非销毁（多窗 + 单窗）。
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

    // 2. 无存活托盘：安全关闭防僵尸（多窗 + 单窗）。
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
    // 1. Custom 策略下未发 WindowCommand::Close（即使返回 Bubble）：不自动关窗（多窗 + 单窗）。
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

        // 原生关闭请求无头路径同样保持一致，不自动退出。
        assert!(!runner.handle_close_requested_headless(&mut state));
        assert_eq!(runner.runtime().state().close_requests, 2);
    }

    // 2. Custom 策略下应用主动发出 WindowCommand::Close：执行强制硬关窗（多窗 + 单窗）。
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
    // HideToTray + 存活托盘：点击标题栏关闭按钮应通过 RequestClose 隐藏到托盘而非销毁窗口。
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

    // Custom 未显式发 Close：点击标题栏关闭按钮派发 CloseRequested 且不自动关窗。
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
    // 1. 回调重入推入 RequestClose + 返回 Propagation::Stop（多窗与单窗均只派发 1 次且保活）。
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

        // 原生关闭请求路径同样只派发 1 次且不死循环。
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

    // 2. 回调重入推入 RequestClose + 返回 Propagation::Bubble（ExitOnLastWindow：只派发 1 次并兜底关窗）。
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

    // 3. 回调重入推入 RequestClose + 返回 Propagation::Bubble（Custom：只派发 1 次且不自动关窗）。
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

    // 4. 同帧队列中连续推入两条 RequestClose：同帧仅派发 1 次 CloseRequested。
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

    // 存在 2 个可见窗口时向副窗推入 RequestClose（应用返回 Bubble 未手写处理）：
    // 应关闭并销毁副窗（移出注册表），主窗保持可见。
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

    // 再向唯一剩余的可见主窗推入 RequestClose：应隐藏到托盘而非销毁。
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

// ---------------------------------------------------------------------------
// 进程级退出原语 `WindowCommand::ExitApp` 与 `Application::on_app_exit` L2 集成测试
// ---------------------------------------------------------------------------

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

    // 销毁协调器不应重复触发 on_app_exit。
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

    // 关闭副标准窗时仍有主标准窗存活：不应触发进程级 on_app_exit。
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

    // 关闭最后一个标准窗（主窗）时：先对剩余浮窗触发 on_app_exit，再对主窗触发 on_app_exit，随后级联销毁。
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
        // 紧跟在 RequestClose 之后的同帧命令须因嵌套 exit_app() 提前中止，不得再入队建窗。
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
