//! `#1487` `[8/8]` 统一键盘语义与无障碍 6 条 CI 硬门禁集成测试。
//!
//! 全部基于真实 [`KeyboardA11yHarness`]（薄封装 [`HeadlessTestHarness`](unbound_app::HeadlessTestHarness)）
//! 驱动完整帧循环，验证 ADR-0108 / ADR-0109 确立的 6 条硬门禁不变量。

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, KeyboardA11yHarness,
    ModalSizePreset, Modifiers, StandardAlertDialog, StandardModal, ViewBuilder,
};
use unbound_input::{
    CommandMeta, DefaultBinding, EscapePolicy, FocusId, FocusScope, InputChord, KeyCapturePolicy,
    ScopeId, TextInputMode,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    AddressBarDesc, ButtonDesc, CheckboxDesc, HyperlinkButtonDesc, ScrollPersistence,
    ScrollableArea, SelectDesc, SwitchDesc, TextInputDesc, overlay::OverlayEntry,
};

/// 门禁 1：`Tab`/`Shift+Tab` 全覆盖无死循环、无焦点丢失；
/// 键盘移焦 `focus_visible == true`，指针点击后 `focus_visible == false`。
#[test]
fn gate_1_tab_traversal_and_focus_visible_modality() {
    const ROOT: u64 = 910_000;
    const BTN: u64 = 910_001;
    const CHK: u64 = 910_002;
    const SW: u64 = 910_003;
    const LINK: u64 = 910_004;

    struct Gate1App;
    impl Application for Gate1App {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                col.add(
                    BTN,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Save"),
                );
                col.add(
                    CHK,
                    CheckboxDesc::new(Rect::new(0.0, 0.0, 140.0, 28.0), "Remember"),
                );
                col.add(
                    SW,
                    SwitchDesc::new(Rect::new(0.0, 0.0, 140.0, 28.0), "Auto Sync"),
                );
                col.add(
                    LINK,
                    HyperlinkButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 28.0), "Learn More"),
                );
            });
        }
    }

    let mut h = KeyboardA11yHarness::new(Gate1App, 640, 480);
    let _ = h.settle_frame();

    let expected_order = [BTN, CHK, SW, LINK];
    // 正向 Tab 完整遍历两轮，确认全覆盖、无死循环、无焦点丢失且 focus_visible == true。
    for round in 0..2 {
        for &target in &expected_order {
            let (_, consumed) = h.tab();
            assert!(consumed, "Tab must be consumed during round {round}");
            h.assert_focused(Some(target));
            h.assert_focus_visible(true);
        }
    }

    // 反向 Shift+Tab 从 LINK 逐个回退至 BTN，确认逆序完全对称且 focus_visible == true。
    for &target in [SW, CHK, BTN, LINK].iter() {
        let (_, consumed) = h.shift_tab();
        assert!(consumed, "Shift+Tab must be consumed");
        h.assert_focused(Some(target));
        h.assert_focus_visible(true);
    }

    // 指针点击控件后，逻辑焦点迁移且 focus_visible 必须收敛为 false。
    let _ = h.click_node(CHK);
    let _ = h.settle_frame();
    h.assert_focused(Some(CHK));
    h.assert_focus_visible(false);

    // 再次按下 Tab，焦点环恢复可见。
    let _ = h.tab();
    h.assert_focused(Some(SW));
    h.assert_focus_visible(true);
}

/// 门禁 2：`Space` 按压视觉态 → 同节点 `KeyUp` 单次激活且无幽灵空格；
/// `Esc` / 移焦 / 失焦 / 切窗取消绝不误触。
#[test]
fn gate_2_space_pressed_session_single_activation_no_ghost_space_and_cancellations() {
    const ROOT: u64 = 920_000;
    const BTN_A: u64 = 920_001;
    const BTN_B: u64 = 920_002;

    #[derive(Default)]
    struct State {
        clicks: Vec<u64>,
        texts: Vec<String>,
    }

    struct Gate2App;
    impl Application for Gate2App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } => {
                    state.clicks.push(node);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::Text { text } => {
                    state.texts.push(text);
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                col.add(
                    BTN_A,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Primary"),
                );
                col.add(
                    BTN_B,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Secondary"),
                );
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Gate2App, 640, 480);
    let _ = h.settle_frame();
    let _ = h.tab();
    h.assert_focused(Some(BTN_A));

    // Space KeyDown 进入按压会话，不触发点击；连发 repeat 与紧随 Text(" ") 均不产生幽灵空格或重复触发。
    let (_, down_consumed) = h.key_down(AppKey::Space, bare);
    assert!(down_consumed, "Space KeyDown on Button must be consumed");
    assert!(
        h.pressed_key_session().is_some(),
        "Space KeyDown must establish PressedKeySession"
    );
    assert!(
        h.state().clicks.is_empty(),
        "Space KeyDown must not click yet"
    );

    let _ = h.key_down_repeat(AppKey::Space, bare);
    let _ = h.text(" ");
    assert!(
        h.state().clicks.is_empty(),
        "Space repeat must not trigger activation"
    );
    assert!(
        h.state().texts.is_empty(),
        "Ghost space text event must be suppressed during PressedKeySession"
    );

    // 同节点 Space KeyUp 合成唯一一次 Click 并清空按压会话。
    let (_, up_consumed) = h.key_up(AppKey::Space, bare);
    assert!(up_consumed, "Space KeyUp on same node must be consumed");
    assert_eq!(h.state().clicks, vec![BTN_A]);
    assert!(h.pressed_key_session().is_none());

    // 取消路径 1：Esc 取消。
    let _ = h.key_down(AppKey::Space, bare);
    assert!(h.pressed_key_session().is_some());
    let _ = h.key_down(AppKey::Escape, bare);
    assert!(
        h.pressed_key_session().is_none(),
        "Escape must cancel PressedKeySession"
    );
    let _ = h.key_up(AppKey::Space, bare);
    assert_eq!(h.state().clicks, vec![BTN_A]);

    // 取消路径 2：Tab 移焦取消。
    let _ = h.key_down(AppKey::Space, bare);
    assert!(h.pressed_key_session().is_some());
    let _ = h.tab();
    h.assert_focused(Some(BTN_B));
    assert!(
        h.pressed_key_session().is_none(),
        "Focus move via Tab must cancel PressedKeySession"
    );
    let _ = h.key_up(AppKey::Space, bare);
    assert_eq!(h.state().clicks, vec![BTN_A]);

    // 取消路径 3：失焦取消。
    let _ = h.key_down(AppKey::Space, bare);
    assert!(h.pressed_key_session().is_some());
    h.runtime_mut().focus_node(None);
    let _ = h.key_up(AppKey::Space, bare);
    assert_eq!(h.state().clicks, vec![BTN_A]);

    // 取消路径 4：切窗失活取消。
    h.runtime_mut().focus_node(Some(BTN_A));
    let _ = h.key_down(AppKey::Space, bare);
    assert!(h.pressed_key_session().is_some());
    let _ = h.set_window_focused(false);
    assert!(
        h.pressed_key_session().is_none(),
        "Window blur must cancel PressedKeySession"
    );
    let _ = h.key_up(AppKey::Space, bare);
    assert_eq!(h.state().clicks, vec![BTN_A]);
}

/// 门禁 3：`StrongModal` 禁 `Esc` 零穿透；
/// `Destructive` 弹窗 `CancelSafe` 裸 `Enter` 零误删且首帧惯性抑制生效。
#[test]
fn gate_3_strong_modal_escape_and_destructive_cancel_safe_first_frame_guard() {
    const ROOT: u64 = 930_000;
    const POPOVER_KEY: u64 = 930_001;
    const DIALOG_KEY: u64 = 930_002;
    const CANCEL_KEY: u64 = 930_003;
    const CONFIRM_KEY: u64 = 930_004;

    struct State {
        popover_open: bool,
        dialog_open: bool,
        dismissed: Vec<u64>,
        clicks: Vec<u64>,
    }

    struct Gate3App;
    impl Application for Gate3App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                popover_open: true,
                dialog_open: true,
                dismissed: Vec::new(),
                clicks: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::OverlayDismissed { node } => {
                    state.dismissed.push(node);
                    if node == POPOVER_KEY {
                        state.popover_open = false;
                    }
                    if node == DIALOG_KEY {
                        state.dialog_open = false;
                    }
                    EventOutcome::new(DirtyFlags::ALL)
                }
                AppEvent::Click { node, .. } => {
                    state.clicks.push(node);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                if state.popover_open {
                    let pop = OverlayEntry::popover(
                        POPOVER_KEY,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(ROOT),
                        ),
                        Rect::new(20.0, 20.0, 180.0, 100.0),
                    );
                    col.overlay_layer(POPOVER_KEY, pop, |ov| {
                        ov.add(
                            930_010,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Popover Item"),
                        );
                    });
                }
                if state.dialog_open {
                    let dialog = StandardAlertDialog::new(
                        DIALOG_KEY,
                        "Delete Permanently",
                        "This item will be permanently removed.",
                    )
                    .destructive()
                    .cancel_action(CANCEL_KEY, "Cancel")
                    .confirm_action(CONFIRM_KEY, "Delete")
                    .escape_policy(EscapePolicy::StrongModal);
                    col.alert_dialog(dialog);
                }
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Gate3App, 640, 480);
    // 入栈首帧：StrongModal 吞没 Esc 零穿透，同时首帧惯性抑制阻断裸 Enter。
    let _ = h.step_frame(0.0);

    let (_, esc_consumed) = h.key_down(AppKey::Escape, bare);
    assert!(esc_consumed, "StrongModal must swallow Escape");
    assert!(
        h.state().dismissed.is_empty(),
        "Escape must not penetrate StrongModal to lower Popover"
    );

    // 即使焦点不在按钮上，入栈首帧的裸 Enter 也必须被惯性抑制。
    h.runtime_mut().focus_node(None);
    let _ = h.key_down(AppKey::Enter, bare);
    assert!(
        h.state().clicks.is_empty(),
        "First-frame Enter must be suppressed on newly opened modal"
    );
    let _ = h.key_up(AppKey::Enter, bare);

    // 推进至下一帧后，裸 Enter 落入 CancelSafe 默认动作，绝不触发高危 CONFIRM_KEY。
    let _ = h.settle_frame();
    h.runtime_mut().focus_node(None);
    let (_, enter_consumed) = h.key_down(AppKey::Enter, bare);
    assert!(
        enter_consumed,
        "Enter must trigger CancelSafe default action"
    );
    assert_eq!(h.state().clicks, vec![CANCEL_KEY]);
    assert!(
        !h.state().clicks.contains(&CONFIRM_KEY),
        "Destructive dialog bare Enter must never activate confirm"
    );
    let _ = h.key_up(AppKey::Enter, bare);

    // 连发 repeat=true 绝不再次触发默认动作。
    let _ = h.key_down_repeat(AppKey::Enter, bare);
    assert_eq!(h.state().clicks, vec![CANCEL_KEY]);
}

/// 门禁 4：嵌套 `ScrollableArea` + `sticky_insets` 自动 `BringIntoView`（含 `FocusVisualMargin`）
/// 以及指针点击不触发自动滚动突跳。
#[test]
fn gate_4_nested_scroll_bring_into_view_with_sticky_insets_and_no_pointer_jump() {
    const ROOT: u64 = 940_000;
    const OUTER_SCROLL: u64 = 940_001;
    const INNER_SCROLL: u64 = 940_002;
    const NEAR_BTN: u64 = 940_003;
    const FAR_BTN: u64 = 940_004;

    struct State {
        outer_offset: Vec2,
        inner_offset: Vec2,
    }

    struct Gate4App;
    impl Application for Gate4App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                outer_offset: Vec2::ZERO,
                inner_offset: Vec2::ZERO,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::ScrollChanged { target, offset } = event {
                if target == OUTER_SCROLL {
                    state.outer_offset = offset;
                } else if target == INNER_SCROLL {
                    state.inner_offset = offset;
                }
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::default()
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 外层滚动区：高度 260，顶部 sticky 24、底部 sticky 12，内容总高 1200。
            let mut outer = ScrollableArea::vertical(
                OUTER_SCROLL,
                Rect::new(0.0, 0.0, 420.0, 260.0),
                1200.0,
                ScrollPersistence::Ephemeral,
            );
            outer.sticky_insets = Edges {
                left: 0.0,
                top: 24.0,
                right: 0.0,
                bottom: 12.0,
            };
            ui.register_scroll_area(outer);

            // 内层滚动区位于外层滚动内容 y=220 处（扣除 outer_offset.y），高度 160，sticky top=16/bottom=8。
            let inner_top = 220.0 - state.outer_offset.y;
            let mut inner = ScrollableArea::vertical(
                INNER_SCROLL,
                Rect::new(16.0, inner_top, 360.0, 160.0),
                900.0,
                ScrollPersistence::Ephemeral,
            );
            inner.sticky_insets = Edges {
                left: 0.0,
                top: 16.0,
                right: 0.0,
                bottom: 8.0,
            };
            ui.register_scroll_area(inner);

            ui.column(ROOT, |col| {
                let outer_desc = RawNodeDesc::container()
                    .width(Dim::px(420.0))
                    .height(Dim::px(260.0));
                col.container(OUTER_SCROLL, outer_desc, |outer_ui| {
                    // 靠近外层底边半露按钮（用于验证指针点击不触发自动滚动突跳）。
                    let near_desc = RawNodeDesc::container()
                        .absolute()
                        .inset(Edges {
                            left: 16.0,
                            top: 236.0 - state.outer_offset.y,
                            right: 0.0,
                            bottom: 0.0,
                        })
                        .width(Dim::px(140.0))
                        .height(Dim::px(32.0));
                    outer_ui.add_with_layout(
                        NEAR_BTN,
                        near_desc,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Near Edge"),
                    );

                    // 内层滚动容器。
                    let inner_desc = RawNodeDesc::container()
                        .absolute()
                        .inset(Edges {
                            left: 16.0,
                            top: inner_top,
                            right: 0.0,
                            bottom: 0.0,
                        })
                        .width(Dim::px(360.0))
                        .height(Dim::px(160.0));
                    outer_ui.container(INNER_SCROLL, inner_desc, |inner_ui| {
                        // 位于内层深处的远端按钮（超出内外双层视口）。
                        let far_desc = RawNodeDesc::container()
                            .absolute()
                            .inset(Edges {
                                left: 12.0,
                                top: 420.0 - state.inner_offset.y,
                                right: 0.0,
                                bottom: 0.0,
                            })
                            .width(Dim::px(140.0))
                            .height(Dim::px(32.0));
                        inner_ui.add_with_layout(
                            FAR_BTN,
                            far_desc,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Nested Far"),
                        );
                    });
                });
            });
        }
    }

    let mut h = KeyboardA11yHarness::new(Gate4App, 640, 480);
    let _ = h.settle_frame();

    // 1. 指针点击边界半露按钮：绝对不得触发自动 BringIntoView 突跳。
    let _ = h.click(Vec2::new(60.0, 244.0));
    let _ = h.settle_frame();
    assert_eq!(
        h.state().outer_offset,
        Vec2::ZERO,
        "Pointer click must not trigger automatic BringIntoView scroll jump"
    );
    assert_eq!(h.state().inner_offset, Vec2::ZERO);

    // 2. 通过键盘 Tab 将焦点移入嵌套深处 FAR_BTN，推进两帧让内外双层滚动收敛。
    let _ = h.tab();
    h.assert_focused(Some(FAR_BTN));
    let _ = h.settle_frame();
    let _ = h.settle_frame();

    assert!(
        h.state().inner_offset.y > 0.0,
        "Inner ScrollableArea must scroll to reveal nested target"
    );
    assert!(
        h.state().outer_offset.y > 0.0,
        "Outer ScrollableArea must also scroll to reveal nested target"
    );
    h.assert_visible_in_scroll_areas(FAR_BTN, &[INNER_SCROLL, OUTER_SCROLL]);
}

/// 门禁 5：AccessKit `TreeUpdate.focus` / `active_descendant` 与 `FocusManager` 同帧一致；
/// 活动模态背景子树不可达，外部 `A11yAction::Click` 无法击穿模态。
#[test]
fn gate_5_a11y_same_frame_consistency_modal_pruning_and_action_gating() {
    const ROOT: u64 = 950_000;
    const BG_BTN: u64 = 950_001;
    const SELECT_KEY: u64 = 950_002;
    const MODAL_KEY: u64 = 950_004;
    const MODAL_BTN: u64 = 950_005;

    struct State {
        modal_open: bool,
        clicks: Vec<u64>,
    }

    struct Gate5App;
    impl Application for Gate5App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                modal_open: false,
                clicks: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.clicks.push(node);
                if node == MODAL_BTN {
                    state.modal_open = false;
                }
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            EventOutcome::default()
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                col.add(
                    BG_BTN,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Background Action"),
                );
                let mut select = SelectDesc::new(
                    Rect::new(0.0, 0.0, 180.0, 32.0),
                    vec!["Alpha".to_owned(), "Beta".to_owned(), "Gamma".to_owned()],
                );
                select.initial_selection = Some(0);
                col.select(SELECT_KEY, select);
                if state.modal_open {
                    let modal =
                        StandardModal::new(MODAL_KEY, ModalSizePreset::Md).title("Confirmation");
                    col.modal(modal, |body| {
                        body.add(
                            MODAL_BTN,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Close Modal"),
                        );
                    });
                }
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Gate5App, 640, 480);
    let _ = h.settle_frame();

    // 1. 无模态时：Tab 聚焦至 BG_BTN，TreeUpdate.focus 与 FocusManager 同帧一致且 BG_BTN 可达。
    let _ = h.tab();
    let _ = h.settle_frame();
    h.assert_focused(Some(BG_BTN));
    let u1 = h
        .assert_a11y_consistent_with_focus()
        .expect("expected initial TreeUpdate");
    h.assert_a11y_node_reachable(&u1, BG_BTN);

    // 2. 聚焦 Select 并按 Enter 展开 + Down 导航，验证 ActiveDescendant 与 AccessKit 同帧一致。
    let _ = h.tab();
    h.assert_focused(Some(SELECT_KEY));
    let _ = h.enter();
    let _ = h.settle_frame();
    let _ = h.key_tap(AppKey::Down, bare);
    let _ = h.settle_frame();
    assert!(
        h.active_descendant().is_some(),
        "Expanded Select navigation must set FocusManager::active_descendant"
    );
    let _ = h.assert_a11y_consistent_with_focus();
    let _ = h.escape();
    let _ = h.settle_frame();

    // 3. 打开模态：TreeUpdate 裁剪背景子树，外部 A11yAction::Click 无法击穿模态。
    h.runtime_mut().state_mut().modal_open = true;
    h.runtime_mut().invalidate();
    let _ = h.settle_frame();
    let u_modal = h
        .assert_a11y_consistent_with_focus()
        .expect("expected modal TreeUpdate");
    h.assert_a11y_node_unreachable(&u_modal, BG_BTN);
    h.assert_a11y_node_reachable(&u_modal, MODAL_BTN);

    let _ = h.a11y_click(BG_BTN);
    assert!(
        h.state().clicks.is_empty(),
        "A11yAction::Click must not penetrate active modal to background node"
    );

    // 4. 模态内按钮可被外部 A11yAction::Click 正常激活，并关闭模态恢复背景子树。
    let _ = h.a11y_click(MODAL_BTN);
    assert_eq!(h.state().clicks, vec![MODAL_BTN]);
    let _ = h.settle_frame();
    let u_restored = h
        .assert_a11y_consistent_with_focus()
        .expect("expected restored TreeUpdate after closing modal");
    h.assert_a11y_node_reachable(&u_restored, BG_BTN);
}

/// 门禁 6：`IME` 组合态与 `TextInputMode::Active` 下单键热键与 `TypeToFilter` 零劫持，
/// 且 `AddressBar` 非编辑态不误报文本输入态。
#[test]
fn gate_6_ime_and_text_input_protection_and_address_bar_mode() {
    const ROOT_SCOPE: u64 = 960_000;
    const TEXT_KEY: u64 = 960_001;
    const ADDR_KEY: u64 = 960_002;
    const CMD_SINGLE_KEY: &str = "gate6.refresh";

    #[derive(Default)]
    struct State {
        commands: Vec<String>,
        scope_keys: Vec<(u64, AppKey)>,
    }

    struct Gate6App;
    impl Application for Gate6App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Command { id, .. } => {
                    state.commands.push(id.as_str().to_owned());
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                AppEvent::Key {
                    key, pressed: true, ..
                } if ctx.event_target() == Some(ROOT_SCOPE) => {
                    state.scope_keys.push((ROOT_SCOPE, key));
                    EventOutcome::stopping(DirtyFlags::PAINT)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let scope = FocusScope::new(ScopeId::new(FocusId::new(ROOT_SCOPE)))
                .with_key_capture(KeyCapturePolicy::TYPE_TO_FILTER);
            ui.focus_scope(scope, |sc| {
                sc.column(960_100, |col| {
                    col.text_input(TEXT_KEY, TextInputDesc::text(""));
                    col.add(
                        ADDR_KEY,
                        AddressBarDesc::new(
                            Rect::new(0.0, 0.0, 420.0, 34.0),
                            vec!["Workspace".to_owned(), "Docs".to_owned()],
                        ),
                    );
                });
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Gate6App, 640, 480);
    h.runtime_mut().register_command(
        CommandMeta::new(CMD_SINGLE_KEY, "Refresh", "View")
            .with_default_binding(DefaultBinding::press(InputChord::character('r'))),
    );
    let _ = h.settle_frame();

    // 1. TextInput 聚焦态（TextInputMode::Active）：单键热键 'r' 与 TYPE_TO_FILTER 均零劫持。
    h.runtime_mut().focus_node(Some(TEXT_KEY));
    assert!(matches!(
        h.runtime()
            .scene()
            .focus_tree()
            .text_input_mode(FocusId::new(TEXT_KEY)),
        TextInputMode::Active {
            ime_allowed: true,
            ..
        }
    ));
    let _ = h.key_tap(AppKey::Character('r'), bare);
    assert!(
        h.state().commands.is_empty(),
        "Single-key shortcut must not hijack active TextInput"
    );
    assert!(
        h.state().scope_keys.is_empty(),
        "TYPE_TO_FILTER must not hijack active TextInput"
    );

    // 2. IME 组合态（ime_preedit_active == true）：即使焦点切换，单键热键与 TYPE_TO_FILTER 同样零劫持。
    let _ = h.ime_preedit("ni", Some((0, 2)));
    assert!(h.runtime().ime_preedit_active());
    let _ = h.key_tap(AppKey::Character('r'), bare);
    assert!(
        h.state().commands.is_empty(),
        "Single-key shortcut must not hijack active IME composition"
    );
    assert!(
        h.state().scope_keys.is_empty(),
        "TYPE_TO_FILTER must not hijack active IME composition"
    );
    let _ = h.ime_cancel();
    assert!(!h.runtime().ime_preedit_active());

    // 3. AddressBar 非编辑面包屑态：绝不误报 TextInputMode::Active，TYPE_TO_FILTER 正常让渡。
    h.runtime_mut().focus_node(Some(ADDR_KEY));
    assert_eq!(
        h.runtime()
            .scene()
            .focus_tree()
            .text_input_mode(FocusId::new(ADDR_KEY)),
        TextInputMode::None,
        "Non-editing AddressBar must report TextInputMode::None"
    );
    assert!(
        !h.runtime().context().is_text_input_active(),
        "Non-editing AddressBar must not report active text input to context"
    );
    let _ = h.key_tap(AppKey::Character('a'), bare);
    assert!(
        !h.state().scope_keys.is_empty(),
        "TYPE_TO_FILTER should receive character key when AddressBar is in non-editing breadcrumb mode"
    );
}
