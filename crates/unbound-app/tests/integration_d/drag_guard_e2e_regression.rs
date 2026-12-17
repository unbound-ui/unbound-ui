//! L2 无头端到端防误触拖拽守卫回归测试（ADR-0140 / `#2068`）。
//!
//! 全部用例基于显式单调时间戳 `now_ms: u64` 确定性驱动，零 `std::thread::sleep`，
//! 零 `#[cfg(test)]` 门控绕过，覆盖：
//! 1. 快速误甩静默取消（`AccidentalQuickRelease`）与 HUD `Arming` 视觉态；
//! 2. 末帧擦过回收站高危落点拦截（`TargetDwellNotMet`）与 `500ms` 武装签发唯一 `DropCommitGrant`；
//! 3. 拖回原点取消（`ReturnedToOrigin` / HUD `OriginCancel`）与源同源拦截（`SelfDrop`）；
//! 4. 双击窗口大位移提前解锁；
//! 5. 右键/`Alt` 交互菜单模式豁免（`InteractiveMenu`）；
//! 6. 统一重排会话（`ReorderDragSession` / `ReorderableListController`）防误触与 `Esc` 取消；
//! 7. `AppRuntime` 与 `WorkspaceDragCoordinator` 的 `Esc`/右键/`CaptureLost`/`DragWatchdog` 原子清空；
//! 8. `DirectManipulation`（`SplitPane`）0ms 零延迟回归与 ADR-0067 标签拖拽零 HUD 隔离；
//! 9. `OutboundExternal`（OLE + Linux XDND）延迟外拖交棒门控与跨窗/回窗连续性。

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

    // 在第 1 行（id=10）按下指针，t = 1000ms。
    let phase = tree.begin_node_drag_press(
        10,
        Some(DropTargetId::new(900)),
        Vec2::new(40.0, 14.0),
        1000,
        1,
    );
    assert_eq!(phase, DragGuardPhase::Pending);

    // 移动 30dp 到第 2 行（id=20），此时 t = 1120ms（仅 120ms < 220ms），处于 Arming。
    let (phase_move, hit, _) = tree.update_node_drag_pointer(
        &desc,
        Vec2::new(40.0, 44.0),
        DropSafetyClass::Mutating,
        DropEffect::Move,
        1120,
    );
    assert_eq!(phase_move, DragGuardPhase::Arming);
    assert_eq!(hit, Some(20));

    // HUD 投影 Arming 视觉态与英文默认文案。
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

    // t = 1180ms（< 220ms）提前松手：裁决 AccidentalQuickRelease，绝不签发 DropCommitGrant。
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

    // 起拖并完成意图武装（t=1000 -> t=1300，位移 100dp）。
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
        guard.on_pointer_move([160.0, 20.0], 1300),
        DragGuardPhase::Armed
    );

    // 末帧擦入回收站区域（t=1310ms），经过 DropTarget 协商返回 Destructive。
    let ctx = DropContext {
        pointer: [240.0, 40.0],
        modifiers: DragModifiers::default(),
        same_volume: true,
        is_external: false,
    };
    let resp = file_drop_state.negotiate_with_guard(&trash_desc, &payload, &ctx, &mut guard, 1310);
    assert!(matches!(
        resp,
        DropResponse::Accept {
            safety: DropSafetyClass::Destructive,
            ..
        }
    ));

    // t=1326ms（仅停留 16ms）视觉态为 DwellConfirming(destructive=true)，HUD 警示文案。
    let vis = guard.visual_state(1326).expect("destructive dwell visual");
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

    // 仅停留 16ms 松手：拦截为 TargetDwellNotMet。
    let mut quick_guard = guard.clone();
    let brushed_verdict =
        quick_guard.evaluate_release([240.0, 40.0], Some(trash_desc.target_id), &resp, 1326);
    assert_eq!(
        brushed_verdict,
        DropCommitVerdict::Cancel(DragGuardCancelReason::TargetDwellNotMet)
    );

    // 停留满 500ms（t=1810ms）后松手：签发唯一 DropCommitGrant，FileDropState 凭凭证放行。
    let ok_verdict = guard.evaluate_release([240.0, 40.0], Some(trash_desc.target_id), &resp, 1810);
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
    // 1. 拖回原点取消（ReturnedToOrigin）与自落拦截（SelfDrop）通过 GenericDataTable 与 VirtualMasonry 验证。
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
    // 折返原点 10dp（<= 14.0dp）：HUD 投影 OriginCancel，松手裁决 ReturnedToOrigin。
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

    // 自落拦截（VirtualMasonryDragState：源容器 500 落回 500）。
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

    // 2. 双击窗口（280ms）内小位移保持 Pending，大位移（>= 18.0dp）提前解锁。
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

    // 3. 右键 / Alt 交互菜单豁免（InteractiveMenu）：8dp 起拖后立即 Armed，0ms 停留即可提交。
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

    // 4. 统一 TreeViewDropTarget 协商验证（只读拒绝）。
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

    // 场景 A：Esc 原子清空 AppRuntime 的 DragGuardSession + DragSessionArbitrator。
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

    // 场景 B：右键按下原子清空活跃非菜单拖拽。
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

    // 场景 B2（M3 回归）：InteractiveMenu 菜单模式即使仲裁器持有活跃拖拽锁，右键按下也不得短路误取消。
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

    // 场景 C：CaptureLost（cancel_pointer）原子清空。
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

    // 场景 D：WorkspaceDragCoordinator 经 DragWatchdog / cancel_active_drag 原子清空。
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
    let _ = coord.drag_guard_mut().on_pointer_move([80.0, 0.0], 420);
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
    // 1. DirectManipulation（SplitPane）0ms 即刻进入 Armed 且不投射防误触 HUD。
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

    // 2. ADR-0067：WorkspaceTopology（TabDrag）严禁投射防误触 HUD。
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

    // 3. 统一 ReorderDragSession 与 ReorderableListController 共享 6.0dp + 120ms + 原点取消。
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
    // 50ms < 120ms 快速松手被守卫拦截，不提交移动。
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

    // Pending 阶段：严禁交棒系统级外拖。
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

    // Arming 且未越出本窗：仍禁止交棒。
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

    // 越过本窗边界或晋升 Armed 后：允许延迟外拖交棒。
    assert_eq!(
        guard.on_pointer_move([40.0, 10.0], 1300),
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

    // 跨窗离窗再折返本进程原窗：已 Armed 会话绝不回退至 Arming。
    guard.notify_window_transition(false);
    guard.notify_window_transition(true);
    assert_eq!(guard.phase(), DragGuardPhase::Armed);
    let _ = WindowId::new(1);
}
