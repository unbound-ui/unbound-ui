//! `StandardModal` 八向对称可拖拽调尺寸、子树热区保护、视口钳制分离与双击复位集成回归测试（#1590）。

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ModalPlacement,
    ModalSizePreset, PopupMaxSizePolicy, ResizableSpec, ResizeEdges, ResizeHandle,
    StandardAlertDialog, StandardModal, UiStateScope, ViewBuilder,
};
use unbound_input::{CursorKind, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_widgets::avoidance::ExclusionZone;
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
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)));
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
    assert!(
        saved
            .width
            .is_some_and(|w| (w - committed_rect.width()).abs() <= 1.0)
    );
    assert_eq!(saved.height, None);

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
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)));
    let viewport = Vec2::new(1280.0, 800.0);
    let mut rt = AppRuntime::new(ResizableModalApp::new(spec), viewport);
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    // SurfaceRole::Dialog 在 Acrylic 下亦保持零模糊实底卡片。
    assert!(
        rt.scene().backdrops.is_empty(),
        "modal using SurfaceRole::Dialog must emit zero backdrop blur when idle"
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

    // 指针滑出卡片边界到遮罩区：Resize 光标仍锁定，且保持零背板模糊。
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
        "modal must remain zero backdrop blur while resizing"
    );

    // 释放指针后未误触遮罩点击。
    let _ = rt.pointer_up(far_out, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.scene().backdrops.is_empty(),
        "modal must remain zero backdrop blur after resize ends"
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
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)));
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
    assert!(
        saved_during_shrink
            .width
            .is_some_and(|w| (w - desired_w).abs() <= 1.0)
    );
    assert!(
        saved_during_shrink
            .height
            .is_some_and(|h| (h - desired_h).abs() <= 1.0)
    );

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
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)));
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
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)))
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
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)));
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
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)));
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
        shrunk.width() < desired_before.width.expect("width locked") - 10.0,
        "expected shrunk width < desired_before.width: shrunk={shrunk:?}, desired={desired_before:?}"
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
        desired_after
            .width
            .zip(desired_before.width)
            .is_some_and(|(a, b)| (a - b).abs() <= 0.5)
            && desired_after.height == desired_before.height,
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
        (restored.width() - desired_before.width.expect("width locked")).abs() <= 1.0,
        "restored width must match original desired_size: restored={restored:?}, desired={desired_before:?}"
    );
}

#[test]
fn unmounting_modal_mid_resize_drag_cancels_session_and_clears_cursor_and_native_suppression() {
    let spec = ResizableSpec::new(UiStateScope::Session("modal-unmount-mid-drag".to_owned()))
        .with_min_size(Vec2::new(280.0, 200.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(960.0, 720.0)));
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

enum ModalBodyKind {
    Short,
    LongList(usize),
    WrappedParagraph,
}

struct ContentFitModalApp {
    size: ModalSizePreset,
    spec: ResizableSpec,
    body_kind: ModalBodyKind,
    exclusion_zone: Option<ExclusionZone>,
}

impl ContentFitModalApp {
    fn new(spec: ResizableSpec, body_kind: ModalBodyKind) -> Self {
        Self {
            size: ModalSizePreset::Md,
            spec,
            body_kind,
            exclusion_zone: None,
        }
    }
}

impl Application for ContentFitModalApp {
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
        if let Some(zone) = self.exclusion_zone {
            ui.register_avoidance_exclusion_zone(zone);
        }
        let modal = StandardModal::new(MODAL_KEY, self.size)
            .title("Adaptive Resizable Modal")
            .card_key(MODAL_CARD_KEY)
            .scrim_key(MODAL_SCRIM_KEY)
            .close_key(MODAL_CLOSE_KEY)
            .with_resizable(self.spec.clone());
        let body_kind = &self.body_kind;
        ui.modal(modal, |body| match body_kind {
            ModalBodyKind::Short => {
                body.text_wrapped(MODAL_BODY_KEY, "Short summary text.", 14.0, 400);
            }
            ModalBodyKind::LongList(count) => {
                for i in 0..*count {
                    body.text_wrapped(
                        MODAL_BODY_KEY + 100 + i as u64,
                        format!("Row item #{i:02} — scrollable modal body content"),
                        14.0,
                        400,
                    );
                }
            }
            ModalBodyKind::WrappedParagraph => {
                let paragraph = "Long wrapped modal paragraph that reflows across multiple lines when the user resizes only the horizontal edge without locking height. ".repeat(6);
                body.text_wrapped(MODAL_BODY_KEY, &paragraph, 14.0, 400);
            }
        });
    }
}

fn drag_content_fit_modal(rt: &mut AppRuntime<ContentFitModalApp>, from: Vec2, to: Vec2) {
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
fn resizable_modal_preserves_adaptive_scroll_view_after_vertical_resize() {
    let spec = ResizableSpec::new(UiStateScope::Session(
        "modal/scroll-after-resize".to_owned(),
    ))
    .with_min_size(Vec2::new(280.0, 200.0))
    .with_max_size_policy(PopupMaxSizePolicy::SafeArea);
    let viewport = Vec2::new(1000.0, 600.0);
    let mut rt = AppRuntime::new(
        ContentFitModalApp::new(spec, ModalBodyKind::LongList(40)),
        viewport,
    );
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let initial_card = rt.widget_rect(MODAL_CARD_KEY).expect("initial modal card");
    // 长列表在默认态即受安全区高度封顶。
    assert!(
        initial_card.height() <= viewport.y - 32.0 + 0.5,
        "initial long modal must cap within safe area: got {}",
        initial_card.height()
    );

    // 向上拖拽底边缩小模态框高度（显式锁定高度轴），验证拖拽后依然保留 `adaptive_scroll_view_with` 纵向滚动。
    let bottom_pt = Vec2::new(initial_card.center().x, initial_card.max().y - 2.0);
    drag_content_fit_modal(
        &mut rt,
        bottom_pt,
        Vec2::new(bottom_pt.x, bottom_pt.y - 80.0),
    );

    let resized_card = rt.widget_rect(MODAL_CARD_KEY).expect("resized modal card");
    assert!(
        resized_card.height() < initial_card.height() - 100.0,
        "modal height must shrink after vertical drag: before={}, after={}",
        initial_card.height(),
        resized_card.height()
    );

    // 在模态框正文中心派发向下滚轮事件：必须被内部 `adaptive_scroll_view_with` 消费，且首行位移向上移动。
    let first_item_before = rt
        .widget_rect(MODAL_BODY_KEY + 100)
        .expect("first list item rect before scroll");
    let (_, consumed) = rt.wheel_consumed(resized_card.center(), Vec2::new(0.0, -240.0));
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        consumed,
        "resized StandardModal must keep adaptive_scroll_view_with wheel scrolling active"
    );
    let first_item_after = rt
        .widget_rect(MODAL_BODY_KEY + 100)
        .expect("first list item rect after scroll");
    assert!(
        first_item_after.origin.y < first_item_before.origin.y - 1.0,
        "scrolling inside resized modal must move content upward: before={:?}, after={:?}",
        first_item_before,
        first_item_after
    );
}

#[test]
fn resizable_modal_content_fit_caps_short_content_and_clamps_long_content_without_dead_zone() {
    // 1. 短内容采用默认 `ContentFit { breathing_room: (64, 48) }`：大幅外拖后严格收敛于 content_fit + breathing_room。
    let short_spec =
        ResizableSpec::new(UiStateScope::Session("modal/content-fit-short".to_owned()))
            .with_min_size(Vec2::new(280.0, 160.0));
    let viewport = Vec2::new(1280.0, 800.0);
    let mut short_rt = AppRuntime::new(
        ContentFitModalApp::new(short_spec, ModalBodyKind::Short),
        viewport,
    );
    let _ = short_rt.frame(1.0 / 60.0);
    let _ = short_rt.frame(1.0 / 60.0);

    let default_short = short_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("short modal default rect");
    let br_pt = Vec2::new(default_short.max().x - 3.0, default_short.max().y - 3.0);
    drag_content_fit_modal(
        &mut short_rt,
        br_pt,
        Vec2::new(br_pt.x + 300.0, br_pt.y + 300.0),
    );

    let capped_short = short_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("short modal capped rect");
    let expected_max_w = default_short.width() + 64.0;
    let expected_max_h = default_short.height() + 48.0;
    assert!(
        (capped_short.width() - expected_max_w).abs() <= 2.0,
        "short modal width must cap at content_fit + 64: got {} vs {}",
        capped_short.width(),
        expected_max_w
    );
    assert!(
        (capped_short.height() - expected_max_h).abs() <= 2.0,
        "short modal height must cap at content_fit + 48: got {} vs {}",
        capped_short.height(),
        expected_max_h
    );

    // 2. 长列表（自然高度 > viewport.y - 32）采用默认 `ContentFit`：高度上限贴合安全区且超限回拖零死区。
    let long_spec = ResizableSpec::new(UiStateScope::Session("modal/content-fit-long".to_owned()))
        .with_min_size(Vec2::new(280.0, 200.0));
    let long_vp = Vec2::new(1000.0, 560.0);
    let safe_h = long_vp.y - 32.0;
    let mut long_rt = AppRuntime::new(
        ContentFitModalApp::new(long_spec, ModalBodyKind::LongList(40)),
        long_vp,
    );
    let _ = long_rt.frame(1.0 / 60.0);
    let _ = long_rt.frame(1.0 / 60.0);

    let init_long = long_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("long modal initial rect");
    // 先拖矮至约 328dp。
    let bottom_pt = Vec2::new(init_long.center().x, init_long.max().y - 2.0);
    drag_content_fit_modal(
        &mut long_rt,
        bottom_pt,
        Vec2::new(bottom_pt.x, bottom_pt.y - 100.0),
    );
    let shrunk = long_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("long modal shrunk rect");
    assert!(shrunk.height() < safe_h - 100.0);

    // 从底边大幅向外拖超安全区，再立即向内回拖 40px（对称模式应立减约 80px，零回拖死区）。
    let drag_start = Vec2::new(shrunk.center().x, shrunk.max().y - 2.0);
    let overshoot = Vec2::new(drag_start.x, drag_start.y + 300.0);
    let _ = long_rt.pointer_move(drag_start);
    let _ = long_rt.frame(1.0 / 60.0);
    let _ = long_rt.pointer_down(drag_start, PointerButton::Left);
    let _ = long_rt.frame(1.0 / 60.0);
    let _ = long_rt.pointer_move(overshoot);
    let _ = long_rt.frame(1.0 / 60.0);

    let at_cap = long_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("long modal at safe cap");
    assert!(
        (at_cap.height() - safe_h).abs() <= 1.5,
        "long modal max height must clamp to safe area {}: got {}",
        safe_h,
        at_cap.height()
    );
    let _ = long_rt.pointer_up(overshoot, PointerButton::Left);
    let _ = long_rt.frame(1.0 / 60.0);

    // 提交后紧接反向回拖 30px：若未将 overshoot 脏值落库，则高度立即从 safe_h 减少约 60px（零死区）。
    let cap_bottom = Vec2::new(at_cap.center().x, at_cap.max().y - 2.0);
    drag_content_fit_modal(
        &mut long_rt,
        cap_bottom,
        Vec2::new(cap_bottom.x, cap_bottom.y - 30.0),
    );
    let after_pullback = long_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("long modal after pullback");
    assert!(
        (after_pullback.height() - (safe_h - 60.0)).abs() <= 2.0,
        "pullback from safe cap must respond immediately with zero dead zone: got {} vs {}",
        after_pullback.height(),
        safe_h - 60.0
    );
}

#[test]
fn resizable_modal_single_axis_width_drag_keeps_height_adaptive_and_syncs_handles_and_center() {
    let persist_key = PersistKey::new("popup/test/modal-single-axis-wrap");
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
        .with_min_size(Vec2::new(260.0, 120.0))
        .with_max_size_policy(PopupMaxSizePolicy::SafeArea);
    let viewport = Vec2::new(1280.0, 800.0);
    let expected_center = Vec2::new(viewport.x * 0.5, viewport.y * 0.5);
    let mut rt = AppRuntime::new(
        ContentFitModalApp::new(spec, ModalBodyKind::WrappedParagraph),
        viewport,
    );
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let default_rect = rt.widget_rect(MODAL_CARD_KEY).expect("default modal rect");

    // 1. 仅向右拖拽右边缘拉宽（+140px => 对称加宽 +280px）：折行减少，高度同帧自动变矮，且 height 保持 None。
    let right_pt = Vec2::new(default_rect.max().x - 2.0, default_rect.center().y);
    drag_content_fit_modal(&mut rt, right_pt, Vec2::new(right_pt.x + 140.0, right_pt.y));

    let widened = rt.widget_rect(MODAL_CARD_KEY).expect("widened modal rect");
    assert!(widened.width() > default_rect.width() + 250.0);
    assert!(
        widened.height() < default_rect.height() - 10.0,
        "widening wrapped modal with unlocked height must reduce height automatically: before={}, after={}",
        default_rect.height(),
        widened.height()
    );
    assert!(
        (widened.center().x - expected_center.x).abs() <= 0.5
            && (widened.center().y - expected_center.y).abs() <= 0.5,
        "widened modal must stay centered: {:?}",
        widened.center()
    );

    let saved = rt
        .export_persisted_ui_state()
        .popup_sizes
        .get(&persist_key)
        .copied()
        .expect("width-only drag must persist width");
    assert!(saved.width.is_some());
    assert_eq!(
        saved.height, None,
        "horizontal-only drag must keep height unlocked (None)"
    );

    // 验证 8 向热区与最终渲染矩形边缘严丝合缝（零热区漂移）。
    for handle in ResizeHandle::ALL {
        let h_rect = rt
            .widget_rect(handle.handle_node_key(MODAL_KEY))
            .expect("each enabled handle must exist");
        assert!(
            h_rect.origin.x >= widened.origin.x - 0.5
                && h_rect.origin.y >= widened.origin.y - 0.5
                && h_rect.max().x <= widened.max().x + 0.5
                && h_rect.max().y <= widened.max().y + 0.5,
            "handle {:?} rect {:?} drifted outside final modal card {:?}",
            handle,
            h_rect,
            widened
        );
    }
    let right_handle = rt
        .widget_rect(ResizeHandle::Right.handle_node_key(MODAL_KEY))
        .expect("right handle rect");
    assert!(
        (right_handle.max().x - widened.max().x).abs() <= 0.5,
        "right handle max.x must align with card max.x: handle={:?}, card={:?}",
        right_handle,
        widened
    );
    let bottom_handle = rt
        .widget_rect(ResizeHandle::Bottom.handle_node_key(MODAL_KEY))
        .expect("bottom handle rect");
    assert!(
        (bottom_handle.max().y - widened.max().y).abs() <= 0.5,
        "bottom handle max.y must align with card max.y: handle={:?}, card={:?}",
        bottom_handle,
        widened
    );

    // 2. 向内拉窄右边缘：折行增多，高度自动重新长高。
    let widened_right = Vec2::new(widened.max().x - 2.0, widened.center().y);
    drag_content_fit_modal(
        &mut rt,
        widened_right,
        Vec2::new(widened_right.x - 240.0, widened_right.y),
    );
    let narrowed = rt.widget_rect(MODAL_CARD_KEY).expect("narrowed modal rect");
    assert!(narrowed.width() < default_rect.width() - 100.0);
    assert!(
        narrowed.height() > widened.height() + 20.0,
        "narrowing wrapped modal must allow unlocked height to grow: widened={}, narrowed={}",
        widened.height(),
        narrowed.height()
    );

    // 3. 双击右边缘一键清除双轴恢复默认自适应。
    let narrowed_right = Vec2::new(narrowed.max().x - 2.0, narrowed.center().y);
    let _ = rt.pointer_move(narrowed_right);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_down(narrowed_right, PointerButton::Left);
    let _ = rt.pointer_up(narrowed_right, PointerButton::Left);
    let _ = rt.frame(0.05);
    let _ = rt.pointer_down(narrowed_right, PointerButton::Left);
    let _ = rt.pointer_up(narrowed_right, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let reset = rt.widget_rect(MODAL_CARD_KEY).expect("reset modal rect");
    assert!((reset.width() - default_rect.width()).abs() <= 1.0);
    assert!((reset.height() - default_rect.height()).abs() <= 1.0);
}

#[test]
fn resizable_modal_ignores_exclusion_zones_and_zero_jump_when_default_below_min_size() {
    // 1. 底层存在非模态左侧工具条 ExclusionZone 时，居中 StandardModal 仍保持整窗对称居中与整窗安全区上限。
    let spec = ResizableSpec::new(UiStateScope::Session("modal/ignore-exclusion".to_owned()))
        .with_min_size(Vec2::new(360.0, 260.0))
        .with_max_size_policy(PopupMaxSizePolicy::SafeArea);
    let viewport = Vec2::new(1000.0, 700.0);
    let mut app = ContentFitModalApp::new(spec, ModalBodyKind::Short);
    app.exclusion_zone = Some(ExclusionZone::new(Rect::new(0.0, 0.0, 240.0, 700.0)).with_gap(8.0));
    let mut rt = AppRuntime::new(app, viewport);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let card = rt.widget_rect(MODAL_CARD_KEY).expect("modal card");
    assert!(
        (card.center().x - viewport.x * 0.5).abs() <= 0.5
            && (card.center().y - viewport.y * 0.5).abs() <= 0.5,
        "centered StandardModal must ignore non-modal ExclusionZone and stay viewport-centered: {:?}",
        card.center()
    );
    let right_pt = Vec2::new(card.max().x - 2.0, card.center().y);
    drag_content_fit_modal(&mut rt, right_pt, Vec2::new(right_pt.x + 400.0, right_pt.y));
    let max_card = rt.widget_rect(MODAL_CARD_KEY).expect("max modal card");
    assert!(
        (max_card.width() - (viewport.x - 32.0)).abs() <= 2.0,
        "StandardModal SafeArea max width must equal viewport.x - 32 (not reduced by ExclusionZone): got {}",
        max_card.width()
    );

    // 2. 在窄视口（默认渲染尺寸 < spec.min_size）下起手拖拽零跳变。
    let narrow_spec = ResizableSpec::new(UiStateScope::Session("modal/zero-jump".to_owned()))
        .with_min_size(Vec2::new(420.0, 300.0))
        .with_max_size_policy(PopupMaxSizePolicy::SafeArea);
    let narrow_vp = Vec2::new(340.0, 240.0);
    let mut narrow_rt = AppRuntime::new(
        ContentFitModalApp::new(narrow_spec, ModalBodyKind::Short),
        narrow_vp,
    );
    let _ = narrow_rt.frame(1.0 / 60.0);
    let _ = narrow_rt.frame(1.0 / 60.0);

    let narrow_default = narrow_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("narrow default modal");
    assert!(narrow_default.width() < 420.0);

    let edge_pt = Vec2::new(narrow_default.max().x - 2.0, narrow_default.center().y);
    let _ = narrow_rt.pointer_move(edge_pt);
    let _ = narrow_rt.frame(1.0 / 60.0);
    let _ = narrow_rt.pointer_down(edge_pt, PointerButton::Left);
    let _ = narrow_rt.frame(1.0 / 60.0);

    let on_press = narrow_rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("narrow modal on press");
    assert!(
        (on_press.width() - narrow_default.width()).abs() <= 0.5
            && (on_press.height() - narrow_default.height()).abs() <= 0.5,
        "begin_drag must not jump when default_rendered_size < spec.min_size: before={:?}, on_press={:?}",
        narrow_default.size,
        on_press.size
    );
    let _ = narrow_rt.pointer_up(edge_pt, PointerButton::Left);
    let _ = narrow_rt.frame(1.0 / 60.0);
}
