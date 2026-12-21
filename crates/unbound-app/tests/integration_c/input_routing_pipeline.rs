//! 统一输入路由四级单向有序仲裁管线与 `AppEvent::Text` 兜底过滤集成测试（ADR-0163）。

use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_input::{
    InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage, RoutedKeyKind,
    WheelBoundaryPolicy, WheelRoutingSnapshot, WheelRoutingStage,
};
use unbound_math::Vec2;
use unbound_widgets::TextInputDesc;

#[test]
fn ten_stage_routing_pipeline_enforces_strict_precedence() {
    assert_eq!(
        InputRoutingStage::ALL,
        [
            InputRoutingStage::EngineTransient,
            InputRoutingStage::ModalTrap,
            InputRoutingStage::ImeCapture,
            InputRoutingStage::OverlaySession,
            InputRoutingStage::WidgetCommand,
            InputRoutingStage::FocusedControl,
            InputRoutingStage::ScopeCapture,
            InputRoutingStage::NavOrRoving,
            InputRoutingStage::ShortcutScope,
            InputRoutingStage::AppFallback,
        ]
    );

    // 第 1 级：EngineTransient 抢占其余所有阶段并阻断兜底。
    let all_active = InputRoutingSnapshot {
        engine_transient_active: true,
        modal_trap_active: true,
        modal_absorbs_escape: true,
        ime_preedit_active: true,
        overlay_layer_active: true,
        overlay_escape_dismissible: true,
        widget_command_active: true,
        text_input_focused: true,
        focused_control_active: true,
        scope_capture_active: true,
        nav_or_roving_active: true,
        shortcut_scope_active: true,
        shortcut_exempt_in_text_input: true,
    };
    let transient_plan = InputRoutingPipeline::plan(&all_active, RoutedKeyKind::Escape);
    assert_eq!(transient_plan.primary, InputRoutingStage::EngineTransient);
    assert!(transient_plan.allows_stage(InputRoutingStage::EngineTransient));
    assert!(!transient_plan.allows_stage(InputRoutingStage::ModalTrap));
    assert!(transient_plan.blocks_app_fallback);
    assert!(transient_plan.blocks_text_fallback);

    // 第 2 级：ModalTrap 自动捕获 Tab / Esc，阻断穿透至 IME、浮层或作用域快捷键。
    let modal_top = InputRoutingSnapshot {
        engine_transient_active: false,
        ..all_active
    };
    let modal_tab = InputRoutingPipeline::plan(&modal_top, RoutedKeyKind::Tab);
    assert_eq!(modal_tab.primary, InputRoutingStage::ModalTrap);
    assert!(!modal_tab.allows_stage(InputRoutingStage::OverlaySession));
    assert_eq!(
        InputRoutingPipeline::plan(&modal_top, RoutedKeyKind::Escape).primary,
        InputRoutingStage::ModalTrap
    );

    // 第 3 级：无模态时 ImeCapture 抢占 OverlaySession。
    let ime_top = InputRoutingSnapshot {
        modal_trap_active: false,
        ..modal_top
    };
    assert_eq!(
        InputRoutingPipeline::plan(&ime_top, RoutedKeyKind::Escape).primary,
        InputRoutingStage::ImeCapture
    );
    assert_eq!(
        InputRoutingPipeline::plan(&ime_top, RoutedKeyKind::Tab).primary,
        InputRoutingStage::ImeCapture
    );

    // 第 4 级：无 IME 时 OverlaySession 优先拦截 Tab 与可轻退 Esc。
    let overlay_only = InputRoutingSnapshot {
        ime_preedit_active: false,
        ..ime_top
    };
    assert_eq!(
        InputRoutingPipeline::plan(&overlay_only, RoutedKeyKind::Tab).primary,
        InputRoutingStage::OverlaySession
    );
    let overlay_esc = InputRoutingPipeline::plan(&overlay_only, RoutedKeyKind::Escape);
    assert_eq!(overlay_esc.primary, InputRoutingStage::OverlaySession);
    assert!(!overlay_esc.allows_stage(InputRoutingStage::FocusedControl));

    // 第 5–10 级：WidgetCommand / FocusedControl / ScopeCapture / NavOrRoving / ShortcutScope / AppFallback 全序矩阵。
    let text_focus = InputRoutingSnapshot {
        text_input_focused: true,
        shortcut_scope_active: true,
        shortcut_exempt_in_text_input: false,
        ..InputRoutingSnapshot::default()
    };
    let blocked_chord = InputRoutingPipeline::plan(&text_focus, RoutedKeyKind::ShortcutChord);
    assert_eq!(blocked_chord.primary, InputRoutingStage::FocusedControl);
    assert!(!blocked_chord.allows_stage(InputRoutingStage::ShortcutScope));
    assert!(blocked_chord.blocks_text_fallback);

    let exempt = InputRoutingSnapshot {
        shortcut_exempt_in_text_input: true,
        ..text_focus
    };
    assert_eq!(
        InputRoutingPipeline::plan(&exempt, RoutedKeyKind::ShortcutChord).primary,
        InputRoutingStage::ShortcutScope
    );

    let widget_cmd = InputRoutingSnapshot {
        widget_command_active: true,
        focused_control_active: true,
        shortcut_scope_active: true,
        ..InputRoutingSnapshot::default()
    };
    let cmd_plan = InputRoutingPipeline::plan(&widget_cmd, RoutedKeyKind::ShortcutChord);
    assert_eq!(cmd_plan.primary, InputRoutingStage::WidgetCommand);
    assert_eq!(
        cmd_plan.fallback_chain.as_slice(),
        &[
            InputRoutingStage::FocusedControl,
            InputRoutingStage::ShortcutScope,
            InputRoutingStage::AppFallback,
        ]
    );

    let empty = InputRoutingSnapshot::default();
    let fallback_plan = InputRoutingPipeline::plan(&empty, RoutedKeyKind::Other);
    assert_eq!(fallback_plan.primary, InputRoutingStage::AppFallback);
    assert!(!fallback_plan.blocks_app_fallback);
    assert!(!fallback_plan.blocks_text_fallback);

    // AppEvent::Text 兜底过滤纯函数契约。
    assert!(InputRoutingPipeline::should_deliver_text_to_app_fallback(
        false
    ));
    assert!(!InputRoutingPipeline::should_deliver_text_to_app_fallback(
        true
    ));

    // plan_wheel 严格优先级（Q3=A）：遮挡先于 CONSUME_WHEEL，Ctrl+滚轮跳过 ScrollTarget，边界仅 Contain 或模态硬停。
    let wheel_occluded = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
        top_hit_has_wheel_policy: true,
        top_hit_occluded: true,
        ctrl_held: true,
        ctrl_wheel_zoom_enabled: true,
        has_vertical_delta: true,
        ..WheelRoutingSnapshot::default()
    });
    assert!(!wheel_occluded.allow_top_hit_policy);
    assert!(!wheel_occluded.allows_stage(WheelRoutingStage::ScrollTarget));
    assert!(wheel_occluded.allow_ui_scale_fallback);

    let wheel_overlay_blocked = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
        overlay_blocks_wheel: true,
        top_hit_has_wheel_policy: true,
        ctrl_held: true,
        ctrl_wheel_zoom_enabled: true,
        has_vertical_delta: true,
        ..WheelRoutingSnapshot::default()
    });
    assert!(!wheel_overlay_blocked.allow_top_hit_policy);
    assert!(!wheel_overlay_blocked.allow_ui_scale_fallback);
    assert!(!WheelBoundaryPolicy::new(false, false).should_hard_stop());
    assert!(WheelBoundaryPolicy::new(true, false).should_hard_stop());
    assert!(WheelBoundaryPolicy::new(false, true).should_hard_stop());

    // 与 AppKey/Modifiers 分类桥接一致。
    let bare = Modifiers::default();
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::Tab, bare),
        RoutedKeyKind::Tab
    );
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::Escape, bare),
        RoutedKeyKind::Escape
    );
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::Character('k'), ctrl),
        RoutedKeyKind::ShortcutChord
    );
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::Character('a'), bare),
        RoutedKeyKind::TextCharacter
    );
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::Right, bare),
        RoutedKeyKind::Arrow
    );
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::PageDown, bare),
        RoutedKeyKind::PageKey
    );
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::F(6), bare),
        RoutedKeyKind::F6
    );
    assert_eq!(
        unbound_app::input_arbiter::InputArbiter::classify_routed_key(AppKey::Enter, bare),
        RoutedKeyKind::Activation
    );
}

#[test]
fn app_event_text_enters_app_fallback_only_when_not_consumed_by_focused_widget() {
    const ROOT_KEY: u64 = 78_001;
    const TEXT_INPUT_KEY: u64 = 78_002;

    #[derive(Default)]
    struct FallbackState {
        fallback_texts: Vec<String>,
        observed_consumed_flags: Vec<bool>,
    }

    struct FallbackApp;

    impl Application for FallbackApp {
        type State = FallbackState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            FallbackState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Text { text } = event {
                state.fallback_texts.push(text);
                state.observed_consumed_flags.push(ctx.is_widget_consumed());
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(ROOT_KEY, |col| {
                col.text_input(TEXT_INPUT_KEY, TextInputDesc::text(""));
            });
        }
    }

    let mut rt = AppRuntime::new(FallbackApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    // 1. 无焦点控件时，AppEvent::Text 未被消费，应进入应用兜底且 is_widget_consumed() == false。
    rt.focus_node(None);
    let _ = rt.text("x");
    assert_eq!(rt.state().fallback_texts, vec!["x".to_owned()]);
    assert_eq!(rt.state().observed_consumed_flags, vec![false]);

    // 2. 聚焦 TextInputDesc 时，AppEvent::Text 被控件消费，不应再穿透至应用兜底。
    rt.focus_node(Some(TEXT_INPUT_KEY));
    let _ = rt.text("a");
    assert_eq!(rt.state().fallback_texts, vec!["x".to_owned()]);
    assert_eq!(rt.state().observed_consumed_flags, vec![false]);
    assert_eq!(
        rt.context().text_input_value(TEXT_INPUT_KEY).as_deref(),
        Some("a")
    );
}

#[test]
fn controlled_address_bar_delivers_app_event_text_to_host_reduce() {
    const ROOT_KEY: u64 = 78_101;
    const ADDR_KEY: u64 = 78_102;

    #[derive(Default)]
    struct AddrState {
        bar: unbound_widgets::AddressBarState,
        received_texts: Vec<String>,
    }

    struct AddrApp;

    impl Application for AddrApp {
        type State = AddrState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut bar = unbound_widgets::AddressBarState::default();
            bar.search_focused = true;
            AddrState {
                bar,
                received_texts: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Text { text } = event {
                state.received_texts.push(text);
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            let desc = unbound_widgets::AddressBarDesc::new(
                unbound_math::Rect::new(0.0, 0.0, 600.0, 36.0),
                Vec::new(),
            );
            view.column(ROOT_KEY, |col| {
                col.address_bar(ADDR_KEY, desc, &state.bar);
            });
        }
    }

    let mut rt = AppRuntime::new(AddrApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(ADDR_KEY));
    let _ = rt.text("report");
    assert_eq!(rt.state().received_texts, vec!["report".to_owned()]);
}

#[test]
fn non_blocking_window_content_overlay_delivers_space_arrow_enter_to_app() {
    use unbound_app::WindowContentOverlayDesc;
    use unbound_app::prelude::RawNodeDesc;
    use unbound_math::Rect;

    const WORKSPACE_ITEM_KEY: u64 = 78_202;
    const OVERLAY_SLOT_KEY: u64 = 78_203;
    const OVERLAY_BODY_KEY: u64 = 78_204;

    #[derive(Default)]
    struct OverlayKeyState {
        overlay_open: bool,
        received_keys: Vec<AppKey>,
    }

    struct OverlayKeyApp;

    impl Application for OverlayKeyApp {
        type State = OverlayKeyState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            OverlayKeyState {
                overlay_open: true,
                received_keys: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Key {
                key, pressed: true, ..
            } = event
            {
                state.received_keys.push(key);
                if key == AppKey::Space {
                    state.overlay_open = false;
                }
                return EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT).stop();
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            if state.overlay_open {
                let desc = WindowContentOverlayDesc::new(OVERLAY_SLOT_KEY)
                    .full_window()
                    .opaque_occludes_background(true)
                    .escape_dismissible(false);
                let _ = view.window_content_overlay(desc, |ov, bounds: Rect| {
                    let body = RawNodeDesc::container().bounds(
                        0.0,
                        0.0,
                        bounds.width().max(1.0),
                        bounds.height().max(1.0),
                    );
                    ov.container(OVERLAY_BODY_KEY, body, |_| {});
                });
            }
            view.workspace_content(|ws| {
                let item = RawNodeDesc::container().bounds(16.0, 48.0, 120.0, 32.0);
                ws.container(WORKSPACE_ITEM_KEY, item, |_| {});
            });
        }
    }

    let mut rt = AppRuntime::new(OverlayKeyApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    // 焦点仍停留在被遮挡工作区项上时，非阻断 WindowOverlay 不应触发 OverlaySession 吞没方向键、Enter 与 Space。
    rt.focus_node(Some(WORKSPACE_ITEM_KEY));
    let _ = rt.frame(1.0 / 60.0);

    let _ = rt.dispatch_desktop_key_input(AppKey::Right, true, Modifiers::default(), false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Enter, true, Modifiers::default(), false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Space, true, Modifiers::default(), false);
    let _ = rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.state().received_keys,
        vec![AppKey::Right, AppKey::Enter, AppKey::Space],
        "non-blocking WindowContentOverlay must allow Right/Enter/Space to reach Application::reduce"
    );
    assert!(
        !rt.state().overlay_open,
        "pressing Space while non-blocking WindowContentOverlay is active must close the overlay"
    );
}
