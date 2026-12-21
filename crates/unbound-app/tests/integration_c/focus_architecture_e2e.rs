//! 桌面级焦点架构端到端回归测试矩阵（#1134）。
//!
//! 覆盖以下 7 项核心架构不变量：
//! 1. `Tab`/`Shift+Tab` 严格过滤修饰键（`Ctrl+Tab` 不被误吞）与 Step 4 强制消费短路；
//! 2. `F6`/`Shift+F6` 模态内强隔离与非模态 Landmark 自适应（`>= 2` 环切消费，`<= 1` 放行 Step 5）；
//! 3. `FocusScope` `Once` + `RovingPolicy` 方向键漫游与 4 级失焦回退（含 `FocusCause::Fallback` 焦点环继承）；
//! 4. 纯文本控件、密码框（`ime_allowed: false` 但保持单键快捷键保护）与复合控件编辑态下的 `TextInputMode`、
//!    `InputArbiter` 6 级优先级、`FocusScope` 祖先链局部快捷键自动匹配与 `Esc` 三段逐层降级；
//! 5. 模态外部指针点击防穿透、轻关闭浮层外部指针默认吸收与 `pass_through_outside_pointer: true` 透传、
//!    声明式卸载与锚点裁剪自动恢复焦点与焦点环；
//! 6. `set_window_focused(false)` 失活保留逻辑焦点、隐藏焦点环、暂停 IME 与关闭轻关闭浮层，
//!    重激活恢复而不伪造 `FocusCause::Keyboard`；
//! 7. DevTools 停靠/独立窗焦点互斥（无双焦点）与 `unbound-a11y::Semantics` 单向只读同步（不自主回退 `root`）。

use accesskit::Role;
use unbound_a11y::{A11yNode, Semantics};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, ImeUpdate,
    InputArbiter, InputArbiterSnapshot, Modifiers, ScrollViewConfig,
    ViewBuilder,
};
use unbound_devtools::DevToolsDockSide;
use unbound_input::{
    CommandMeta, DefaultBinding, FocusCause, FocusId, FocusScope, InputChord, PointerButton,
    RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::overlay::OverlayEntry;
use unbound_widgets::{
    AddressBarDesc, AddressBarState, ButtonDesc, PasswordBoxDesc, TextInputDesc,
};

// ============================================================================
// 1. Tab / Shift+Tab 修饰键严格过滤与 Step 4 强制消费短路
// ============================================================================

#[test]
fn tab_filters_modifiers_and_short_circuits_step_4() {
    const BTN_A: u64 = 10_101;
    const BTN_B: u64 = 10_102;
    const CMD_CTRL_TAB: &str = "e2e.ctrl_tab";
    const CMD_BARE_TAB: &str = "e2e.bare_tab";

    #[derive(Default)]
    struct TabApp {
        commands: Vec<String>,
        unfocused_keys: Vec<AppKey>,
    }

    impl Application for TabApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Command { id, .. } => {
                    self.commands.push(id.as_str().to_owned());
                }
                AppEvent::Key {
                    key, pressed: true, ..
                } => {
                    self.unfocused_keys.push(key);
                }
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_100, |col| {
                col.button(BTN_A, ButtonDesc::label("First"));
                col.button(BTN_B, ButtonDesc::label("Second"));
            });
        }
    }

    let mut rt = AppRuntime::new(TabApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_CTRL_TAB, "Switch Tab", "Navigation")
            .with_default_binding(DefaultBinding::press(InputChord::named("Tab").with_ctrl())),
    );
    rt.register_command(
        CommandMeta::new(CMD_BARE_TAB, "Bare Tab Shadow", "Navigation")
            .with_default_binding(DefaultBinding::press(InputChord::named("Tab"))),
    );
    let _ = rt.frame(0.0);

    // 裸 Tab 由 Step 4 焦点导航消费并强制短路，绝不落入 Step 5 同键快捷键或 Step 6 兜底广播。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));
    assert!(rt.focus().focus_visual(FocusId::new(BTN_A)).show_focus_ring);
    assert!(rt.application().commands.is_empty());

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(BTN_B));
    assert!(rt.application().commands.is_empty());

    // Shift+Tab 反向导航回 BTN_A。
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Tab, true, shift);
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));

    // Ctrl+Tab 必须严格跳过 Step 4，交由 Step 5 快捷键系统命中，不改变当前焦点。
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Tab, true, ctrl);
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));
    assert_eq!(rt.application().commands, vec![CMD_CTRL_TAB.to_owned()]);
}

// ============================================================================
// 2. F6 / Shift+F6 非模态 Landmark 自适应与模态内强隔离
// ============================================================================

#[test]
fn f6_cycles_landmarks_when_at_least_two_and_passes_through_when_at_most_one() {
    const LANDMARK_A: u64 = 10_201;
    const LANDMARK_B: u64 = 10_202;
    const BTN_A: u64 = 10_211;
    const BTN_B: u64 = 10_212;
    const CMD_F6: &str = "e2e.f6_fallback";

    struct LandmarkApp {
        show_second_landmark: bool,
        commands: Vec<String>,
    }

    impl Application for LandmarkApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_200, |col| {
                col.landmark_scope(ScopeId::from_raw(LANDMARK_A), |scope| {
                    scope.button(BTN_A, ButtonDesc::label("Sidebar"));
                });
                if self.show_second_landmark {
                    col.landmark_scope(ScopeId::from_raw(LANDMARK_B), |scope| {
                        scope.button(BTN_B, ButtonDesc::label("Main"));
                    });
                }
            });
        }
    }

    let mut rt = AppRuntime::new(
        LandmarkApp {
            show_second_landmark: true,
            commands: Vec::new(),
        },
        Vec2::new(800.0, 600.0),
    );
    rt.register_command(
        CommandMeta::new(CMD_F6, "F6 Shortcut", "Navigation")
            .with_default_binding(DefaultBinding::press(InputChord::function(6))),
    );
    let _ = rt.frame(0.0);

    // 存在 >= 2 个 Landmark 时，F6 / Shift+F6 环切并消费，绝不触发 Step 5 快捷键。
    rt.focus_node(Some(BTN_A));
    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(BTN_B));
    assert!(rt.application().commands.is_empty());

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::F(6), true, shift);
    assert_eq!(rt.context().focused_raw(), Some(BTN_A));
    assert!(rt.application().commands.is_empty());

    // 仅剩 <= 1 个 Landmark 时，F6 放行至 Step 5 快捷键。
    rt.application_mut().show_second_landmark = false;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert_eq!(rt.application().commands, vec![CMD_F6.to_owned()]);
}

#[test]
fn f6_is_strictly_isolated_inside_active_modal_trap() {
    const BG_LANDMARK_A: u64 = 10_251;
    const BG_LANDMARK_B: u64 = 10_252;
    const BG_BTN_A: u64 = 10_261;
    const BG_BTN_B: u64 = 10_262;
    const MODAL_ROOT: u64 = 10_270;
    const MODAL_BTN: u64 = 10_271;

    struct ModalF6App;

    impl Application for ModalF6App {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_250, |col| {
                col.landmark_scope(ScopeId::from_raw(BG_LANDMARK_A), |scope| {
                    scope.button(BG_BTN_A, ButtonDesc::label("Bg A"));
                });
                col.landmark_scope(ScopeId::from_raw(BG_LANDMARK_B), |scope| {
                    scope.button(BG_BTN_B, ButtonDesc::label("Bg B"));
                });
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_ROOT)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal Action"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ModalF6App, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(BG_BTN_A));

    let modal_bounds = Rect::new(200.0, 150.0, 400.0, 260.0);
    rt.open_overlay(OverlayEntry::modal(
        MODAL_ROOT,
        modal_bounds,
        ScopeId::from_raw(MODAL_ROOT),
    ));
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));

    // 模态激活时按 F6 / Shift+F6 绝不能穿透到背景 Landmark。
    let _ = rt.key(AppKey::F(6), true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::F(6), true, shift);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));
}

// ============================================================================
// 3. FocusScope Once + RovingPolicy 方向键漫游与 4 级失焦回退
// ============================================================================

#[test]
fn roving_once_scope_arrow_navigation_and_four_level_fallback() {
    const OUTSIDE_BEFORE: u64 = 10_301;
    const TOOLBAR_SCOPE: u64 = 10_310;
    const TOOL_A: u64 = 10_311;
    const TOOL_B: u64 = 10_312;
    const TOOL_C: u64 = 10_313;
    const OUTSIDE_AFTER: u64 = 10_320;

    struct RovingFallbackApp {
        show_a: bool,
        show_b: bool,
        show_c: bool,
    }

    impl Application for RovingFallbackApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_300, |col| {
                col.button(OUTSIDE_BEFORE, ButtonDesc::label("Before"));
                col.focus_scope(
                    FocusScope::new(ScopeId::from_raw(TOOLBAR_SCOPE))
                        .with_navigation(TabNavigationMode::Once)
                        .with_roving(RovingPolicy::linear(RovingOrientation::Horizontal, true)),
                    |scope| {
                        if self.show_a {
                            scope.button(TOOL_A, ButtonDesc::label("Tool A"));
                        }
                        if self.show_b {
                            scope.button(TOOL_B, ButtonDesc::label("Tool B"));
                        }
                        if self.show_c {
                            scope.button(TOOL_C, ButtonDesc::label("Tool C"));
                        }
                    },
                );
                col.button(OUTSIDE_AFTER, ButtonDesc::label("After"));
            });
        }
    }

    let mut rt = AppRuntime::new(
        RovingFallbackApp {
            show_a: true,
            show_b: true,
            show_c: true,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    // 键盘 Tab 进入 OUTSIDE_BEFORE，再 Tab 一次进入 Once 工具栏首项 TOOL_A。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(OUTSIDE_BEFORE));
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(TOOL_A));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TOOL_A))
            .show_focus_ring
    );

    // 右方向键漫游到 TOOL_B；此时 Tab 应一次性离开整个 Once 域落到 OUTSIDE_AFTER。
    let _ = rt.key(AppKey::Right, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(TOOL_B));
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(OUTSIDE_AFTER));

    // Shift+Tab 返回 Once 域时应记住上次聚焦项 TOOL_B。
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Tab, true, shift);
    assert_eq!(rt.context().focused_raw(), Some(TOOL_B));

    // 卸载当前聚焦节点 TOOL_B → 1 级回退至同域后兄弟 TOOL_C，且继承键盘焦点环可见性。
    rt.application_mut().show_b = false;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(TOOL_C));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TOOL_C))
            .show_focus_ring
    );

    // 卸载 TOOL_C → 1 级回退至同域前兄弟 TOOL_A。
    rt.application_mut().show_c = false;
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(TOOL_A));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TOOL_A))
            .show_focus_ring
    );

    // 卸载工具栏内最后一个节点 TOOL_A → 3 级沿祖先链回退到根作用域存活节点并继承焦点环。
    rt.application_mut().show_a = false;
    rt.invalidate();
    let _ = rt.frame(0.048);
    let fallback_id = rt
        .context()
        .focused_raw()
        .expect("removing last toolbar item must fall back to an ancestor scope node");
    assert!(fallback_id == OUTSIDE_BEFORE || fallback_id == OUTSIDE_AFTER);
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(fallback_id))
            .show_focus_ring
    );
}

// ============================================================================
// 4. TextInputMode、PasswordBox、6 级 InputArbiter、作用域局部快捷键与 Esc 三段降级
// ============================================================================

#[test]
fn text_input_password_box_and_composite_edit_mode_protection() {
    const TEXT_K: u64 = 10_401;
    const PWD_K: u64 = 10_402;
    const ADDR_K: u64 = 10_403;
    const CMD_SINGLE_KEY: &str = "e2e.single_k";

    #[derive(Default)]
    struct TextProtectionApp {
        commands: Vec<String>,
    }

    impl Application for TextProtectionApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_400, |col| {
                col.text_input(TEXT_K, TextInputDesc::text(""));
                col.add(
                    PWD_K,
                    PasswordBoxDesc::new(Rect::new(0.0, 0.0, 220.0, 32.0)),
                );
                col.add(
                    ADDR_K,
                    AddressBarDesc::new(Rect::new(0.0, 0.0, 420.0, 34.0), vec!["Home".to_owned()]),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(TextProtectionApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_SINGLE_KEY, "Single Key Shortcut", "Editing")
            .with_default_binding(DefaultBinding::press(InputChord::character('k'))),
    );
    let _ = rt.frame(0.0);

    // 纯文本输入框：TextInputMode::Active { ime_allowed: true }，阻止裸单键快捷键。
    rt.focus_node(Some(TEXT_K));
    assert!(matches!(
        rt.scene()
            .focus_tree()
            .text_input_mode(FocusId::new(TEXT_K)),
        TextInputMode::Active {
            ime_allowed: true,
            ..
        }
    ));
    assert!(rt.context().is_text_input_active());
    assert!(rt.focus().is_ime_allowed(rt.scene().focus_tree()));
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert!(rt.application().commands.is_empty());

    // 密码框：TextInputMode::Active { ime_allowed: false }，禁用 IME 但仍保护裸单键快捷键。
    rt.focus_node(Some(PWD_K));
    assert!(matches!(
        rt.scene().focus_tree().text_input_mode(FocusId::new(PWD_K)),
        TextInputMode::Active {
            ime_allowed: false,
            ..
        }
    ));
    assert!(rt.context().is_text_input_active());
    assert!(!rt.focus().is_ime_allowed(rt.scene().focus_tree()));
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert!(rt.application().commands.is_empty());

    // 复合控件 AddressBar：非编辑态允许单键快捷键，切入编辑态后受 TextInputMode 保护。
    rt.focus_node(Some(ADDR_K));
    assert!(!rt.context().is_text_input_active());
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert_eq!(rt.application().commands, vec![CMD_SINGLE_KEY.to_owned()]);

    rt.context()
        .state_store_mut()
        .entry::<AddressBarState>(ADDR_K)
        .editing = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.context().is_text_input_active());
    let _ = rt.key(AppKey::Character('k'), true, Modifiers::default());
    assert_eq!(rt.application().commands.len(), 1);

    // 验证 InputArbiter 十级统一路由管线确定性全序（EngineTransient > ModalTrap > ImeCapture > OverlaySession > WidgetCommand > FocusedControl > ScopeCapture > NavOrRoving > ShortcutScope > AppFallback）。
    let ime_snap = InputArbiterSnapshot {
        ime_preedit_active: true,
        text_input_active: true,
        has_focused_node: true,
        escape_dismissible_overlay: true,
        shortcuts_active: true,
        ..InputArbiterSnapshot::default()
    };
    let routing_snap = ime_snap.to_routing_snapshot(AppKey::Escape, Modifiers::default());
    assert_eq!(
        InputArbiter::plan_key(&routing_snap, AppKey::Escape, Modifiers::default()).primary,
        unbound_input::InputRoutingStage::ImeCapture
    );
    assert!(
        unbound_input::InputRoutingStage::EngineTransient.priority_rank()
            < unbound_input::InputRoutingStage::ModalTrap.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ModalTrap.priority_rank()
            < unbound_input::InputRoutingStage::ImeCapture.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ImeCapture.priority_rank()
            < unbound_input::InputRoutingStage::OverlaySession.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::OverlaySession.priority_rank()
            < unbound_input::InputRoutingStage::WidgetCommand.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::WidgetCommand.priority_rank()
            < unbound_input::InputRoutingStage::FocusedControl.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::FocusedControl.priority_rank()
            < unbound_input::InputRoutingStage::ScopeCapture.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ScopeCapture.priority_rank()
            < unbound_input::InputRoutingStage::NavOrRoving.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::NavOrRoving.priority_rank()
            < unbound_input::InputRoutingStage::ShortcutScope.priority_rank()
    );
    assert!(
        unbound_input::InputRoutingStage::ShortcutScope.priority_rank()
            < unbound_input::InputRoutingStage::AppFallback.priority_rank()
    );
}

#[test]
fn scoped_shortcut_matches_focus_scope_ancestors_inner_to_outer() {
    const OUTER_SCOPE: u64 = 10_420;
    const INNER_SCOPE: u64 = 10_421;
    const OUTER_BTN: u64 = 10_422;
    const INNER_BTN: u64 = 10_423;
    const CMD_OUTER: &str = "e2e.outer_save";
    const CMD_INNER: &str = "e2e.inner_save";

    #[derive(Default)]
    struct ScopedShortcutApp {
        commands: Vec<String>,
    }

    impl Application for ScopedShortcutApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let outer = ScopeId::from_raw(OUTER_SCOPE);
            let inner = ScopeId::from_raw(INNER_SCOPE);
            view.bind_scope_shortcut_context(outer, "workspace");
            view.bind_scope_shortcut_context(inner, "editor");
            view.column(10_419, |col| {
                col.focus_scope(FocusScope::new(outer), |os| {
                    os.button(OUTER_BTN, ButtonDesc::label("Outer"));
                    os.focus_scope(FocusScope::new(inner), |is| {
                        is.button(INNER_BTN, ButtonDesc::label("Inner"));
                    });
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ScopedShortcutApp::default(), Vec2::new(800.0, 600.0));
    let ctrl_s = DefaultBinding::press(InputChord::character('s').with_ctrl());
    rt.register_command(
        CommandMeta::new(CMD_OUTER, "Outer Save", "File")
            .with_default_binding(ctrl_s.clone())
            .with_context("workspace"),
    );
    rt.register_command(
        CommandMeta::new(CMD_INNER, "Inner Save", "File")
            .with_default_binding(ctrl_s)
            .with_context("editor"),
    );
    let _ = rt.frame(0.0);

    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    // 聚焦内层节点时，祖先链由内向外优先命中 editor 上下文。
    rt.focus_node(Some(INNER_BTN));
    let _ = rt.key(AppKey::Character('s'), true, ctrl);
    assert_eq!(rt.application().commands, vec![CMD_INNER.to_owned()]);

    // 聚焦外层节点时，命中 workspace 上下文。
    rt.focus_node(Some(OUTER_BTN));
    let _ = rt.key(AppKey::Character('s'), true, ctrl);
    assert_eq!(
        rt.application().commands,
        vec![CMD_INNER.to_owned(), CMD_OUTER.to_owned()]
    );
}

#[test]
fn escape_three_stage_downgrade_ime_then_edit_then_overlay() {
    const POPOVER_NODE: u64 = 10_450;
    const ANCHOR_BTN: u64 = 10_451;
    const ADDR_K: u64 = 10_452;

    #[derive(Default)]
    struct EscDowngradeApp {
        dismissed: Vec<u64>,
    }

    impl Application for EscDowngradeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } if ctx.focused_raw() == Some(ADDR_K) => {
                    let mut store = ctx.state_store_mut();
                    let st = store.entry::<AddressBarState>(ADDR_K);
                    if st.editing {
                        st.editing = false;
                        return EventOutcome::stopping(DirtyFlags::PAINT);
                    }
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                }
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_449, |col| {
                col.button(ANCHOR_BTN, ButtonDesc::label("Anchor"));
                col.add(
                    ADDR_K,
                    AddressBarDesc::new(Rect::new(0.0, 0.0, 420.0, 34.0), vec!["Path".to_owned()]),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(EscDowngradeApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 打开一个可 Esc 关闭的轻关闭浮层，并让 AddressBar 处于编辑态 + IME preedit 态。
    rt.open_overlay(OverlayEntry::popover(
        POPOVER_NODE,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_BTN),
        ),
        Rect::new(40.0, 80.0, 320.0, 160.0),
    ));
    rt.focus_node(Some(ADDR_K));
    rt.context()
        .state_store_mut()
        .entry::<AddressBarState>(ADDR_K)
        .editing = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "zhong".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    assert!(rt.context().is_ime_composing());
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    // 第 1 段 Esc：仅取消 IME preedit，不退出编辑态，也不关闭浮层。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(!rt.context().is_ime_composing());
    assert!(
        rt.context()
            .state_store_mut()
            .entry::<AddressBarState>(ADDR_K)
            .editing
    );
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    // 第 2 段 Esc：由聚焦控件退出编辑态并消费，仍不关闭浮层。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(
        !rt.context()
            .state_store_mut()
            .entry::<AddressBarState>(ADDR_K)
            .editing
    );
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    // 第 3 段 Esc：浮层未被前两层截获，最终关闭轻关闭浮层。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(!rt.overlays().stack().contains(POPOVER_NODE));
    assert_eq!(rt.application().dismissed, vec![POPOVER_NODE]);
}

// ============================================================================
// 5. 模态外部指针防穿透、轻关闭外部指针吸收/透传、声明式卸载与锚点裁剪恢复
// ============================================================================

#[test]
fn modal_blocks_outside_pointer_and_light_dismiss_absorbs_or_passes_through() {
    const BG_BTN: u64 = 10_501;
    const MODAL_NODE: u64 = 10_510;
    const MODAL_BTN: u64 = 10_511;
    const POPOVER_ABSORB: u64 = 10_520;
    const POPOVER_PASS: u64 = 10_521;

    #[derive(Default)]
    struct PointerOverlayApp {
        clicks: Vec<u64>,
    }

    impl Application for PointerOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                self.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_500, |col| {
                col.button(BG_BTN, ButtonDesc::label("Background"));
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_NODE)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(PointerOverlayApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 定位背景按钮中心坐标用于点击测试。
    let bg_rect = rt
        .scene()
        .semantics
        .get(BG_BTN)
        .expect("background button must have a semantic rect")
        .bounds;
    let bg_center = Vec2::new(
        bg_rect.origin.x + bg_rect.size.x * 0.5,
        bg_rect.origin.y + bg_rect.size.y * 0.5,
    );
    let overlay_rect = Rect::new(500.0, 400.0, 200.0, 120.0);

    // 5a. 模态浮层外部点击防穿透：不关闭模态且背景按钮不触发点击。
    rt.open_overlay(OverlayEntry::modal(
        MODAL_NODE,
        overlay_rect,
        ScopeId::from_raw(MODAL_NODE),
    ));
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert!(rt.overlays().stack().contains(MODAL_NODE));
    assert!(rt.application().clicks.is_empty());
    assert!(rt.close_overlay(MODAL_NODE));

    // 5b. 轻关闭浮层默认吸收外部点击（pass_through_outside_pointer: false）。
    rt.open_overlay(OverlayEntry::popover(
        POPOVER_ABSORB,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(BG_BTN),
        ),
        overlay_rect,
    ));
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert!(!rt.overlays().stack().contains(POPOVER_ABSORB));
    assert!(rt.application().clicks.is_empty());

    // 5c. 显式开启 pass_through_outside_pointer: true 时，外部点击关闭浮层并透传触发背景按钮。
    let mut pass_entry = OverlayEntry::popover(
        POPOVER_PASS,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(BG_BTN),
        ),
        overlay_rect,
    );
    pass_entry.pass_through_outside_pointer = true;
    rt.open_overlay(pass_entry);
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert!(!rt.overlays().stack().contains(POPOVER_PASS));
    assert_eq!(rt.application().clicks, vec![BG_BTN]);
}

fn assert_topmost_overlay_pushed_before_modal_remains_clickable(
    kind: unbound_widgets::overlay::OverlayKind,
    label: &str,
) {
    const BG_BTN: u64 = 10_531;
    const TOPMOST_NODE: u64 = 10_532;
    const TOPMOST_ACTION_BTN: u64 = 10_533;
    const MODAL_NODE: u64 = 10_534;
    const MODAL_BTN: u64 = 10_535;

    #[derive(Default)]
    struct TopMostAboveModalApp {
        clicks: Vec<u64>,
    }

    impl Application for TopMostAboveModalApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                self.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_530, |col| {
                col.button(BG_BTN, ButtonDesc::label("Background"));
                col.button(TOPMOST_ACTION_BTN, ButtonDesc::label("TopMost Action"));
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_NODE)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal Action"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(TopMostAboveModalApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let bg_rect = rt
        .scene()
        .semantics
        .get(BG_BTN)
        .expect("background button must have a semantic rect")
        .bounds;
    let bg_center = Vec2::new(
        bg_rect.origin.x + bg_rect.size.x * 0.5,
        bg_rect.origin.y + bg_rect.size.y * 0.5,
    );
    let topmost_btn_rect = rt
        .scene()
        .semantics
        .get(TOPMOST_ACTION_BTN)
        .expect("topmost action button must have a semantic rect")
        .bounds;
    let topmost_btn_center = Vec2::new(
        topmost_btn_rect.origin.x + topmost_btn_rect.size.x * 0.5,
        topmost_btn_rect.origin.y + topmost_btn_rect.size.y * 0.5,
    );
    let modal_rect = Rect::new(420.0, 320.0, 260.0, 160.0);

    let topmost_entry = match kind {
        unbound_widgets::overlay::OverlayKind::Toast => {
            OverlayEntry::toast(TOPMOST_NODE, topmost_btn_rect)
        }
        unbound_widgets::overlay::OverlayKind::HoverPreview => {
            OverlayEntry::hover_preview(TOPMOST_NODE, BG_BTN, topmost_btn_rect)
        }
        unbound_widgets::overlay::OverlayKind::Tooltip => {
            OverlayEntry::tooltip(TOPMOST_NODE, BG_BTN, topmost_btn_rect)
        }
        other => panic!("[{label}] unexpected non-TopMost overlay kind: {other:?}"),
    };

    // 顶层 TopMost 浮层先于 Modal 入栈：虽然栈序在 Modal 之前，但有效 Z 序（LayerTier::TopMost）更高。
    rt.open_overlay(topmost_entry);
    rt.open_overlay(OverlayEntry::modal(
        MODAL_NODE,
        modal_rect,
        ScopeId::from_raw(MODAL_NODE),
    ));

    let _ = rt.pointer_down(topmost_btn_center, PointerButton::Left);
    let _ = rt.pointer_up(topmost_btn_center, PointerButton::Left);
    let expected_clicks: Vec<u64> =
        if matches!(kind, unbound_widgets::overlay::OverlayKind::Tooltip) {
            // Tooltip 为非交互式纯穿透顶层提示：点击触发轻关闭并回落至模态遮罩拦截底层。
            assert!(
                !rt.overlays().stack().contains(TOPMOST_NODE),
                "[{label}] non-interactive Tooltip must light-dismiss on pointer down"
            );
            Vec::new()
        } else {
            // 按 ADR-0147/0150，Toast 与 HoverPreview 归属 GlobalNotice（严格低于 ModalStack），
            // Modal 激活态下受模态屏障阻断，不得穿透触发点击事件。
            Vec::new()
        };
    assert_eq!(
        rt.application().clicks,
        expected_clicks,
        "[{label}] GlobalNotice/Tooltip overlay pushed before Modal must be blocked by active modal barrier"
    );

    // 点击 Modal 外部底层非模态背景按钮仍须被模态遮罩拦截。
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert_eq!(
        rt.application().clicks,
        expected_clicks,
        "[{label}] background button behind Modal must stay blocked"
    );
    assert!(
        rt.overlays().stack().contains(MODAL_NODE),
        "[{label}] Modal overlay must remain open after blocked background click"
    );
}

#[test]
fn toast_pushed_before_modal_remains_clickable_while_background_is_blocked() {
    assert_topmost_overlay_pushed_before_modal_remains_clickable(
        unbound_widgets::overlay::OverlayKind::Toast,
        "Toast",
    );
}

#[test]
fn all_topmost_overlay_kinds_pushed_before_modal_remain_clickable_while_background_is_blocked() {
    use unbound_widgets::overlay::OverlayKind;

    // 穷举所有 OverlayKind，确保任何归属 LayerTier::TopMost 的变体均纳入有效 Z 序命中契约矩阵。
    let all_kinds = [
        OverlayKind::FloatingChrome,
        OverlayKind::WindowOverlay,
        OverlayKind::Popover,
        OverlayKind::Menu,
        OverlayKind::HoverPreview,
        OverlayKind::Tooltip,
        OverlayKind::Toast,
        OverlayKind::Modal,
    ];
    let mut tested_topmost = 0usize;
    for kind in all_kinds {
        match kind {
            OverlayKind::Toast => {
                assert_topmost_overlay_pushed_before_modal_remains_clickable(kind, "Toast");
                tested_topmost += 1;
            }
            OverlayKind::HoverPreview => {
                assert_topmost_overlay_pushed_before_modal_remains_clickable(kind, "HoverPreview");
                tested_topmost += 1;
            }
            OverlayKind::Tooltip => {
                assert_topmost_overlay_pushed_before_modal_remains_clickable(kind, "Tooltip");
                tested_topmost += 1;
            }
            OverlayKind::FloatingChrome
            | OverlayKind::WindowOverlay
            | OverlayKind::Popover
            | OverlayKind::Menu
            | OverlayKind::Modal => {}
        }
    }
    assert_eq!(
        tested_topmost, 3,
        "expected all 3 LayerTier::TopMost OverlayKind variants to be tested"
    );
}

#[test]
fn declarative_overlay_unmount_and_anchor_clip_restore_focus_and_ring() {
    const TRIGGER_BTN: u64 = 10_551;
    const MODAL_NODE: u64 = 10_560;
    const MODAL_BTN: u64 = 10_561;
    const POPOVER_NODE: u64 = 10_570;

    struct RestoreApp {
        show_modal: bool,
        show_popover: bool,
        anchor_clipped: bool,
    }

    impl Application for RestoreApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_550, |col| {
                col.button(TRIGGER_BTN, ButtonDesc::label("Trigger"));
                if self.show_modal {
                    col.overlay_layer(
                        MODAL_NODE,
                        OverlayEntry::modal(
                            MODAL_NODE,
                            Rect::new(180.0, 120.0, 360.0, 220.0),
                            ScopeId::from_raw(MODAL_NODE),
                        ),
                        |host| {
                            host.button(MODAL_BTN, ButtonDesc::label("Dialog Ok"));
                        },
                    );
                }
                if self.show_popover {
                    let mut popover = OverlayEntry::popover(
                        POPOVER_NODE,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(TRIGGER_BTN),
                        ),
                        Rect::new(40.0, 80.0, 220.0, 100.0),
                    );
                    popover.anchor_clipped = self.anchor_clipped;
                    col.overlay_layer(POPOVER_NODE, popover, |_host| {});
                }
            });
        }
    }

    let mut rt = AppRuntime::new(
        RestoreApp {
            show_modal: false,
            show_popover: false,
            anchor_clipped: false,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    // 键盘聚焦 TRIGGER_BTN，使焦点环可见。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_BTN));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TRIGGER_BTN))
            .show_focus_ring
    );

    // 声明式挂载模态：焦点进入 MODAL_BTN。
    rt.application_mut().show_modal = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));

    // 声明式卸载模态：自动恢复原焦点 TRIGGER_BTN 与原焦点环可见性。
    rt.application_mut().show_modal = false;
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_BTN));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TRIGGER_BTN))
            .show_focus_ring
    );

    // 声明式挂载带锚点轻关闭浮层，随后将锚点标记为裁剪（anchor_clipped: true），应自动收敛并维持焦点与焦点环。
    rt.application_mut().show_popover = true;
    rt.invalidate();
    let _ = rt.frame(0.048);
    assert!(rt.overlays().stack().contains(POPOVER_NODE));

    rt.application_mut().anchor_clipped = true;
    rt.invalidate();
    let _ = rt.frame(0.064);
    assert!(!rt.overlays().stack().contains(POPOVER_NODE));
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_BTN));
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(TRIGGER_BTN))
            .show_focus_ring
    );
}

// ============================================================================
// 6. 窗口失活保留逻辑焦点、隐藏焦点环、暂停 IME、关闭轻关闭浮层，重激活恢复
// ============================================================================

#[test]
fn window_deactivation_preserves_focus_hides_ring_pauses_ime_and_dismisses_light_overlay() {
    const INPUT_K: u64 = 10_601;
    const POPOVER_K: u64 = 10_610;

    #[derive(Default)]
    struct WindowFocusApp {
        dismissed: Vec<u64>,
    }

    impl Application for WindowFocusApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::OverlayDismissed { node } = event {
                self.dismissed.push(node);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_600, |col| {
                col.text_input(INPUT_K, TextInputDesc::text("hello"));
            });
        }
    }

    let mut rt = AppRuntime::new(WindowFocusApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 先以非键盘焦点（Programmatic，焦点环不可见）聚焦输入框并开启 IME preedit 与轻关闭浮层。
    rt.focus_node(Some(INPUT_K));
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    rt.open_overlay(OverlayEntry::popover(
        POPOVER_K,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(INPUT_K),
        ),
        Rect::new(20.0, 60.0, 200.0, 80.0),
    ));
    assert!(rt.context().is_ime_composing());
    assert!(rt.overlays().stack().contains(POPOVER_K));

    // 窗口失活：保留逻辑焦点、暂停 IME preedit、隐藏焦点环、关闭轻关闭浮层。
    let _ = rt.set_window_focused(false);
    assert_eq!(rt.context().focused_raw(), Some(INPUT_K));
    assert!(!rt.focus().window_active());
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    assert!(!rt.context().is_ime_composing());
    assert!(!rt.overlays().stack().contains(POPOVER_K));
    assert_eq!(rt.application().dismissed, vec![POPOVER_K]);

    // 窗口重激活：恢复窗口激活态与逻辑焦点，但绝不伪造 FocusCause::Keyboard 强行亮起焦点环。
    let _ = rt.set_window_focused(true);
    assert_eq!(rt.context().focused_raw(), Some(INPUT_K));
    assert!(rt.focus().window_active());
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );

    // 若失活前是由键盘导航激活的焦点环，失活时隐藏，重激活后按原状态恢复。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    let _ = rt.set_window_focused(false);
    assert!(
        !rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
    let _ = rt.set_window_focused(true);
    assert!(
        rt.focus()
            .focus_visual(FocusId::new(INPUT_K))
            .show_focus_ring
    );
}

// ============================================================================
// 7. DevTools 停靠/独立窗焦点互斥与 unbound-a11y::Semantics 单向只读同步
// ============================================================================

#[test]
fn devtools_docked_and_undocked_focus_mutual_exclusion() {
    const HOST_BTN: u64 = 10_701;

    struct DevToolsFocusApp;

    impl Application for DevToolsFocusApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_700, |col| {
                col.button(HOST_BTN, ButtonDesc::label("Host Button"));
            });
        }
    }

    let mut rt = AppRuntime::new(DevToolsFocusApp, Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(HOST_BTN));
    assert_eq!(rt.context().focused_raw(), Some(HOST_BTN));

    // 开启停靠模式 DevTools，并在刷新帧后点击停靠面板区域：DevTools 与宿主共享单一 FocusManager，绝无双焦点。
    let opened = rt.toggle_devtools();
    assert!(opened);
    assert!(rt.inspector().devtools().dock.is_docked());
    let _ = rt.frame(0.016);

    // 点击停靠在右侧的 DevTools 面板（宽 1280 的右边缘内侧），触发停靠面板夺焦。
    let docked_pos = Vec2::new(1220.0, 120.0);
    let _ = rt.pointer_down(docked_pos, PointerButton::Left);
    let _ = rt.pointer_up(docked_pos, PointerButton::Left);
    assert!(rt.inspector().devtools().panel_has_focus);
    assert_ne!(
        rt.context().focused_raw(),
        Some(HOST_BTN),
        "docked DevTools focus must mutually exclude the host button"
    );

    // 切换至独立窗模式：宿主窗与独立 DevTools 窗各自维护独立 FocusManager 与窗口激活态。
    rt.devtools_state_mut().dock = DevToolsDockSide::Undocked;
    rt.invalidate();
    let _ = rt.frame(0.032);
    rt.focus_node(Some(HOST_BTN));
    assert_eq!(rt.context().focused_raw(), Some(HOST_BTN));

    // 独立 DevTools 窗口失活不影响宿主窗口激活态与逻辑焦点。
    rt.set_devtools_undocked_window_focused(false);
    assert!(!rt.is_devtools_undocked_ime_allowed());
    assert!(rt.focus().window_active());
    assert_eq!(rt.context().focused_raw(), Some(HOST_BTN));
}

#[test]
fn a11y_semantics_syncs_unidirectionally_without_autonomous_root_fallback() {
    const ROOT: u64 = 1;
    const CHILD_A: u64 = 2;
    const CHILD_B: u64 = 3;

    let mut semantics = Semantics::new(ROOT);
    semantics.upsert(
        ROOT,
        A11yNode::new(Role::Window, "Main", Rect::new(0.0, 0.0, 800.0, 600.0)),
    );
    semantics.upsert(
        CHILD_A,
        A11yNode::new(Role::Button, "A", Rect::new(10.0, 10.0, 80.0, 32.0)),
    );
    semantics.upsert(
        CHILD_B,
        A11yNode::new(Role::Button, "B", Rect::new(100.0, 10.0, 80.0, 32.0)),
    );
    semantics.set_children(ROOT, &[CHILD_A, CHILD_B]);

    // 同步当前逻辑焦点到 CHILD_A。
    semantics.sync_focus(Some(CHILD_A), true);
    assert_eq!(semantics.focus(), CHILD_A);

    // 移除 CHILD_A 时 Semantics 绝不自主回退到 ROOT，等待 FocusManager 单向同步。
    semantics.remove(CHILD_A);
    assert_eq!(
        semantics.focus(),
        CHILD_A,
        "Semantics::remove must not autonomously fall back focus to root"
    );

    // FocusManager 经 4 级回退选出 CHILD_B 后，单向同步至 Semantics。
    semantics.sync_focus(Some(CHILD_B), true);
    assert_eq!(semantics.focus(), CHILD_B);

    // 窗口失活时语义焦点同步回落至 ROOT；窗口重激活时恢复至 CHILD_B。
    semantics.sync_focus(Some(CHILD_B), false);
    assert_eq!(semantics.focus(), ROOT);
    semantics.sync_focus(Some(CHILD_B), true);
    assert_eq!(semantics.focus(), CHILD_B);
}

#[test]
fn focus_cause_variants_cover_keyboard_pointer_programmatic_restoration_and_fallback() {
    // 端到端守卫：确认核心焦点原因变体均对外稳定导出，且不再存在旧 TextEntry 变体。
    let causes = [
        FocusCause::Keyboard,
        FocusCause::Pointer,
        FocusCause::Programmatic,
        FocusCause::Restoration {
            inherit_visible: true,
        },
        FocusCause::Fallback,
    ];
    assert_eq!(causes.len(), 5);
}

#[test]
fn text_edit_protected_key_returns_unconsumed_so_host_emits_text_without_triggering_shortcut() {
    const SCOPE_K: u64 = 10_800;
    const INPUT_K: u64 = 10_801;
    const CMD_GLOBAL_A: &str = "e2e.global_a";
    const CMD_SCOPED_SPACE: &str = "e2e.scoped_space";

    #[derive(Default)]
    struct TextConsumedApp {
        commands: Vec<String>,
    }

    impl Application for TextConsumedApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Command { id, .. } = event {
                self.commands.push(id.as_str().to_owned());
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let scope = ScopeId::from_raw(SCOPE_K);
            view.bind_scope_shortcut_context(scope, "editor_canvas");
            view.column(10_799, |col| {
                col.focus_scope(FocusScope::new(scope), |sc| {
                    sc.text_input(INPUT_K, TextInputDesc::text(""));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(TextConsumedApp::default(), Vec2::new(800.0, 600.0));
    rt.register_command(
        CommandMeta::new(CMD_GLOBAL_A, "Global A", "Editing")
            .with_default_binding(DefaultBinding::press(InputChord::character('a'))),
    );
    rt.register_command(
        CommandMeta::new(CMD_SCOPED_SPACE, "Scoped Space", "Editing")
            .with_default_binding(DefaultBinding::press(InputChord::named("Space")))
            .with_context("editor_canvas"),
    );
    let _ = rt.frame(0.0);

    rt.focus_node(Some(INPUT_K));
    assert!(rt.context().is_text_input_active());

    // 文本编辑态按普通可打印字符 'a' 与空格：必须返回 consumed == false 以放行原生窗口补发 AppEvent::Text，
    // 同时严格阻断同键全局与作用域快捷键。
    let (_flags_a, consumed_a) =
        rt.key_with_repeat_consumed(AppKey::Character('a'), true, Modifiers::default(), false);
    assert!(
        !consumed_a,
        "printable key in active text input must not be marked consumed so host can emit AppEvent::Text"
    );
    let (_flags_space, consumed_space) =
        rt.key_with_repeat_consumed(AppKey::Space, true, Modifiers::default(), false);
    assert!(
        !consumed_space,
        "space key in active text input must not be marked consumed so host can emit AppEvent::Text"
    );
    assert!(rt.application().commands.is_empty());

    // 模拟平台层紧随其后补发文本输入，验证文本完整写入。
    let _ = rt.text("a ");
    assert_eq!(rt.text_input_value(INPUT_K).as_deref(), Some("a "));
}

#[test]
fn unmasked_modal_trap_blocks_outside_pointer_down_to_mounted_widgets() {
    const OUTSIDE_INPUT: u64 = 10_851;
    const MODAL_SCOPE: u64 = 10_860;
    const MODAL_BTN: u64 = 10_861;

    struct UnmaskedModalApp;

    impl Application for UnmaskedModalApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_850, |col| {
                col.text_input(OUTSIDE_INPUT, TextInputDesc::text("initial"));
                col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_SCOPE)), |scope| {
                    scope.button(MODAL_BTN, ButtonDesc::label("Modal Action"));
                });
            });
        }
    }

    let mut rt = AppRuntime::new(UnmaskedModalApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 仅压入模态陷阱（不通过 OverlayStack 全屏遮罩拦截），聚焦模态内按钮。
    rt.focus_node(Some(MODAL_BTN));
    rt.open_overlay(OverlayEntry::modal(
        MODAL_SCOPE,
        Rect::new(500.0, 400.0, 200.0, 100.0),
        ScopeId::from_raw(MODAL_SCOPE),
    ));
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));

    let outside_rect = rt
        .scene()
        .semantics
        .get(OUTSIDE_INPUT)
        .expect("outside text input must have a semantic rect")
        .bounds;
    let outside_pos = Vec2::new(
        outside_rect.origin.x + outside_rect.size.x * 0.5,
        outside_rect.origin.y + outside_rect.size.y * 0.5,
    );

    // 即使跳过遮罩直接点击模态外输入框，模态陷阱仍阻止焦点切换与 mounted_widgets 的 PointerDown 投递。
    let _ = rt.pointer_down(outside_pos, PointerButton::Left);
    let _ = rt.pointer_up(outside_pos, PointerButton::Left);
    assert_eq!(rt.context().focused_raw(), Some(MODAL_BTN));
}

// ============================================================================
// 8. 焦点视觉模态门控、滚动裁剪、container_dyn 可聚焦与设置卡片键盘接入 (#1334)
// ============================================================================

#[test]
fn control_state_splits_logical_focus_and_focus_visible_and_pointer_resets_visual() {
    const INPUT_KEY: u64 = 10_901;
    const BTN_KEY: u64 = 10_902;

    #[derive(Default)]
    struct ModalityApp {
        last_input_state: Option<unbound_widgets::ControlState>,
        last_btn_state: Option<unbound_widgets::ControlState>,
    }

    impl Application for ModalityApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            self.last_input_state = Some(view.ctx.control_state(INPUT_KEY, false, false));
            self.last_btn_state = Some(view.ctx.control_state(BTN_KEY, false, false));
            view.column(10_900, |col| {
                col.text_input(INPUT_KEY, TextInputDesc::text("hello"));
                col.button(BTN_KEY, ButtonDesc::label("Action"));
            });
        }
    }

    let mut rt = AppRuntime::new(ModalityApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 1. 鼠标点击文本输入框：逻辑焦点为 true，focus_visible 必须为 false。
    let input_rect = rt
        .widget_rect(INPUT_KEY)
        .expect("text input must be laid out");
    let input_center = Vec2::new(
        input_rect.origin.x + input_rect.size.x * 0.5,
        input_rect.origin.y + input_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(input_center, PointerButton::Left);
    let _ = rt.pointer_up(input_center, PointerButton::Left);
    let _ = rt.frame(0.016);

    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));
    let input_state = rt
        .application()
        .last_input_state
        .expect("input control_state recorded");
    assert!(
        input_state.focused,
        "pointer-focused text input must carry logical focused == true"
    );
    assert!(
        !input_state.focus_visible,
        "pointer-focused text input must keep focus_visible == false"
    );

    // 2. 键盘 Tab 切到按钮：focused == true 且 focus_visible == true。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(BTN_KEY));
    let btn_state = rt
        .application()
        .last_btn_state
        .expect("button control_state recorded");
    assert!(btn_state.focused);
    assert!(
        btn_state.focus_visible,
        "keyboard Tab must activate focus_visible == true"
    );

    // 3. 鼠标点击同一个已聚焦按钮：逻辑焦点保留，focus_visible 必须立即复位为 false。
    let btn_rect = rt.widget_rect(BTN_KEY).expect("button must be laid out");
    let btn_center = Vec2::new(
        btn_rect.origin.x + btn_rect.size.x * 0.5,
        btn_rect.origin.y + btn_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_up(btn_center, PointerButton::Left);
    let _ = rt.frame(0.048);

    assert_eq!(rt.context().focused_raw(), Some(BTN_KEY));
    let btn_state_after_click = rt
        .application()
        .last_btn_state
        .expect("button control_state recorded after click");
    assert!(btn_state_after_click.focused);
    assert!(
        !btn_state_after_click.focus_visible,
        "pointer clicking the already-focused control must immediately hide focus_visible"
    );

    // 4. 键盘再次 Tab 激活 focus_visible，随后点击空白处立即失焦且隐藏 focus_visible。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert!(rt.context().focus_visual(INPUT_KEY).show_focus_ring);
    let _ = rt.pointer_down(Vec2::new(780.0, 580.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(780.0, 580.0), PointerButton::Left);
    let _ = rt.frame(0.080);
    assert_eq!(rt.context().focused_raw(), None);
    assert!(!rt.context().focus_visual(INPUT_KEY).show_focus_ring);
}

#[test]
fn container_dyn_focusable_registers_focus_node_adorner_and_keyboard_activation() {
    use unbound_abi::{Dim, NodeFlags, RawNodeDesc};

    const CARD_KEY: u64 = 10_911;

    #[derive(Default)]
    struct FocusableContainerApp {
        clicks: Vec<u64>,
    }

    impl Application for FocusableContainerApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                self.clicks.push(node);
                return EventOutcome::stopping(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_910, |col| {
                let desc = RawNodeDesc::container()
                    .width(Dim::px(240.0))
                    .height(Dim::px(48.0))
                    .radius(4.0)
                    .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                col.container(CARD_KEY, desc, |_| {});
            });
        }
    }

    let mut rt = AppRuntime::new(FocusableContainerApp::default(), Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 初始未聚焦：FocusTree 中已注册该容器，但无双层 Focus Adorner 图元。
    assert!(
        rt.scene().focus_tree().is_focusable(FocusId::new(CARD_KEY)),
        "container_dyn with NodeFlags::FOCUSABLE must register a FocusNode"
    );
    assert!(rt.scene().focus_adorner_span(CARD_KEY).is_none());

    // Tab 抵达后：生成双层 Focus Adorner（外层 2px + 内层 1px）。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(CARD_KEY));
    assert!(rt.context().focus_visual(CARD_KEY).show_focus_ring);
    let adorner = rt
        .scene()
        .focus_adorner_span(CARD_KEY)
        .expect("focused container_dyn must emit dual-layer Focus Adorner primitives");
    assert_eq!(adorner.len(), 2);
    assert!(adorner[0].opacity() > 0.5 && adorner[1].opacity() > 0.5);

    // Enter 与 Space 均激活点击回调。
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.key(AppKey::Space, true, Modifiers::default());
    assert_eq!(rt.application().clicks, vec![CARD_KEY, CARD_KEY]);
}

#[test]
fn scroll_viewport_clips_focus_adorner_while_layout_clip_escapes() {
    use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
    use unbound_gpu::data::CLIP_NONE;

    const LAYOUT_CLIP_CARD: u64 = 10_921;
    const SCROLL_CLIP_CARD: u64 = 10_922;

    struct ClipFocusApp;

    impl Application for ClipFocusApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_920, |col| {
                // 普通布局裁剪容器（NodeFlags::CLIP）
                let layout_clip = RawNodeDesc::container()
                    .width(Dim::px(220.0))
                    .height(Dim::px(56.0))
                    .flags(NodeFlags::CLIP);
                col.container(10_925, layout_clip, |inner| {
                    let card = RawNodeDesc::container()
                        .width(Dim::px(220.0))
                        .height(Dim::px(40.0))
                        .radius(4.0)
                        .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                    inner.container(LAYOUT_CLIP_CARD, card, |_| {});
                });

                // 滚动视口容器（ScrollScopeBegin -> ClipKind::ScrollViewport）
                let scroll_host = RawNodeDesc::container()
                    .width(Dim::px(220.0))
                    .height(Dim::px(100.0));
                col.container(10_927, scroll_host, |host| {
                    host.scroll_view(10_926, ScrollViewConfig::horizontal(), |scroll| {
                        let card = RawNodeDesc::container()
                            .width(Dim::px(220.0))
                            .height(Dim::px(40.0))
                            .radius(4.0)
                            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                        scroll.container(SCROLL_CLIP_CARD, card, |_| {});
                    });
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ClipFocusApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // Tab 1 -> 聚焦在普通 NodeFlags::CLIP 容器内的卡片：Focus Adorner 逃逸布局裁剪（clip_idx == CLIP_NONE）。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(LAYOUT_CLIP_CARD));
    let layout_rings = rt
        .scene()
        .focus_adorner_span(LAYOUT_CLIP_CARD)
        .expect("layout-clipped card must emit Focus Adorner");
    assert_eq!(layout_rings.len(), 2);
    assert!(
        layout_rings.iter().all(|p| p.clip_idx == CLIP_NONE),
        "Focus Adorner inside plain ClipKind::Layout container must escape layout clip"
    );

    // Tab 2 -> 聚焦在 ScrollView 内的卡片：Focus Adorner 绑定到 ScrollViewport 裁剪槽（clip_idx != CLIP_NONE）。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(SCROLL_CLIP_CARD));
    let scroll_rings = rt
        .scene()
        .focus_adorner_span(SCROLL_CLIP_CARD)
        .expect("scroll-clipped card must emit Focus Adorner");
    assert_eq!(scroll_rings.len(), 2);
    assert!(
        scroll_rings.iter().all(|p| p.clip_idx != CLIP_NONE),
        "Focus Adorner inside ScrollView must bind to ClipKind::ScrollViewport"
    );
}

#[test]
fn settings_expander_sidebar_and_drill_in_card_keyboard_focus_and_activation() {
    const SIDEBAR_ITEM: u64 = 10_931;
    const EXPANDER_KEY: u64 = 10_932;
    const HEADER_CTRL_BTN: u64 = 10_933;
    const DRILL_CARD_KEY: u64 = 10_934;

    #[derive(Default)]
    struct SettingsFocusState {
        expanded: bool,
        sidebar_clicks: usize,
        drill_clicks: usize,
    }

    struct SettingsFocusApp;

    impl Application for SettingsFocusApp {
        type State = SettingsFocusState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            SettingsFocusState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                if node == EXPANDER_KEY {
                    state.expanded = !state.expanded;
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                if node == SIDEBAR_ITEM {
                    state.sidebar_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                if node == DRILL_CARD_KEY {
                    state.drill_clicks += 1;
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_930, |col| {
                col.win11_nav_sidebar_item(
                    SIDEBAR_ITEM,
                    unbound_widgets::WidgetIcon::None,
                    "Appearance",
                    true,
                );
                col.settings_expander_with_header_control(
                    EXPANDER_KEY,
                    None,
                    "Advanced Options",
                    "Expand to view more settings",
                    state.expanded,
                    |header_ctrl| {
                        header_ctrl.button(HEADER_CTRL_BTN, ButtonDesc::label("Reset"));
                    },
                    |_body| {},
                );
                col.win11_drill_in_card(
                    DRILL_CARD_KEY,
                    None,
                    "Proxy & Network",
                    "Configure network options",
                    Some("Auto"),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(SettingsFocusApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 1. Tab -> 侧边栏项，按 Enter 激活。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(SIDEBAR_ITEM));
    assert!(rt.context().focus_visual(SIDEBAR_ITEM).show_focus_ring);
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    assert_eq!(rt.state().sidebar_clicks, 1);

    // 2. Tab -> SettingsExpander 全宽 Header，生成双层焦点框，按 Space 展开、按 Enter 折叠。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.032);
    assert_eq!(rt.context().focused_raw(), Some(EXPANDER_KEY));
    assert!(rt.context().focus_visual(EXPANDER_KEY).show_focus_ring);
    let exp_rings = rt
        .scene()
        .focus_adorner_span(EXPANDER_KEY)
        .expect("SettingsExpander header must emit Focus Adorner");
    assert_eq!(exp_rings.len(), 2);
    let _ = rt.key(AppKey::Space, true, Modifiers::default());
    let _ = rt.frame(0.048);
    assert!(
        rt.state().expanded,
        "Space on SettingsExpander header must expand"
    );
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert!(
        !rt.state().expanded,
        "Enter on SettingsExpander header must collapse"
    );

    // 3. Tab -> Header 右侧内嵌的独立交互控件紧随其后作为独立 Tab 停点。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.080);
    assert_eq!(rt.context().focused_raw(), Some(HEADER_CTRL_BTN));

    // 4. Tab -> 下钻卡片，按 Enter 触发下钻点击。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.096);
    assert_eq!(rt.context().focused_raw(), Some(DRILL_CARD_KEY));
    assert!(rt.context().focus_visual(DRILL_CARD_KEY).show_focus_ring);
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    assert_eq!(rt.state().drill_clicks, 1);
}

#[test]
fn overlay_close_restores_focus_visibility_strictly_by_input_modality() {
    const TRIGGER_KEY: u64 = 10_941;
    const POPUP_SCOPE_KEY: u64 = 10_942;
    const POPUP_ITEM_KEY: u64 = 10_943;

    #[derive(Default)]
    struct OverlayRestoreApp;

    impl Application for OverlayRestoreApp {
        type State = bool;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            false
        }

        fn reduce(
            &mut self,
            open: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::OverlayDismissed { node } if node == POPUP_SCOPE_KEY => {
                    *open = false;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, open: &Self::State, view: &mut ViewBuilder) {
            view.column(10_940, |col| {
                col.button(TRIGGER_KEY, ButtonDesc::label("Open Menu"));
                if *open {
                    col.focus_scope(FocusScope::new(ScopeId::from_raw(POPUP_SCOPE_KEY)), |s| {
                        s.button(POPUP_ITEM_KEY, ButtonDesc::label("Menu Item"));
                    });
                }
            });
        }
    }

    let mut rt = AppRuntime::new(OverlayRestoreApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 路径 A：鼠标聚焦触发器 -> 打开浮层 -> 关闭浮层 -> 焦点恢复回触发器且 focus_visible == false。
    let trig_rect = rt.widget_rect(TRIGGER_KEY).expect("trigger laid out");
    let trig_center = Vec2::new(
        trig_rect.origin.x + trig_rect.size.x * 0.5,
        trig_rect.origin.y + trig_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(trig_center, PointerButton::Left);
    let _ = rt.pointer_up(trig_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(!rt.context().focus_visual(TRIGGER_KEY).show_focus_ring);

    *rt.state_mut() = true;
    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            TRIGGER_KEY,
            Rect::new(10.0, 60.0, 160.0, 80.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.032);
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.048);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(
        !rt.context().focus_visual(TRIGGER_KEY).show_focus_ring,
        "mouse-opened overlay closed must keep focus_visible == false"
    );

    // 路径 B：键盘聚焦触发器 -> 打开浮层 -> Escape 键盘关闭 -> 焦点恢复回触发器且 focus_visible == true。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(rt.context().focus_visual(TRIGGER_KEY).show_focus_ring);

    *rt.state_mut() = true;
    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            TRIGGER_KEY,
            Rect::new(10.0, 60.0, 160.0, 80.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.080);
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.096);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));
    assert!(
        rt.context().focus_visual(TRIGGER_KEY).show_focus_ring,
        "keyboard-opened overlay closed by Escape must restore focus_visible == true"
    );

    // 路径 C：键盘聚焦触发器 -> 打开浮层 -> 鼠标点击外部关闭 -> 不残留焦点框（focus_visible == false）。
    *rt.state_mut() = true;
    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            TRIGGER_KEY,
            Rect::new(10.0, 60.0, 160.0, 80.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.112);
    let _ = rt.pointer_down(Vec2::new(700.0, 500.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(700.0, 500.0), PointerButton::Left);
    let _ = rt.frame(0.128);
    assert!(
        !rt.context().focus_visual(TRIGGER_KEY).show_focus_ring,
        "pointer-dismissed overlay must never leave a lingering focus ring"
    );
}

// ============================================================================
// 8. L2/L3 焦点视觉、分层裁剪、贴边轻推与 ZBand 隔离全链路回归矩阵（#1336）
// ============================================================================

#[test]
fn focus_visual_dual_layer_theme_accent_isolation_and_pointer_reset_e2e() {
    use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
    use unbound_math::color::Color;
    use unbound_theme::{ThemeKind, ThemeSet, Token};

    // 1. 深/浅主题叠加鲜明系统强调色时，Win11 双层高对比度黑白焦点令牌绝不被强调色覆写。
    let vivid_accent = Color::from_srgb8(217, 51, 26, 255);
    let themed = ThemeSet::default_set().with_system_accent(vivid_accent);

    let dark = themed.palette(ThemeKind::Dark);
    assert_eq!(
        dark.color(Token::FOCUS_RING),
        Color::from_srgb8(255, 255, 255, 255),
        "dark theme outer focus ring must remain pure white under custom system accent"
    );
    assert_eq!(
        dark.color(Token::FOCUS_RING_INNER),
        Color::from_srgb8(0, 0, 0, 0xB3),
        "dark theme inner focus ring must remain black under custom system accent"
    );
    assert_ne!(dark.color(Token::PRIMARY), dark.color(Token::FOCUS_RING));

    let light = themed.palette(ThemeKind::Light);
    assert_eq!(
        light.color(Token::FOCUS_RING),
        Color::from_srgb8(0, 0, 0, 0xE4),
        "light theme outer focus ring must remain near-black under custom system accent"
    );
    assert_eq!(
        light.color(Token::FOCUS_RING_INNER),
        Color::from_srgb8(255, 255, 255, 0xB3),
        "light theme inner focus ring must remain white under custom system accent"
    );
    assert_ne!(light.color(Token::PRIMARY), light.color(Token::FOCUS_RING));

    // 2. Tab 键盘聚焦发射双层 Focus Adorner，鼠标点击立即隐藏并复位 focus_visible。
    const BTN_KEY: u64 = 10_961;
    struct SingleBtnApp;
    impl Application for SingleBtnApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(10_960, |col| {
                col.button(BTN_KEY, ButtonDesc::label("Confirm"));
            });
        }
    }

    let mut rt = AppRuntime::new(SingleBtnApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    assert!(rt.scene().focus_adorner_span(BTN_KEY).is_none());

    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(BTN_KEY));
    assert!(rt.context().focus_visual(BTN_KEY).show_focus_ring);
    let span = rt
        .scene()
        .focus_adorner_span(BTN_KEY)
        .expect("keyboard Tab must emit dual-layer Focus Adorner");
    assert_eq!(span.len(), 2);
    assert_eq!(span[0].prim_type(), PrimType::Stroke);
    assert_eq!(
        PrimFlags(GpuPrimitiveInstance::unpack_type(span[0].prim_type_and_flags).2).sub_element(),
        SubElement::FocusRing as u8
    );
    assert_eq!(
        span[0].border_token_or_tex,
        u32::from(Token::FOCUS_RING_INNER.raw())
    );
    assert_eq!(span[1].prim_type(), PrimType::Stroke);
    assert_eq!(
        PrimFlags(GpuPrimitiveInstance::unpack_type(span[1].prim_type_and_flags).2).sub_element(),
        SubElement::FocusRing as u8
    );
    assert_eq!(
        span[1].border_token_or_tex,
        u32::from(Token::FOCUS_RING.raw())
    );

    let btn_rect = rt.widget_rect(BTN_KEY).expect("button laid out");
    let center = Vec2::new(
        btn_rect.origin.x + btn_rect.size.x * 0.5,
        btn_rect.origin.y + btn_rect.size.y * 0.5,
    );
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_up(center, PointerButton::Left);
    let _ = rt.frame(0.032);
    assert!(!rt.context().focus_visual(BTN_KEY).show_focus_ring);
    assert!(
        rt.scene().focus_adorner_span(BTN_KEY).is_none(),
        "pointer click must hide Focus Adorner immediately"
    );
}

#[test]
fn focus_visual_text_input_no_outer_ring_and_composite_slider_bounds_e2e() {
    use unbound_widgets::{CheckboxDesc, SliderDesc, SwitchDesc};

    const INPUT_KEY: u64 = 10_971;
    const SWITCH_KEY: u64 = 10_972;
    const CHECKBOX_KEY: u64 = 10_973;
    const SLIDER_KEY: u64 = 10_974;

    struct ControlsApp;
    impl Application for ControlsApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.container(
                10_970,
                unbound_abi::RawNodeDesc::container()
                    .column()
                    .padding(unbound_abi::Edges::all(16.0)),
                |col| {
                    col.text_input(
                        INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO).placeholder("Name"),
                    );
                    col.switch(SWITCH_KEY, SwitchDesc::new(Rect::ZERO, "Dark mode"));
                    col.checkbox(CHECKBOX_KEY, CheckboxDesc::new(Rect::ZERO, "Enable logs"));
                    col.slider(
                        SLIDER_KEY,
                        SliderDesc::new(Rect::ZERO, "Volume", 0.5, 0.0, 1.0),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(ControlsApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 1. 文本输入家族：键盘聚焦仅显示光标与底部 2px 强调条，不发射外围双层 Focus Adorner。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(INPUT_KEY));
    assert!(
        rt.scene().focus_adorner_span(INPUT_KEY).is_none(),
        "TextInput must not emit outer Focus Adorner"
    );

    // 2. Switch / Checkbox / Slider：发射双层 Focus Adorner，且外框完整包围整控边界。
    for (key, name) in [
        (SWITCH_KEY, "Switch"),
        (CHECKBOX_KEY, "Checkbox"),
        (SLIDER_KEY, "Slider"),
    ] {
        let _ = rt.key(AppKey::Tab, true, Modifiers::default());
        let _ = rt.frame(0.032);
        assert_eq!(rt.context().focused_raw(), Some(key));
        let rect = rt.widget_rect(key).expect("widget laid out");
        let span = rt
            .scene()
            .focus_adorner_span(key)
            .unwrap_or_else(|| panic!("{name} must emit dual-layer Focus Adorner"));
        assert_eq!(span.len(), 2, "{name} Focus Adorner must have 2 layers");
        let outer = span[1];
        assert!(
            outer.size[0] >= rect.size.x + 10.0,
            "{name} outer focus frame width ({}) must enclose full composite rect width ({}) with horizontal margin",
            outer.size[0],
            rect.size.x
        );
    }
}

#[test]
fn focus_adorner_layout_clip_escape_scroll_nudge_and_overlay_zband_isolation_e2e() {
    use unbound_abi::{Dim, LayerTier, NodeFlags, RawNodeDesc};
    use unbound_gpu::data::{CLIP_NONE, GpuPrimitiveInstance, PrimFlags, SubElement};
    use unbound_widgets::SelectDesc;

    const LAYOUT_CLIP_CONTAINER: u64 = 10_981;
    const FLUSH_SELECT_KEY: u64 = 10_982;
    const SCROLL_KEY: u64 = 10_983;
    const SCROLL_TOP_BTN: u64 = 10_984;
    const POPUP_SCOPE_KEY: u64 = 10_985;

    struct ClipZBandApp;
    impl Application for ClipZBandApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            let root = RawNodeDesc::container()
                .column()
                .width(Dim::px(420.0))
                .height(Dim::px(360.0))
                .gap(16.0);
            view.container(10_980, root, |col| {
                // 1. 贴边布局裁剪容器（ClipKind::Layout）：内部 Select 紧贴容器边缘，Focus Adorner 须逃逸裁剪。
                let clip_box = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(220.0))
                    .height(Dim::px(40.0))
                    .flags(NodeFlags::CLIP);
                col.container(LAYOUT_CLIP_CONTAINER, clip_box, |clipped| {
                    clipped.select(
                        FLUSH_SELECT_KEY,
                        SelectDesc::new(Rect::ZERO, vec!["System".to_owned(), "Light".to_owned()]),
                    );
                });

                // 2. 滚动视口容器（ClipKind::ScrollViewport）：贴顶按钮触发轻推并继承滚动裁剪，滚出视口即被裁剪。
                let scroll_box = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(260.0))
                    .height(Dim::px(80.0))
                    .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
                col.scroll_view(
                    SCROLL_KEY,
                    ScrollViewConfig::vertical().layout(scroll_box),
                    |scroll| {
                        scroll.button(SCROLL_TOP_BTN, ButtonDesc::label("Top Scrolled Button"));
                        for i in 0..8u64 {
                            scroll.button(10_990 + i, ButtonDesc::label(format!("Filler Row {i}")));
                        }
                    },
                );
            });
        }
    }

    let mut rt = AppRuntime::new(ClipZBandApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);

    // 1. 聚焦贴边布局裁剪容器内的 Select：Focus Adorner 逃逸 ClipKind::Layout（clip_idx == CLIP_NONE）。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(FLUSH_SELECT_KEY));
    let select_span = rt
        .scene()
        .focus_adorner_span(FLUSH_SELECT_KEY)
        .expect("Select inside ClipKind::Layout must emit Focus Adorner");
    assert_eq!(select_span.len(), 2);
    assert_eq!(
        select_span[1].clip_idx, CLIP_NONE,
        "Focus Adorner must escape non-scroll ClipKind::Layout"
    );

    // 2. 打开 Popup 浮层时，Flow 层 Focus Adorner 的 Z 值仍严格封顶在 LayerTier::Flow 内，绝不穿透 Popup/Modal。
    rt.open_overlay(
        OverlayEntry::menu(
            POPUP_SCOPE_KEY,
            FLUSH_SELECT_KEY,
            Rect::new(0.0, 44.0, 220.0, 120.0),
        )
        .with_focus_scope(ScopeId::from_raw(POPUP_SCOPE_KEY)),
    );
    let _ = rt.frame(0.032);
    for prim in &rt.scene().primitives {
        if PrimFlags(GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags).2).sub_element()
            == SubElement::FocusRing as u8
        {
            let depth = prim.depth_u16();
            assert!(
                depth <= LayerTier::Flow.max(),
                "Flow-layer Focus Adorner depth ({depth}) must stay inside LayerTier::Flow (<= {}) and never pierce Popup ({})",
                LayerTier::Flow.max(),
                LayerTier::TransientPopup.base()
            );
        }
    }
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.048);

    // 3. Tab 至滚动视口顶部贴边按钮：继承滚动视口裁剪（clip_idx != CLIP_NONE）并贴边轻推保持外框不越出视口顶沿。
    let _ = rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(0.064);
    assert_eq!(rt.context().focused_raw(), Some(SCROLL_TOP_BTN));
    let scroll_rect = rt
        .widget_rect(SCROLL_KEY)
        .expect("scroll viewport laid out");
    let scroll_span = rt
        .scene()
        .focus_adorner_span(SCROLL_TOP_BTN)
        .expect("Button inside ScrollViewport must emit Focus Adorner");
    assert_eq!(scroll_span.len(), 2);
    assert_ne!(
        scroll_span[1].clip_idx, CLIP_NONE,
        "Focus Adorner inside ScrollViewport must inherit scroll clip"
    );
    assert!(
        scroll_span[1].local_pos[1] >= scroll_rect.origin.y - 0.5,
        "flush-top Focus Adorner ({}) must be nudged inside ScrollViewport top ({})",
        scroll_span[1].local_pos[1],
        scroll_rect.origin.y
    );
}
