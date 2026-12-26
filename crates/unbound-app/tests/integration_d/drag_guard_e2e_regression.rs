use std::path::PathBuf;

use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, DragCancelReason,
    EventOutcome, Modifiers, ViewBuilder, WorkspaceDragCoordinator,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_platform::{
    InProcessFileDragSession, PlatformDragPayload, ScreenRect, XdndSourceAction, XdndSourceState,
    ZOrderHitTarget,
};
use unbound_widgets::{
    ButtonDesc, DataTableDropTarget, DragFeedbackHudSpec, DragHudTone, FileDropDesc, FileDropState,
    GenericDataTableState, MasonryDropTarget, ReorderAxis, ReorderDragSession, ReorderDropTarget,
    ReorderableListController, TreeRow, TreeViewDesc, TreeViewDropTarget, TreeViewState,
    VirtualMasonryDragState, build_drag_hud_layout,
};
use unbound_workspace::{
    ActiveDragKind, DragGuardCancelReason, DragGuardPhase, DragGuardProfile, DragGuardSession,
    DragGuardVisualState, DragModifiers, DragPayload, DropCommitVerdict, DropContext, DropEffect,
    DropResponse, DropSafetyClass, DropTargetId, WindowId, negotiate_drop_target,
};

#[derive(Default)]
struct MinimalDragApp;

impl Application for MinimalDragApp {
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

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.button(
            1001,
            ButtonDesc::new(Rect::new(0.0, 0.0, 240.0, 120.0), "Canvas"),
        );
    }
}

#[test]
fn drag_guard_blocks_quick_release_and_projects_arming_hud() {
    let mut tree = TreeViewState::new(28.0);
    let roots = [
        TreeRow::new(10, 0, false),
        TreeRow::new(20, 0, false),
        TreeRow::new(30, 0, false),
    ];
    tree.rebuild(&roots, |_| Vec::new());
    let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 120.0));

    let phase = tree.begin_node_drag_press(
        10,
        Some(DropTargetId::new(900)),
        Vec2::new(40.0, 14.0),
        1000,
        1,
    );
    assert_eq!(phase, DragGuardPhase::Pending);

    let (phase_move, hit, _) = tree.update_node_drag_pointer(
        &desc,
        Vec2::new(40.0, 44.0),
        DropSafetyClass::Mutating,
        DropEffect::Move,
        1120,
    );
    assert_eq!(phase_move, DragGuardPhase::Arming);
    assert_eq!(hit, Some(20));

    let guard_vis = tree
        .drag_guard_visual_state(1120)
        .expect("arming visual state");
    assert!(matches!(guard_vis, DragGuardVisualState::Arming { .. }));
    let hud = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Move,
        item_count: 1,
        target_label: Some("Folder B".to_owned()),
        hold_progress: None,
        reject_reason: None,
        guard_state: guard_vis,
    });
    assert_eq!(
        hud.secondary_label.as_deref(),
        Some("Keep dragging to activate")
    );
    assert_eq!(hud.tone, DragHudTone::Neutral);

    let verdict = tree.evaluate_node_drop_release(
        &desc,
        Vec2::new(40.0, 44.0),
        DropSafetyClass::Mutating,
        DropEffect::Move,
        1180,
    );
    assert_eq!(
        verdict,
        DropCommitVerdict::Cancel(DragGuardCancelReason::AccidentalQuickRelease)
    );
    assert!(tree.drop_target().is_none());
}

#[test]
fn drag_guard_blocks_last_frame_trash_brush_and_commits_after_500ms_dwell() {
    let mut file_drop_state = FileDropState::new();
    let trash_desc = FileDropDesc::new(Rect::new(200.0, 0.0, 160.0, 120.0))
        .with_target_id(DropTargetId::new(666))
        .with_safety(DropSafetyClass::Destructive);
    let payload = DragPayload::from_files(vec![PathBuf::from("/tmp/important.psd")]);
    let mut guard = DragGuardSession::new();

    guard.begin_pointer_down(
        DragGuardProfile::DataPayload,
        [20.0, 20.0],
        1000,
        1,
        Some(DropTargetId::new(1)),
        Some(DropTargetId::new(100)),
    );
    assert_eq!(
        guard.on_pointer_move([120.0, 20.0], 1050),
        DragGuardPhase::Arming
    );
    assert_eq!(
        guard.on_pointer_move([160.0, 20.0], 1340),
        DragGuardPhase::Armed
    );

    let ctx = DropContext {
        pointer: [240.0, 40.0],
        modifiers: DragModifiers::default(),
        same_volume: true,
        is_external: false,
    };
    let resp = file_drop_state.negotiate_with_guard(&trash_desc, &payload, &ctx, &mut guard, 1350);
    assert!(matches!(
        resp,
        DropResponse::Accept {
            safety: DropSafetyClass::Destructive,
            ..
        }
    ));

    let vis = guard.visual_state(1366).expect("destructive dwell visual");
    assert!(matches!(
        vis,
        DragGuardVisualState::DwellConfirming {
            destructive: true,
            ..
        }
    ));
    let hud = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Move,
        item_count: 1,
        target_label: Some("Trash".to_owned()),
        hold_progress: None,
        reject_reason: None,
        guard_state: vis,
    });
    assert_eq!(
        hud.secondary_label.as_deref(),
        Some("Hold to confirm destructive action")
    );
    assert_eq!(hud.tone, DragHudTone::Blocked);

    let mut quick_guard = guard.clone();
    let brushed_verdict =
        quick_guard.evaluate_release([240.0, 40.0], Some(trash_desc.target_id), &resp, 1366);
    assert_eq!(
        brushed_verdict,
        DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
    );

    let ok_verdict = guard.evaluate_release([240.0, 40.0], Some(trash_desc.target_id), &resp, 1850);
    let grant = ok_verdict.into_grant().expect("must issue DropCommitGrant");
    assert_eq!(grant.target_id(), trash_desc.target_id);
    assert_eq!(grant.effective_safety(), DropSafetyClass::Destructive);

    let committed = file_drop_state
        .commit_with_grant(&trash_desc, &payload, &grant)
        .expect("grant must authorize file commit");
    assert_eq!(committed, vec![PathBuf::from("/tmp/important.psd")]);
}

#[test]
fn drag_guard_origin_cancel_self_drop_double_click_unlock_and_interactive_menu() {
    let mut table = GenericDataTableState::new();
    let table_target = DataTableDropTarget::new(DropTargetId::new(200), "Table Folder");
    let payload = DragPayload::from_files(vec![PathBuf::from("/tmp/row.csv")]);
    let ctx = DropContext {
        pointer: [60.0, 60.0],
        modifiers: DragModifiers::default(),
        same_volume: true,
        is_external: false,
    };
    let resp = negotiate_drop_target(&table_target, &payload, &ctx);

    table.begin_row_drag_press(
        10,
        Some(DropTargetId::new(200)),
        Vec2::new(10.0, 10.0),
        1000,
        1,
    );
    let _ = table.update_row_drag_pointer(
        Vec2::new(80.0, 10.0),
        Some((1, DropTargetId::new(200))),
        &resp,
        1020,
    );
    let _ = table.update_row_drag_pointer(
        Vec2::new(80.0, 10.0),
        Some((1, DropTargetId::new(200))),
        &resp,
        1300,
    );
    let _ = table.update_row_drag_pointer(
        Vec2::new(20.0, 10.0),
        Some((1, DropTargetId::new(200))),
        &resp,
        1450,
    );
    assert_eq!(
        table.drag_guard_visual_state(1450),
        Some(DragGuardVisualState::OriginCancel)
    );
    let hud_origin = build_drag_hud_layout(&DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Move,
        item_count: 1,
        target_label: None,
        hold_progress: None,
        reject_reason: None,
        guard_state: DragGuardVisualState::OriginCancel,
    });
    assert_eq!(
        hud_origin.secondary_label.as_deref(),
        Some("Release to cancel")
    );
    assert_eq!(
        table.evaluate_row_drop_release(
            Vec2::new(20.0, 10.0),
            Some(DropTargetId::new(200)),
            &resp,
            1460
        ),
        DropCommitVerdict::Cancel(DragGuardCancelReason::ReturnedToOrigin)
    );

    let mut masonry_drag = VirtualMasonryDragState::new();
    let masonry_target = MasonryDropTarget::new(DropTargetId::new(500), "Gallery");
    let masonry_resp = negotiate_drop_target(&masonry_target, &payload, &ctx);
    masonry_drag.begin_item_drag_press(
        42,
        Some(DropTargetId::new(500)),
        Vec2::new(10.0, 10.0),
        2000,
        1,
    );
    let _ = masonry_drag.update_item_drag_pointer(
        Vec2::new(120.0, 10.0),
        Some(500),
        &masonry_resp,
        2020,
    );
    let _ = masonry_drag.update_item_drag_pointer(
        Vec2::new(120.0, 10.0),
        Some(500),
        &masonry_resp,
        2400,
    );
    assert_eq!(
        masonry_drag.evaluate_item_drop_release(
            Vec2::new(120.0, 10.0),
            Some(DropTargetId::new(500)),
            &masonry_resp,
            2450
        ),
        DropCommitVerdict::Cancel(DragGuardCancelReason::SelfDrop)
    );

    let mut dbl_guard = DragGuardSession::new();
    dbl_guard.begin_pointer_down(
        DragGuardProfile::DataPayload,
        [0.0, 0.0],
        3000,
        2,
        Some(DropTargetId::new(1)),
        None,
    );
    assert_eq!(
        dbl_guard.on_pointer_move([10.0, 0.0], 3080),
        DragGuardPhase::Pending
    );
    assert_eq!(
        dbl_guard.on_pointer_move([22.0, 0.0], 3090),
        DragGuardPhase::Arming
    );

    let mut menu_guard = DragGuardSession::new();
    menu_guard.begin_pointer_down(
        DragGuardProfile::InteractiveMenu,
        [0.0, 0.0],
        4000,
        1,
        Some(DropTargetId::new(1)),
        None,
    );
    assert_eq!(
        menu_guard.on_pointer_move([5.0, 0.0], 4010),
        DragGuardPhase::Pending
    );
    assert_eq!(
        menu_guard.on_pointer_move([10.0, 0.0], 4020),
        DragGuardPhase::Armed
    );
    let menu_resp = DropResponse::Accept {
        effect: DropEffect::Move,
        target_label: "Context Menu".to_owned(),
        highlight_rect: None,
        safety: DropSafetyClass::InteractiveMenu,
    };
    menu_guard.update_hover(Some(DropTargetId::new(77)), &menu_resp, 4020);
    assert!(
        menu_guard
            .evaluate_release([10.0, 0.0], Some(DropTargetId::new(77)), &menu_resp, 4020)
            .is_commit()
    );

    let ro_tree = TreeViewDropTarget::new(DropTargetId::new(88), "System").with_read_only(true);
    assert!(matches!(
        negotiate_drop_target(&ro_tree, &payload, &ctx),
        DropResponse::Reject { .. }
    ));
}

#[test]
fn runtime_esc_right_click_capture_lost_and_watchdog_atomically_clear_drag_guard() {
    let mut rt = AppRuntime::new(MinimalDragApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    assert!(rt.begin_item_reorder(10, 42).is_ok());
    rt.drag_guard_mut().begin_pointer_down(
        DragGuardProfile::LayoutReorder,
        [10.0, 10.0],
        100,
        1,
        None,
        None,
    );
    assert_eq!(
        rt.drag_guard_mut().on_pointer_move([40.0, 10.0], 150),
        DragGuardPhase::Arming
    );
    assert_eq!(
        rt.drag_guard_mut().on_pointer_move([40.0, 10.0], 300),
        DragGuardPhase::Armed
    );
    let dirty = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(
        dirty != DirtyFlags::NONE,
        "Escape must mark dirty on active drag cancel"
    );
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    assert_eq!(rt.drag_guard().phase(), DragGuardPhase::Idle);

    assert!(rt.begin_item_reorder(10, 43).is_ok());
    rt.drag_guard_mut().begin_pointer_down(
        DragGuardProfile::DataPayload,
        [10.0, 10.0],
        300,
        1,
        None,
        None,
    );
    let _ = rt.drag_guard_mut().on_pointer_move([50.0, 10.0], 600);
    let _ = rt.pointer_down(Vec2::new(50.0, 10.0), PointerButton::Right);
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    assert_eq!(rt.drag_guard().phase(), DragGuardPhase::Idle);

    assert!(rt.begin_item_reorder(10, 45).is_ok());
    rt.drag_guard_mut().begin_pointer_down(
        DragGuardProfile::InteractiveMenu,
        [10.0, 10.0],
        610,
        1,
        None,
        None,
    );
    let _ = rt.drag_guard_mut().on_pointer_move([50.0, 10.0], 650);
    assert!(rt.drag_guard().is_armed());
    let _ = rt.pointer_down(Vec2::new(50.0, 10.0), PointerButton::Right);
    assert_ne!(
        rt.active_drag_kind(),
        ActiveDragKind::None,
        "InteractiveMenu drag must be exempted from right-click cancel"
    );
    assert!(rt.drag_guard().is_armed());
    let _ = rt.cancel_active_drag_session();

    assert!(rt.begin_item_reorder(10, 44).is_ok());
    rt.drag_guard_mut().begin_pointer_down(
        DragGuardProfile::DataPayload,
        [10.0, 10.0],
        700,
        1,
        None,
        None,
    );
    let _ = rt.drag_guard_mut().on_pointer_move([50.0, 10.0], 1000);
    let _ = rt.cancel_pointer();
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    assert_eq!(rt.drag_guard().phase(), DragGuardPhase::Idle);

    let mut coord = WorkspaceDragCoordinator::new();
    coord.drag_guard_mut().begin_pointer_down(
        DragGuardProfile::DataPayload,
        [0.0, 0.0],
        100,
        1,
        None,
        None,
    );
    let _ = coord.drag_guard_mut().on_pointer_move([60.0, 0.0], 150);
    let _ = coord.drag_guard_mut().on_pointer_move([80.0, 0.0], 440);
    assert!(coord.drag_guard().is_armed());
    let _ = coord.cancel_active_drag(DragCancelReason::EscapeKey);
    assert_eq!(coord.active_drag_kind(), ActiveDragKind::None);
    assert_eq!(coord.drag_guard().phase(), DragGuardPhase::Idle);
    assert_eq!(
        coord.last_cancel_reason(),
        Some(DragCancelReason::EscapeKey)
    );
}

#[test]
fn direct_manipulation_zero_latency_and_adr0067_tab_drag_hud_isolation() {
    let mut dm_guard = DragGuardSession::new();
    assert_eq!(
        dm_guard.begin_pointer_down(
            DragGuardProfile::DirectManipulation,
            [400.0, 300.0],
            1000,
            1,
            None,
            None,
        ),
        DragGuardPhase::Armed
    );
    assert_eq!(
        dm_guard.on_pointer_move([402.0, 300.0], 1000),
        DragGuardPhase::Armed
    );
    assert_eq!(dm_guard.visual_state(1000), None);

    let mut tab_guard = DragGuardSession::new();
    assert_eq!(
        tab_guard.begin_pointer_down(
            DragGuardProfile::WorkspaceTopology,
            [100.0, 12.0],
            1000,
            1,
            None,
            None,
        ),
        DragGuardPhase::Armed
    );
    assert_eq!(tab_guard.visual_state(1200), None);

    let mut reorder = ReorderDragSession::new(ReorderAxis::Vertical);
    reorder.begin_press_at("nav:files", Vec2::new(20.0, 20.0), 1000);
    let _ = reorder.update_pointer_at(Vec2::new(20.0, 60.0), 1050);
    reorder.set_drop_target(Some(ReorderDropTarget::new(
        "nav:tags",
        unbound_widgets::DropPlacement::After,
    )));
    assert!(reorder.cancel());
    assert!(!reorder.is_dragging());

    let mut list_ctrl = ReorderableListController::new();
    let rects = [
        (1, Rect::new(0.0, 0.0, 200.0, 40.0)),
        (2, Rect::new(0.0, 44.0, 200.0, 40.0)),
    ];
    list_ctrl.begin_pointer_press_at(1, 0, Vec2::new(10.0, 20.0), "Item 1", false, 2000);
    let out_start = list_ctrl.update_pointer_move_at(Vec2::new(10.0, 70.0), &rects, 2020);
    assert_eq!(out_start.begin_drag_item, Some(1));
    let out_early = list_ctrl.finish_pointer_release_at(&[1, 2], 2050);
    assert!(out_early.moved.is_none());
    assert!(out_early.cancel_drag);
}

#[test]
fn outbound_external_handoff_gated_by_drag_guard_and_preserves_armed_across_windows() {
    let mut guard = DragGuardSession::new();
    let mut ole_session = InProcessFileDragSession::new();
    let mut xdnd = XdndSourceState::default();

    let payload = PlatformDragPayload::from_files(vec![PathBuf::from("/tmp/export.png")]);
    assert!(ole_session.begin_guarded(100, payload, 1, (10, 10)));
    xdnd.begin_guarded(10, vec![99]);

    guard.begin_pointer_down(
        DragGuardProfile::DataPayload,
        [10.0, 10.0],
        1000,
        1,
        None,
        None,
    );
    assert!(!guard.can_start_outbound_external_drag(false));
    assert!(!guard.can_start_outbound_external_drag(true));

    assert_eq!(
        guard.on_pointer_move([25.0, 10.0], 1050),
        DragGuardPhase::Arming
    );
    assert!(!guard.can_start_outbound_external_drag(false));
    let _ = ole_session.update_pointer(
        (900, 300),
        unbound_platform::Modifiers::default(),
        &ZOrderHitTarget::ExternalWindow {
            hwnd: 999,
            process_id: 7777,
            rect: ScreenRect::new(800, 0, 500, 500),
        },
    );
    ole_session.set_outbound_guard_allowed(guard.can_start_outbound_external_drag(false));
    assert!(!ole_session.should_handoff_to_external_ole());
    assert!(xdnd.on_pointer_motion(Some(20), 5, 900, 300).is_empty());

    assert_eq!(
        guard.on_pointer_move([40.0, 10.0], 1340),
        DragGuardPhase::Armed
    );
    assert!(guard.can_start_outbound_external_drag(false));
    ole_session.set_outbound_guard_allowed(guard.can_start_outbound_external_drag(true));
    assert!(ole_session.should_handoff_to_external_ole());

    xdnd.set_outbound_guard_allowed(guard.can_start_outbound_external_drag(true));
    let xdnd_actions = xdnd.on_pointer_motion(Some(20), 5, 900, 300);
    assert!(xdnd_actions.iter().any(|a| matches!(
        a,
        XdndSourceAction::SendEnter {
            target_window: 20,
            ..
        }
    )));

    guard.notify_window_transition(false);
    guard.notify_window_transition(true);
    assert_eq!(guard.phase(), DragGuardPhase::Armed);
    let _ = WindowId::new(1);
}
