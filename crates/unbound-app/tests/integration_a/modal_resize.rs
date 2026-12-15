//! `StandardModal` 八向对称可拖拽调尺寸、子树热区保护、视口钳制分离与双击复位集成回归测试（#1590）。

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ModalPlacement,
    ModalSizePreset, ResizableSpec, ResizeEdges, ResizeHandle, StandardAlertDialog, StandardModal,
    UiStateScope, ViewBuilder,
};
use unbound_input::{CursorKind, PointerButton};
use unbound_math::Vec2;
use unbound_widgets::{PersistKey, SurfaceStyle};

const MODAL_KEY: u64 = 0x1590_0001;
const MODAL_CARD_KEY: u64 = 0x1590_0002;
const MODAL_SCRIM_KEY: u64 = 0x1590_0003;
const MODAL_CLOSE_KEY: u64 = 0x1590_0004;
const MODAL_BODY_KEY: u64 = 0x1590_0005;

const ALERT_KEY: u64 = 0x1590_0100;
const ALERT_CARD_KEY: u64 = 0x1590_0101;

struct ResizableModalApp {
    placement: ModalPlacement,
    size: ModalSizePreset,
    spec: ResizableSpec,
    scrim_dismissible: bool,
    scrim_clicks: usize,
    close_clicks: usize,
}

impl ResizableModalApp {
    fn new(spec: ResizableSpec) -> Self {
        Self {
            placement: ModalPlacement::Center,
            size: ModalSizePreset::Md,
            spec,
            scrim_dismissible: true,
            scrim_clicks: 0,
            close_clicks: 0,
        }
    }
}

impl Application for ResizableModalApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        true
    }

    fn reduce(
        &mut self,
        open: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == MODAL_SCRIM_KEY {
                self.scrim_clicks += 1;
                return EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            if node == MODAL_CLOSE_KEY {
                self.close_clicks += 1;
                *open = false;
                return EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, open: &Self::State, ui: &mut ViewBuilder<'_>) {
        if !*open {
            return;
        }
        let modal = StandardModal::new(MODAL_KEY, self.size)
            .title("Resizable Modal")
            .card_key(MODAL_CARD_KEY)
            .scrim_key(MODAL_SCRIM_KEY)
            .close_key(MODAL_CLOSE_KEY)
            .scrim_dismissible(self.scrim_dismissible)
            .placement(self.placement)
            .with_resizable(self.spec.clone());
        ui.modal(modal, |body| {
            body.text_wrapped(MODAL_BODY_KEY, "Modal resize test body", 14.0, 400);
        });
    }
}

fn drag_modal_handle(rt: &mut AppRuntime<ResizableModalApp>, from: Vec2, to: Vec2) {
    let _ = rt.pointer_move(from);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_down(from, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_move(to);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_up(to, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
}

#[test]
fn centered_modal_symmetric_eight_way_resize_preserves_center_and_preview_commit_isolation() {
    let persist_key = PersistKey::new("popup/test/modal-symmetric");
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0));
    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec), viewport);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let initial_rect = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("modal card must lay out");
    let expected_center = Vec2::new(viewport.x * 0.5, viewport.y * 0.5);
    assert!((initial_rect.center().x - expected_center.x).abs() <= 0.5);
    assert!((initial_rect.center().y - expected_center.y).abs() <= 0.5);

    // 1. 拖拽右边 +40px：对称扩展宽度 +80px，中心点保持不变；拖拽中仅 Preview 不落库不置脏标。
    let right_handle_pt = Vec2::new(initial_rect.max().x - 2.0, initial_rect.center().y);
    let right_drag_to = Vec2::new(right_handle_pt.x + 40.0, right_handle_pt.y);

    let _ = rt.pointer_move(right_handle_pt);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.context().cursor, CursorKind::ResizeEastWest);

    let _ = rt.pointer_down(right_handle_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.is_popup_resizing());
    assert!(rt.is_popup_resizing_node(MODAL_KEY));

    let _ = rt.pointer_move(right_drag_to);
    let _ = rt.frame(1.0 / 60.0);

    let preview_rect = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("modal card must lay out during preview");
    assert!(
        (preview_rect.width() - (initial_rect.width() + 80.0)).abs() <= 1.0,
        "symmetric right drag +40px must widen by +80px: got {} vs {}",
        preview_rect.width(),
        initial_rect.width() + 80.0
    );
    assert!((preview_rect.height() - initial_rect.height()).abs() <= 1.0);
    assert!(
        (preview_rect.center().x - expected_center.x).abs() <= 0.5
            && (preview_rect.center().y - expected_center.y).abs() <= 0.5,
        "center must stay invariant during drag: got {:?}",
        preview_rect.center()
    );
    // Preview vs Commit 隔离：释放前不得写入持久化快照或置位脏标。
    assert!(!rt.is_persisted_popup_sizes_dirty());
    assert!(rt.export_persisted_ui_state().popup_sizes.is_empty());

    // 释放指针提交。
    let _ = rt.pointer_up(right_drag_to, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.is_popup_resizing());
    assert!(rt.is_persisted_popup_sizes_dirty());
    assert_eq!(rt.app().scrim_clicks, 0);

    let committed_rect = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("modal card must lay out after commit");
    assert!((committed_rect.width() - (initial_rect.width() + 80.0)).abs() <= 1.0);
    assert!((committed_rect.center().x - expected_center.x).abs() <= 0.5);
    assert!((committed_rect.center().y - expected_center.y).abs() <= 0.5);

    let snapshot = rt.export_persisted_ui_state();
    let saved = snapshot
        .popup_sizes
        .get(&persist_key)
        .expect("committed size must be exported in popup_sizes");
    assert!((saved.width - committed_rect.width()).abs() <= 1.0);
    assert!((saved.height - committed_rect.height()).abs() <= 1.0);

    // 2. 覆盖剩余方向（左上角、右上角、左下角、右下角、左边、上边、下边）对称缩放且中心点不变。
    let cases: [(Vec2, Vec2, Vec2); 7] = [
        // TopLeft (-20, -15) => (+40, +30)
        (
            Vec2::new(0.0, 0.0),
            Vec2::new(-20.0, -15.0),
            Vec2::new(40.0, 30.0),
        ),
        // TopRight (-10, +10) => (-20, -20)
        (
            Vec2::new(1.0, 0.0),
            Vec2::new(-10.0, 10.0),
            Vec2::new(-20.0, -20.0),
        ),
        // BottomLeft (+15, +20) => (-30, +40)
        (
            Vec2::new(0.0, 1.0),
            Vec2::new(15.0, 20.0),
            Vec2::new(-30.0, 40.0),
        ),
        // BottomRight (+10, -10) => (+20, -20)
        (
            Vec2::new(1.0, 1.0),
            Vec2::new(10.0, -10.0),
            Vec2::new(20.0, -20.0),
        ),
        // Left (-15, 0) => (+30, 0)
        (
            Vec2::new(0.0, 0.5),
            Vec2::new(-15.0, 0.0),
            Vec2::new(30.0, 0.0),
        ),
        // Top (0, -10) => (0, +20)
        (
            Vec2::new(0.5, 0.0),
            Vec2::new(0.0, -10.0),
            Vec2::new(0.0, 20.0),
        ),
        // Bottom (0, +10) => (0, +20)
        (
            Vec2::new(0.5, 1.0),
            Vec2::new(0.0, 10.0),
            Vec2::new(0.0, 20.0),
        ),
    ];
    for (anchor, delta, expected_delta) in cases {
        let (dx, dy) = (delta.x, delta.y);
        let (exp_dw, exp_dh) = (expected_delta.x, expected_delta.y);
        let before = rt.widget_rect(MODAL_CARD_KEY).expect("modal card");
        let px = if anchor.x == 0.0 {
            before.origin.x + 3.0
        } else if anchor.x == 1.0 {
            before.max().x - 3.0
        } else {
            before.center().x
        };
        let py = if anchor.y == 0.0 {
            before.origin.y + 3.0
        } else if anchor.y == 1.0 {
            before.max().y - 3.0
        } else {
            before.center().y
        };
        let from = Vec2::new(px, py);
        let to = Vec2::new(px + dx, py + dy);
        drag_modal_handle(&mut rt, from, to);

        let after = rt.widget_rect(MODAL_CARD_KEY).expect("modal card after");
        assert!(
            (after.width() - (before.width() + exp_dw)).abs() <= 1.0,
            "anchor {:?} delta ({}, {}) expected dw {}, got {} -> {}",
            anchor,
            dx,
            dy,
            exp_dw,
            before.width(),
            after.width()
        );
        assert!(
            (after.height() - (before.height() + exp_dh)).abs() <= 1.0,
            "anchor {:?} delta ({}, {}) expected dh {}, got {} -> {}",
            anchor,
            dx,
            dy,
            exp_dh,
            before.height(),
            after.height()
        );
        assert!(
            (after.center().x - expected_center.x).abs() <= 0.5
                && (after.center().y - expected_center.y).abs() <= 0.5,
            "center drifted for anchor {:?}: {:?}",
            anchor,
            after.center()
        );
    }
    assert_eq!(rt.app().scrim_clicks, 0);
}

#[test]
fn drag_handle_locks_cursor_degrades_acrylic_and_never_triggers_scrim_dismiss() {
    let spec = ResizableSpec::new(UiStateScope::Session("modal/acrylic-test".to_owned()))
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0));
    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec), viewport);
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    // 静态 Acrylic 下模态卡片存在背板模糊请求。
    assert!(
        !rt.scene().backdrops.is_empty(),
        "modal in Acrylic mode must emit backdrop request when idle"
    );

    let card_rect = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("modal card must lay out");
    let br_pt = Vec2::new(card_rect.max().x - 3.0, card_rect.max().y - 3.0);

    let _ = rt.pointer_move(br_pt);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.context().cursor, CursorKind::ResizeNorthWestSouthEast);

    let _ = rt.pointer_down(br_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    // 指针滑出卡片边界到遮罩区：Resize 光标仍锁定，且 Acrylic 降级为 Translucent（无背板模糊）。
    let far_out = Vec2::new(br_pt.x + 60.0, br_pt.y + 40.0);
    let _ = rt.pointer_move(far_out);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.context().cursor,
        CursorKind::ResizeNorthWestSouthEast,
        "resize cursor must stay locked while dragging outside handle rect"
    );
    assert!(
        rt.scene().backdrops.is_empty(),
        "modal must degrade Acrylic to Translucent (no backdrop blur) while resizing"
    );

    // 释放指针后恢复 Acrylic，且未误触遮罩点击。
    let _ = rt.pointer_up(far_out, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.scene().backdrops.is_empty(),
        "modal must restore Acrylic backdrop blur after resize ends"
    );
    assert_eq!(
        rt.app().scrim_clicks,
        0,
        "dragging resize handle must never trigger scrim click dismiss"
    );

    // 明确点击遮罩外侧区域仍正常触发 scrim 点击。
    let scrim_pt = Vec2::new(10.0, 10.0);
    let _ = rt.pointer_move(scrim_pt);
    let _ = rt.pointer_down(scrim_pt, PointerButton::Left);
    let _ = rt.pointer_up(scrim_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.app().scrim_clicks, 1);
}

#[test]
fn temporary_viewport_shrink_clamps_effective_size_without_polluting_desired_size() {
    let persist_key = PersistKey::new("popup/test/modal-clamp");
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0));
    let large_vp = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec), large_vp);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let init = rt.widget_rect(MODAL_CARD_KEY).expect("initial layout");
    let br_pt = Vec2::new(init.max().x - 3.0, init.max().y - 3.0);
    drag_modal_handle(&mut rt, br_pt, Vec2::new(br_pt.x + 80.0, br_pt.y + 160.0));

    let desired_rect = rt.widget_rect(MODAL_CARD_KEY).expect("resized layout");
    let desired_w = desired_rect.width();
    let desired_h = desired_rect.height();
    assert!(desired_w > 650.0 && desired_h > 480.0);

    // 主窗口临时缩小至 500×360：有效尺寸钳制至 viewport - 32px（468×328）。
    rt.resize(Vec2::new(500.0, 360.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);
    let clamped_rect = rt.widget_rect(MODAL_CARD_KEY).expect("clamped layout");
    assert!(
        clamped_rect.width() <= 500.0 - 32.0 + 0.5,
        "clamped width {} must not exceed vp - 32",
        clamped_rect.width()
    );
    assert!(
        clamped_rect.height() <= 360.0 - 32.0 + 0.5,
        "clamped height {} must not exceed vp - 32",
        clamped_rect.height()
    );

    // 持久化快照中的 desired_size 绝不被视口临时钳制污染。
    let saved_during_shrink = rt
        .export_persisted_ui_state()
        .popup_sizes
        .get(&persist_key)
        .copied()
        .expect("desired_size must remain in snapshot");
    assert!((saved_during_shrink.width - desired_w).abs() <= 1.0);
    assert!((saved_during_shrink.height - desired_h).abs() <= 1.0);

    // 主窗口恢复大尺寸后，模态框自动恢复用户提交的 desired_size。
    rt.resize(large_vp);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);
    let restored_rect = rt.widget_rect(MODAL_CARD_KEY).expect("restored layout");
    assert!((restored_rect.width() - desired_w).abs() <= 1.0);
    assert!((restored_rect.height() - desired_h).abs() <= 1.0);
}

#[test]
fn double_click_edge_resets_default_size_and_marks_persistent_dirty() {
    let persist_key = PersistKey::new("popup/test/modal-dblclick-reset");
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0));
    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec), viewport);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let default_rect = rt.widget_rect(MODAL_CARD_KEY).expect("default layout");
    let right_pt = Vec2::new(default_rect.max().x - 2.0, default_rect.center().y);
    drag_modal_handle(&mut rt, right_pt, Vec2::new(right_pt.x + 60.0, right_pt.y));

    let enlarged_rect = rt.widget_rect(MODAL_CARD_KEY).expect("enlarged layout");
    assert!((enlarged_rect.width() - (default_rect.width() + 120.0)).abs() <= 1.0);
    assert!(rt.take_persisted_popup_sizes_dirty());
    assert!(!rt.is_persisted_popup_sizes_dirty());

    // 在新右边缘双击复位默认尺寸。
    let new_right_pt = Vec2::new(enlarged_rect.max().x - 2.0, enlarged_rect.center().y);
    let _ = rt.pointer_move(new_right_pt);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_down(new_right_pt, PointerButton::Left);
    let _ = rt.pointer_up(new_right_pt, PointerButton::Left);
    let _ = rt.frame(0.05);
    let _ = rt.pointer_down(new_right_pt, PointerButton::Left);
    let _ = rt.pointer_up(new_right_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let reset_rect = rt.widget_rect(MODAL_CARD_KEY).expect("reset layout");
    assert!(
        (reset_rect.width() - default_rect.width()).abs() <= 1.0,
        "double-click must reset width to default: got {} vs {}",
        reset_rect.width(),
        default_rect.width()
    );
    assert!((reset_rect.height() - default_rect.height()).abs() <= 1.0);
    assert!(
        rt.is_persisted_popup_sizes_dirty(),
        "double-click reset on Persistent scope must mark persistent dirty"
    );
    assert!(
        !rt.export_persisted_ui_state()
            .popup_sizes
            .contains_key(&persist_key),
        "reset must remove persisted popup size entry"
    );
    assert_eq!(rt.app().scrim_clicks, 0);
}

#[test]
fn double_click_reset_disabled_preserves_resized_size() {
    let persist_key = PersistKey::new("popup/test/modal-no-dblclick");
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key))
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0))
        .with_double_click_reset(false);
    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec), viewport);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let default_rect = rt.widget_rect(MODAL_CARD_KEY).expect("default layout");
    let right_pt = Vec2::new(default_rect.max().x - 2.0, default_rect.center().y);
    drag_modal_handle(&mut rt, right_pt, Vec2::new(right_pt.x + 50.0, right_pt.y));

    let enlarged_rect = rt.widget_rect(MODAL_CARD_KEY).expect("enlarged layout");
    assert!((enlarged_rect.width() - (default_rect.width() + 100.0)).abs() <= 1.0);
    let _ = rt.take_persisted_popup_sizes_dirty();

    let new_right_pt = Vec2::new(enlarged_rect.max().x - 2.0, enlarged_rect.center().y);
    let _ = rt.pointer_move(new_right_pt);
    let _ = rt.pointer_down(new_right_pt, PointerButton::Left);
    let _ = rt.pointer_up(new_right_pt, PointerButton::Left);
    let _ = rt.frame(0.05);
    let _ = rt.pointer_down(new_right_pt, PointerButton::Left);
    let _ = rt.pointer_up(new_right_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    let after_rect = rt.widget_rect(MODAL_CARD_KEY).expect("after dblclick");
    assert!((after_rect.width() - enlarged_rect.width()).abs() <= 1.0);
    assert!(!rt.is_persisted_popup_sizes_dirty());
}

#[test]
fn docked_right_modal_resizes_single_edge_from_free_side_and_ephemeral_resets_on_reopen() {
    let spec = ResizableSpec::new(UiStateScope::Ephemeral)
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0));
    let mut app = ResizableModalApp::new(spec);
    app.placement = ModalPlacement::DockedRight { margin: 16.0 };
    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(app, viewport);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let init = rt.widget_rect(MODAL_CARD_KEY).expect("docked right layout");
    assert!((init.max().x - (viewport.x - 16.0)).abs() <= 0.5);

    // 拖拽自由左侧边向左 -40px：SingleEdge 模式宽度增加 +40px，右侧依然贴边在 viewport.x - 16。
    let left_pt = Vec2::new(init.origin.x + 2.0, init.center().y);
    drag_modal_handle(&mut rt, left_pt, Vec2::new(left_pt.x - 40.0, left_pt.y));

    let resized = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("resized docked modal");
    assert!(
        (resized.width() - (init.width() + 40.0)).abs() <= 1.0,
        "DockedRight single-edge drag -40px must widen by +40px: got {} vs {}",
        resized.width(),
        init.width() + 40.0
    );
    assert!((resized.max().x - (viewport.x - 16.0)).abs() <= 0.5);

    // 关闭再重开：`Ephemeral` 作用域自动清理，恢复默认宽度。
    *rt.state_mut() = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.widget_rect(MODAL_CARD_KEY).is_none(),
        "modal must unmount when closed"
    );
    *rt.state_mut() = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let reopened = rt.widget_rect(MODAL_CARD_KEY).expect("reopened layout");
    assert!(
        (reopened.width() - init.width()).abs() <= 1.0,
        "Ephemeral modal must reset to default size after close/reopen"
    );
}

#[test]
fn alert_dialog_does_not_mount_resize_handles() {
    struct AlertOnlyApp;

    impl Application for AlertOnlyApp {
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
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.alert_dialog(
                StandardAlertDialog::new(ALERT_KEY, "Confirm", "Are you sure?")
                    .card_key(ALERT_CARD_KEY),
            );
        }
    }

    let mut rt = AppRuntime::new(AlertOnlyApp, Vec2::new(1280.0, 800.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let card_rect = rt
        .widget_rect(ALERT_CARD_KEY)
        .expect("alert dialog card must lay out");
    for handle in ResizeHandle::ALL {
        let handle_key = handle.handle_node_key(ALERT_KEY);
        assert!(
            rt.widget_rect(handle_key).is_none(),
            "StandardAlertDialog must not mount resize handle {:?}",
            handle
        );
    }
    let edge_pt = Vec2::new(card_rect.max().x - 2.0, card_rect.center().y);
    let _ = rt.pointer_move(edge_pt);
    let _ = rt.frame(1.0 / 60.0);
    assert_ne!(rt.context().cursor, CursorKind::ResizeEastWest);
}

#[test]
fn zero_displacement_tap_on_shrunk_modal_edge_does_not_overwrite_desired_size() {
    let persist_key = PersistKey::new("popup/test/modal-zero-move-tap");
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0));
    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec.clone()), viewport);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    // 先拖拽放大并提交持久化 desired_size。
    let initial = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("initial modal layout");
    let right_pt = Vec2::new(initial.max().x - 2.0, initial.center().y);
    drag_modal_handle(&mut rt, right_pt, Vec2::new(right_pt.x + 80.0, right_pt.y));

    let desired_before = rt
        .resolve_popup_desired_size(MODAL_KEY, &spec)
        .expect("desired_size must be persisted after resize");
    assert!(rt.take_persisted_popup_sizes_dirty());
    assert!(!rt.is_persisted_popup_sizes_dirty());

    // 临时缩小主窗口，使当帧 effective_size 严格小于 desired_size。
    rt.resize(Vec2::new(500.0, 420.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);
    let shrunk = rt.widget_rect(MODAL_CARD_KEY).expect("shrunk modal layout");
    assert!(
        shrunk.width() < desired_before.x - 10.0,
        "expected shrunk width < desired_before.x: shrunk={shrunk:?}, desired={desired_before:?}"
    );

    // 在缩小态轻点边缘（按下 -> 零位移 Move -> 释放），不得将 effective_size 误提交覆写 desired_size。
    let tap_pt = Vec2::new(shrunk.max().x - 2.0, shrunk.center().y);
    let _ = rt.pointer_move(tap_pt);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_down(tap_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_move(tap_pt);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_up(tap_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    let desired_after = rt
        .resolve_popup_desired_size(MODAL_KEY, &spec)
        .expect("desired_size must remain intact");
    assert!(
        (desired_after.x - desired_before.x).abs() <= 0.5
            && (desired_after.y - desired_before.y).abs() <= 0.5,
        "zero-displacement tap must not overwrite desired_size: before={desired_before:?}, after={desired_after:?}"
    );
    assert!(
        !rt.is_persisted_popup_sizes_dirty(),
        "zero-displacement tap must not mark persistent popup sizes dirty"
    );

    // 恢复大视口后应还原原始 desired_size。
    rt.resize(viewport);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);
    let restored = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("restored modal layout");
    assert!(
        (restored.width() - desired_before.x).abs() <= 1.0,
        "restored width must match original desired_size: restored={restored:?}, desired={desired_before:?}"
    );
}

#[test]
fn unmounting_modal_mid_resize_drag_cancels_session_and_clears_cursor_and_native_suppression() {
    let spec = ResizableSpec::new(UiStateScope::Session("modal-unmount-mid-drag".to_owned()))
        .with_size_bounds(Vec2::new(280.0, 200.0), Vec2::new(960.0, 720.0));
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let initial = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("initial modal layout");
    let right_pt = Vec2::new(initial.max().x - 2.0, initial.center().y);
    let _ = rt.pointer_move(right_pt);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_down(right_pt, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(right_pt.x + 24.0, right_pt.y));
    let _ = rt.frame(1.0 / 60.0);

    assert!(rt.is_popup_resizing());
    assert!(rt.is_native_popup_sync_suppressed());
    assert_eq!(rt.context().cursor, CursorKind::ResizeEastWest);

    // 拖拽途中外部状态直接卸载模态框：帧重建后必须自动取消会话并解除光标与原生窗抑制。
    *rt.state_mut() = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    assert!(
        !rt.is_popup_resizing(),
        "unmounting modal mid-drag must cancel popup_resize_session"
    );
    assert!(
        !rt.is_native_popup_sync_suppressed(),
        "unmounting modal mid-drag must clear SyncNativePopup suppression"
    );
    assert_ne!(
        rt.context().cursor,
        CursorKind::ResizeEastWest,
        "unmounting modal mid-drag must release resize cursor override"
    );
}
