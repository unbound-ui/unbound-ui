//! 统一输入路由四级单向有序仲裁管线与 `AppEvent::Text` 兜底过滤集成测试（ADR-0163）。

use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
    ViewBuilder,
};
use unbound_input::{
    InputRoutingDecision, InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage,
    RoutedKeyKind,
};
use unbound_math::Vec2;
use unbound_widgets::TextInputDesc;

#[test]
fn four_stage_routing_pipeline_enforces_strict_precedence() {
    assert_eq!(
        InputRoutingStage::ALL,
        [
            InputRoutingStage::ModalTrap,
            InputRoutingStage::OverlayLayer,
            InputRoutingStage::TextInputCapture,
            InputRoutingStage::ShortcutScope,
        ]
    );

    // ModalTrap 自动捕获 Tab / Esc，阻断穿透至浮层、文本输入或作用域快捷键。
    let all_active = InputRoutingSnapshot {
        modal_trap_active: true,
        modal_absorbs_escape: true,
        overlay_layer_active: true,
        overlay_escape_dismissible: true,
        ime_preedit_active: true,
        text_input_focused: true,
        shortcut_scope_active: true,
        shortcut_exempt_in_text_input: true,
    };
    assert_eq!(
        InputRoutingPipeline::arbitrate(&all_active, RoutedKeyKind::Tab),
        InputRoutingDecision::ModalTrap
    );
    assert_eq!(
        InputRoutingPipeline::arbitrate(&all_active, RoutedKeyKind::Escape),
        InputRoutingDecision::ModalTrap
    );

    // 无模态时 OverlayLayer 优先拦截 Tab 与可轻退 Esc。
    let overlay_only = InputRoutingSnapshot {
        modal_trap_active: false,
        ..all_active
    };
    assert_eq!(
        InputRoutingPipeline::arbitrate(&overlay_only, RoutedKeyKind::Tab),
        InputRoutingDecision::OverlayLayer
    );
    assert_eq!(
        InputRoutingPipeline::arbitrate(&overlay_only, RoutedKeyKind::Escape),
        InputRoutingDecision::OverlayLayer
    );

    // 文本输入聚焦态阻断非豁免快捷键，仅允许显式豁免快捷键进入 ShortcutScope。
    let text_focus = InputRoutingSnapshot {
        text_input_focused: true,
        shortcut_scope_active: true,
        shortcut_exempt_in_text_input: false,
        ..InputRoutingSnapshot::default()
    };
    assert_eq!(
        InputRoutingPipeline::arbitrate(&text_focus, RoutedKeyKind::ShortcutChord),
        InputRoutingDecision::TextInputCapture
    );
    let exempt = InputRoutingSnapshot {
        shortcut_exempt_in_text_input: true,
        ..text_focus
    };
    assert_eq!(
        InputRoutingPipeline::arbitrate(&exempt, RoutedKeyKind::ShortcutChord),
        InputRoutingDecision::ShortcutScope
    );

    // AppEvent::Text 兜底过滤纯函数契约。
    assert!(InputRoutingPipeline::should_deliver_text_to_app_fallback(
        false
    ));
    assert!(!InputRoutingPipeline::should_deliver_text_to_app_fallback(
        true
    ));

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
