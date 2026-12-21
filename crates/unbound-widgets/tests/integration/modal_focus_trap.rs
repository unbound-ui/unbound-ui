//! 模态框捕获键盘焦点并吞掉指向背景的点击测试。
//!
//! 两部分一起测试，因为它们是同一个契约：对话框打开时，其后的界面必须处于非活动状态。
//! 焦点测试驱动真实的 [`FocusManager`] 与 [`FocusTree`]；指针测试在 [`TestApp`] 中安装真实遮罩命中区域并穿透点击。

use unbound_a11y::Semantics;
use unbound_headless::driver::TestApp;
use unbound_input::{
    FocusCause, FocusId, FocusKey, FocusManager, FocusNode, FocusScope, FocusTrapLevel, FocusTree,
    HitRegion, ScopeId, TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::modal::ModalFocus;
use unbound_widgets::{ControlState, ModalDesc, emit_modal};

fn viewport() -> Rect {
    Rect::new(0.0, 0.0, 1280.0, 720.0)
}

fn build_modal_tree(bg_nodes: &[u64], modal_scope: ScopeId, modal_nodes: &[u64]) -> FocusTree {
    let mut tree = FocusTree::new();
    for &id in bg_nodes {
        tree.push_node(FocusNode::new(FocusId::new(id)));
    }
    tree.begin_scope(FocusScope::new(modal_scope).with_navigation(TabNavigationMode::Cycle));
    for &id in modal_nodes {
        tree.push_node(FocusNode::new(FocusId::new(id)));
    }
    tree.end_scope();
    tree
}

#[test]
fn tab_cannot_escape_a_modal_focus_scope() {
    let modal_scope = ScopeId::from_raw(100);
    let modal = emit_modal(
        100,
        viewport(),
        &ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0)),
        modal_scope,
        ControlState::default(),
    );

    let tree = build_modal_tree(&[1, 2, 3], modal_scope, &[10, 11, 12]);
    let mut focus = FocusManager::default();
    focus.push_trap(
        modal.entry.focus_scope.expect("modal has scope"),
        FocusTrapLevel::Modal,
    );
    focus.reconcile(&tree);

    let expected = [FocusId::new(10), FocusId::new(11), FocusId::new(12)];
    for _ in 0..10 {
        let changed = focus
            .handle_key(&tree, FocusKey::Tab)
            .expect("modal has focusables");
        let focused = changed.to.expect("focused target");
        assert!(expected.contains(&focused), "escaped to {focused}");
    }
    for _ in 0..10 {
        let changed = focus
            .handle_key(&tree, FocusKey::ShiftTab)
            .expect("modal has focusables");
        let focused = changed.to.expect("focused target");
        assert!(expected.contains(&focused), "escaped to {focused}");
    }
}

#[test]
fn blur_drops_focus_but_the_trap_still_holds_the_next_tab() {
    let modal_scope = ScopeId::from_raw(100);
    let modal = emit_modal(
        100,
        viewport(),
        &ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0)),
        modal_scope,
        ControlState::default(),
    );
    let tree = build_modal_tree(&[1, 2], modal_scope, &[10, 11]);
    let mut focus = FocusManager::default();
    focus.push_trap(
        modal.entry.focus_scope.expect("modal has scope"),
        FocusTrapLevel::Modal,
    );
    focus.reconcile(&tree);

    focus.blur();
    assert_eq!(focus.focused(), None);
    let changed = focus
        .handle_key(&tree, FocusKey::Tab)
        .expect("trap is populated");
    let focused = changed.to.expect("focused target");
    assert!(
        [FocusId::new(10), FocusId::new(11)].contains(&focused),
        "escaped to {focused}"
    );
}

#[test]
fn clicking_the_scrim_never_reaches_the_background_button() {
    const BUTTON: u64 = 7;
    let modal = emit_modal(
        100,
        viewport(),
        &ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0)).with_label("Settings"),
        ScopeId::from_raw(100),
        ControlState::default(),
    );

    let mut app = TestApp::new((1280.0, 720.0));
    let button = HitRegion::new(
        BUTTON,
        unbound_input::HitLayer::Flow,
        0,
        Rect::new(20.0, 20.0, 200.0, 40.0),
    );
    let card = modal.output.hit.clone().expect("modal card is pickable");
    let scrim = modal.scrim.clone();
    app.install(vec![button, scrim, card], Semantics::new(1));

    // 位于背景按钮上方但在对话框卡片之外的点。
    let report = app.click(Vec2::new(100.0, 40.0));
    assert_ne!(
        report.clicked(),
        Some(BUTTON),
        "the scrim must intercept the click"
    );
    assert_eq!(report.clicked(), Some(modal.scrim.node));
}

#[test]
fn clicking_inside_the_card_targets_the_card_not_the_background() {
    const BUTTON: u64 = 7;
    let modal = emit_modal(
        100,
        viewport(),
        &ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0)),
        ScopeId::from_raw(100),
        ControlState::default(),
    );
    let mut app = TestApp::new((1280.0, 720.0));
    let button = HitRegion::new(
        BUTTON,
        unbound_input::HitLayer::Flow,
        0,
        Rect::new(20.0, 20.0, 200.0, 40.0),
    );
    let card = modal.output.hit.clone().expect("modal card is pickable");
    let scrim = modal.scrim.clone();
    app.install(vec![button, scrim, card], Semantics::new(1));

    let report = app.click(Vec2::new(640.0, 360.0));
    assert_eq!(report.clicked(), Some(100));
}

#[test]
fn opening_a_modal_saves_the_focused_key_and_closing_restores_it() {
    let modal_scope = ScopeId::from_raw(100);
    let tree = build_modal_tree(&[1, 2, 3], modal_scope, &[10, 11]);
    let mut focus = FocusManager::default();
    focus.request_focus_in_tree(&tree, FocusId::new(2), FocusCause::Keyboard);
    assert_eq!(focus.focused(), Some(FocusId::new(2)));

    let mut stack = ModalFocus::new();
    stack.open(&mut focus, modal_scope);
    focus.reconcile(&tree);
    assert_eq!(stack.scopes(), &[modal_scope]);
    assert_eq!(focus.active_modal_scope(), Some(modal_scope));
    assert!(focus.is_allowed_by_trap(&tree, FocusId::new(10)));
    assert!(!focus.is_allowed_by_trap(&tree, FocusId::new(2)));

    assert_eq!(stack.close(&mut focus, &tree), Some(FocusId::new(2)));
    assert!(focus.active_modal_scope().is_none(), "the trap is gone");
    assert_eq!(
        focus.focused(),
        Some(FocusId::new(2)),
        "focus returns to the trigger"
    );
    assert_eq!(stack.depth(), 0);
}

#[test]
fn nested_modals_restore_the_previous_dialog_focus() {
    let modal_a = ScopeId::from_raw(100);
    let modal_b = ScopeId::from_raw(200);
    let mut tree = FocusTree::new();
    tree.push_node(FocusNode::new(FocusId::new(1)));
    tree.push_node(FocusNode::new(FocusId::new(2)));
    tree.begin_scope(FocusScope::new(modal_a).with_navigation(TabNavigationMode::Cycle));
    tree.push_node(FocusNode::new(FocusId::new(10)));
    tree.push_node(FocusNode::new(FocusId::new(11)));
    tree.begin_scope(FocusScope::new(modal_b).with_navigation(TabNavigationMode::Cycle));
    tree.push_node(FocusNode::new(FocusId::new(20)));
    tree.end_scope();
    tree.end_scope();

    let mut focus = FocusManager::default();
    focus.request_focus_in_tree(&tree, FocusId::new(2), FocusCause::Keyboard);

    let mut stack = ModalFocus::new();
    stack.open(&mut focus, modal_a);
    focus.reconcile(&tree);
    assert!(
        focus
            .focused()
            .is_some_and(|key| [FocusId::new(10), FocusId::new(11)].contains(&key))
    );
    let in_modal_a = focus.focused();

    stack.open(&mut focus, modal_b);
    focus.reconcile(&tree);
    assert_eq!(stack.depth(), 2);
    assert_eq!(focus.focused(), Some(FocusId::new(20)));

    assert_eq!(stack.close(&mut focus, &tree), in_modal_a);
    assert_eq!(stack.depth(), 1);
    assert_eq!(stack.close(&mut focus, &tree), Some(FocusId::new(2)));
    assert_eq!(focus.focused(), Some(FocusId::new(2)));
}

#[test]
fn the_close_button_sits_in_the_title_bar_and_paints_two_strokes() {
    let plain = ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0));
    assert!(plain.close_button_rect().is_none(), "opt-in only");
    let plain_output = emit_modal(
        1,
        viewport(),
        &plain,
        ScopeId::from_raw(1),
        ControlState::default(),
    );
    assert_eq!(plain_output.output.surfaces.len(), 1);
    assert_eq!(
        plain_output.output.primitives.len(),
        1,
        "scrim only before surface resolve"
    );

    let dialog = ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0)).with_close_button();
    let button = dialog.close_button_rect().expect("enabled");
    assert_eq!(button.size, Vec2::new(24.0, 24.0));
    assert_eq!(button.max().x, 940.0 - 12.0, "inset from the trailing edge");
    assert!(
        dialog.title_bar_rect().contains_rect(&button),
        "the button centres in the title bar"
    );

    let output = emit_modal(
        1,
        viewport(),
        &dialog,
        ScopeId::from_raw(1),
        ControlState::default(),
    );
    assert_eq!(output.output.surfaces.len(), 1);
    assert_eq!(
        output.output.primitives.len(),
        3,
        "scrim + two cross strokes"
    );
    assert_eq!(output.output.payloads.len(), 2);
}

#[test]
fn footer_actions_are_right_aligned_and_fit_the_footer() {
    let dialog = ModalDesc::new(Rect::new(100.0, 100.0, 400.0, 300.0)).with_footer(56.0);
    let footer = dialog.footer_rect().expect("footer configured");
    assert_eq!(footer.max().y, dialog.rect.max().y);
    assert_eq!(footer.height(), 56.0);

    let actions = dialog.footer_actions(3);
    assert_eq!(actions.len(), 3);
    assert!(
        actions
            .windows(2)
            .all(|pair| pair[0].max().x < pair[1].origin.x),
        "actions read left to right"
    );
    assert!(actions.iter().all(|action| action.size.y == 32.0));
    assert!(
        actions.iter().all(|action| footer.contains_rect(action)),
        "actions stay inside the footer"
    );
}
