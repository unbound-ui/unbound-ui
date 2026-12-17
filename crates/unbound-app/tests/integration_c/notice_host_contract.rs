//! Managed multi-anchor `NoticeHost` integration contract tests (`#1883`).
//!
//! Covers:
//! - Six-anchor positioning (`TopCenter`, `BottomCenter`, four corners) and `OverlayKind::Toast`
//!   non-blocking contract (`blocks_tooltips() == false`, `blocks_sibling_wheel() == false`,
//!   non-focus-stealing, does not consume default `Esc`);
//! - Per-frame `ExclusionZone` registration into `AvoidanceSession` for both Top System Stack
//!   and transient stacks;
//! - Auto-bridged TTL pause (`hovered || NoticeCopyState::has_selection() || !window_focused`);
//! - `Active + Dismissing` exit animation keepalive and `reduced_motion` 0ms snap;
//! - Overflow `"N more"` summary bar opening `StandardModal::drawer_right` backed by
//!   `NotificationHistoryStore` (mark read, mark all read, clear all);
//! - `suppression_key` ("Don't show again") bridge into `PromptDecisionStore`;
//! - Fluent 2 visual restraint (0 `BadgeDesc`, 0 `999.0` pill radius, `SurfaceChrome::overlay`).

use core::time::Duration;
use std::cell::RefCell;

use unbound_app::Modifiers;
use unbound_app::prelude::*;
use unbound_app::{
    AppKey, NOTICE_HOST_SUPPRESSION_ACTION_ID, NoticeHostCallbacks, NoticeHostConfig,
    NoticeHostEvent, NoticeHostOutput, PromptDecisionRegistry, PromptDecisionStore,
    PromptDescriptor, PromptSuppressionScope, collect_backdrops, notice_host_drawer_key,
    notice_host_drawer_scrim_key, notice_host_history_clear_key, notice_host_history_close_key,
    notice_host_history_item_key, notice_host_history_item_read_key,
    notice_host_history_mark_all_key, notice_host_item_key,
    notice_host_summary_key, notice_host_suppress_key, toast_host_item_key,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_widgets::avoidance::AvoidanceRole;
use unbound_widgets::notice::{
    NoticeAction, NoticeChannel, NoticeEntry, NoticeLifecycle, NoticeManager,
};
use unbound_widgets::overlay::OverlayKind;
use unbound_widgets::{Severity, SurfaceStyle, ToastAnchor, ToastEntry, ToastStack};

const HOST_KEY: u64 = 0x1883_0001;
const FLOATING_TOP_HUD_KEY: u64 = 0x1883_0010;
const FLOATING_TOP_BTN_KEY: u64 = 0x1883_0011;
const FLOATING_CORNER_HUD_KEY: u64 = 0x1883_0012;
const FLOATING_CORNER_BTN_KEY: u64 = 0x1883_0013;
const BASE_FOCUS_BTN_KEY: u64 = 0x1883_0020;

struct NoticeHostTestState {
    manager: RefCell<NoticeManager>,
    config: NoticeHostConfig,
    registry: PromptDecisionRegistry,
    prompt_store: RefCell<PromptDecisionStore>,
    last_output: RefCell<NoticeHostOutput>,
    all_events: RefCell<Vec<NoticeHostEvent>>,
    mount_avoidance_huds: bool,
}

struct NoticeHostTestApp;

impl Application for NoticeHostTestApp {
    type State = NoticeHostTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut registry = PromptDecisionRegistry::empty();
        let _ = registry.register(
            PromptDescriptor::new("notice.tip.auto_sync", "Auto sync tip", "Auto sync tip")
                .scope(PromptSuppressionScope::Persistent)
                .action(NOTICE_HOST_SUPPRESSION_ACTION_ID, "Suppress", "Suppress"),
        );
        NoticeHostTestState {
            manager: RefCell::new(NoticeManager::new()),
            config: NoticeHostConfig::new(),
            registry,
            prompt_store: RefCell::new(PromptDecisionStore::new()),
            last_output: RefCell::new(NoticeHostOutput::default()),
            all_events: RefCell::new(Vec::new()),
            mount_avoidance_huds: false,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::ALL)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            BASE_FOCUS_BTN_KEY,
            ButtonDesc::new(Rect::new(40.0, 260.0, 120.0, 32.0), "Focus Target"),
        );

        let mut manager = state.manager.borrow_mut();
        let mut store = state.prompt_store.borrow_mut();
        let out = ui.notice_host_with(
            HOST_KEY,
            &mut manager,
            state.config.clone(),
            NoticeHostCallbacks::new().with_prompt_decisions(&state.registry, &mut store),
        );
        state.all_events.borrow_mut().extend(out.events.clone());
        *state.last_output.borrow_mut() = out;
        drop(store);
        drop(manager);

        if state.mount_avoidance_huds {
            // Top-center movable HUD overlapping TopCenter SystemStack.
            let top_hud = FloatingSurfaceDesc::row(Vec2::new(420.0, 16.0)).with_avoidance(
                FlyoutAvoidanceConfig {
                    priority: 10,
                    role: AvoidanceRole::Movable,
                    ..FlyoutAvoidanceConfig::default()
                },
            );
            let _ = ui.floating_surface(FLOATING_TOP_HUD_KEY, top_hud, |hud| {
                hud.button(FLOATING_TOP_BTN_KEY, ButtonDesc::label("Top HUD"));
            });

            // Bottom-right movable HUD overlapping BottomRight Transient stack.
            let corner_hud = FloatingSurfaceDesc::row(Vec2::new(720.0, 560.0)).with_avoidance(
                FlyoutAvoidanceConfig {
                    priority: 10,
                    role: AvoidanceRole::Movable,
                    ..FlyoutAvoidanceConfig::default()
                },
            );
            let _ = ui.floating_surface(FLOATING_CORNER_HUD_KEY, corner_hud, |hud| {
                hud.button(FLOATING_CORNER_BTN_KEY, ButtonDesc::label("Corner HUD"));
            });
        }
    }
}

fn click_widget(rt: &mut AppRuntime<NoticeHostTestApp>, key: u64) {
    let rect = rt
        .widget_rect(key)
        .unwrap_or_else(|| panic!("expected widget_rect for key {key:#x}"));
    let pos = Vec2::new(
        rect.origin.x + rect.width() * 0.5,
        rect.origin.y + rect.height() * 0.5,
    );
    let _ = rt.pointer_move(pos);
    let _ = rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.pointer_up(pos, PointerButton::Left);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
}

#[test]
fn notice_host_six_anchors_non_blocking_and_zero_pill_radius() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(1, "System Update", "Restart pending")
                .with_anchor(RectAnchor::TopCenter),
        );
        mgr.push(
            NoticeEntry::compact_pill(2, "Copied to clipboard")
                .with_anchor(RectAnchor::BottomCenter),
        );
        mgr.push(
            NoticeEntry::standard_card(3, "Top Left", "Corner card")
                .with_anchor(RectAnchor::TopLeft),
        );
        mgr.push(
            NoticeEntry::standard_card(4, "Top Right", "Corner card")
                .with_anchor(RectAnchor::TopRight),
        );
        mgr.push(
            NoticeEntry::standard_card(5, "Bottom Left", "Corner card")
                .with_anchor(RectAnchor::BottomLeft),
        );
        mgr.push(
            NoticeEntry::standard_card(6, "Bottom Right", "Corner card")
                .with_anchor(RectAnchor::BottomRight),
        );
    }

    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let out = rt.state().last_output.borrow().clone();
    assert_eq!(out.slots.len(), 6, "all 6 anchor slots must mount");

    for slot in &out.slots {
        let entry = rt
            .overlays()
            .stack()
            .entries()
            .iter()
            .find(|e| e.node == slot.overlay_key)
            .expect("slot overlay must be registered in OverlayStack");
        assert_eq!(entry.kind, OverlayKind::Toast);
        assert!(!entry.kind.blocks_tooltips());
        assert!(!entry.kind.blocks_sibling_wheel());
        assert!(rt.overlays().is_non_blocking_overlay(slot.overlay_key));
    }

    // Verify relative geometry across the 6 anchors.
    let bounds_of = |anchor: RectAnchor| {
        out.slots
            .iter()
            .find(|s| s.anchor == anchor)
            .expect("anchor slot")
            .bounds
    };
    let top_center = bounds_of(RectAnchor::TopCenter);
    let bottom_center = bounds_of(RectAnchor::BottomCenter);
    let top_left = bounds_of(RectAnchor::TopLeft);
    let top_right = bounds_of(RectAnchor::TopRight);
    let bottom_left = bounds_of(RectAnchor::BottomLeft);
    let bottom_right = bounds_of(RectAnchor::BottomRight);

    assert!(top_center.origin.y < 80.0);
    assert!(bottom_center.max().y > 640.0);
    assert!(top_left.origin.x < 40.0 && top_left.origin.y < 80.0);
    assert!(top_right.max().x > 980.0 && top_right.origin.y < 80.0);
    assert!(bottom_left.origin.x < 40.0 && bottom_left.max().y > 640.0);
    assert!(bottom_right.max().x > 980.0 && bottom_right.max().y > 640.0);

    // Pressing Escape must NOT dismiss OverlayKind::Toast notices.
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.state().manager.borrow().len(), 6);

    // Fluent 2 restraint: Acrylic emits SurfaceChrome::overlay backdrops; zero 999.0 pill radius.
    let acrylic_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
    assert!(
        !acrylic_backdrops.is_empty(),
        "NoticeHost must render via SurfaceChrome::overlay in Acrylic style"
    );
    for prim in &rt.scene().primitives {
        assert!(
            prim.radii()[0] < 900.0,
            "Fluent 2 restraint forbids 999.0 full-pill radius, found {}",
            prim.radii()[0]
        );
    }

    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let solid_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
    assert!(
        solid_backdrops.is_empty(),
        "SurfaceStyle::Solid must disable overlay backdrop blur"
    );
}

#[test]
fn notice_host_registers_exclusion_zones_for_system_stack_and_transient_slots() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(1024.0, 720.0));
    rt.state_mut().mount_avoidance_huds = true;

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(10, "Connection Degraded", "Reconnecting to gateway")
                .with_anchor(RectAnchor::TopCenter)
                .with_severity(Severity::Warning),
        );
        mgr.push(
            NoticeEntry::standard_card(11, "Export Done", "Saved artifacts to disk")
                .with_anchor(RectAnchor::BottomRight)
                .with_severity(Severity::Success),
        );
    }

    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let out = rt.state().last_output.borrow().clone();
    let top_stack_bounds = out
        .slots
        .iter()
        .find(|s| s.channel == NoticeChannel::SystemStack && s.anchor == RectAnchor::TopCenter)
        .expect("TopCenter SystemStack slot")
        .bounds;
    let corner_stack_bounds = out
        .slots
        .iter()
        .find(|s| s.channel == NoticeChannel::Transient && s.anchor == RectAnchor::BottomRight)
        .expect("BottomRight Transient slot")
        .bounds;

    let top_hud_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLOATING_TOP_HUD_KEY)
        .expect("Top HUD overlay")
        .bounds;
    let corner_hud_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLOATING_CORNER_HUD_KEY)
        .expect("Corner HUD overlay")
        .bounds;

    assert!(
        !top_hud_bounds.intersects(&top_stack_bounds),
        "Top HUD must avoid Top System Stack exclusion zone: hud={top_hud_bounds:?}, stack={top_stack_bounds:?}"
    );
    assert!(
        !corner_hud_bounds.intersects(&corner_stack_bounds),
        "Corner HUD must avoid BottomRight notice stack exclusion zone: hud={corner_hud_bounds:?}, stack={corner_stack_bounds:?}"
    );
}

#[test]
fn notice_host_auto_bridges_hover_selection_and_focus_pause_into_manager() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(960.0, 640.0));
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::standard_card(20, "Build Ready", "Click to inspect build output")
                .with_anchor(RectAnchor::BottomRight)
                .with_duration(Some(Duration::from_secs(4))),
        );
    }

    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let item_key = notice_host_item_key(HOST_KEY, 20);
    let item_rect = rt.widget_rect(item_key).expect("notice item rect");

    // 1. Hover over the notice card -> manager.hovered() == true -> TTL freezes.
    let center = Vec2::new(
        item_rect.origin.x + item_rect.width() * 0.5,
        item_rect.origin.y + item_rect.height() * 0.5,
    );
    let _ = rt.pointer_move(center);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        assert!(
            mgr.hovered(),
            "hovering notice must bridge into manager.hovered()"
        );
        assert!(mgr.paused(), "hovered notice must pause TTL");
        let before = mgr.entry(20).unwrap().remaining;
        let _ = mgr.tick(Duration::from_secs(2));
        assert_eq!(
            mgr.entry(20).unwrap().remaining,
            before,
            "TTL must stay frozen while hovered"
        );
    }

    // 2. Move pointer outside -> unpaused -> TTL resumes.
    let _ = rt.pointer_move(Vec2::new(10.0, 10.0));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        assert!(!mgr.hovered());
        assert!(!mgr.paused());
        let before = mgr.entry(20).unwrap().remaining.unwrap();
        let _ = mgr.tick(Duration::from_secs(1));
        assert!(mgr.entry(20).unwrap().remaining.unwrap() < before);
    }

    // 3. Active text selection via pointer drag -> selection_active pauses TTL even when not hovered.
    let drag_start = Vec2::new(item_rect.origin.x + 48.0, item_rect.origin.y + 18.0);
    let drag_end = Vec2::new(item_rect.origin.x + 150.0, item_rect.origin.y + 18.0);
    let _ = rt.pointer_move(drag_start);
    let _ = rt.pointer_down(drag_start, PointerButton::Left);
    let _ = rt.pointer_move(drag_end);
    let _ = rt.pointer_up(drag_end, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(10.0, 10.0));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        assert!(!mgr.hovered(), "pointer moved outside notice card");
        assert!(
            mgr.selection_active(),
            "NoticeCopyState::has_selection() must bridge into manager.selection_active()"
        );
        assert!(mgr.paused());
        let before = mgr.entry(20).unwrap().remaining;
        let _ = mgr.tick(Duration::from_secs(1));
        assert_eq!(mgr.entry(20).unwrap().remaining, before);
    }

    // Clear selection by clicking once without dragging, then moving pointer away.
    let _ = rt.pointer_move(drag_start);
    let _ = rt.pointer_down(drag_start, PointerButton::Left);
    let _ = rt.pointer_up(drag_start, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(10.0, 10.0));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.state().manager.borrow().selection_active());
    assert!(!rt.state().manager.borrow().paused());

    // 4. Window unfocused -> window_focused == false -> TTL freezes.
    rt.context_mut().window_focused = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        assert!(!mgr.window_focused());
        assert!(mgr.paused());
        let before = mgr.entry(20).unwrap().remaining;
        let _ = mgr.tick(Duration::from_secs(1));
        assert_eq!(mgr.entry(20).unwrap().remaining, before);
    }

    // Restore focus -> TTL resumes.
    rt.context_mut().window_focused = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.state().manager.borrow().paused());
}

#[test]
fn notice_host_keeps_dismissing_alive_and_snaps_under_reduced_motion() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(960.0, 640.0));
    rt.context_mut().set_reduced_motion(false);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::standard_card(30, "Uploading", "Transfer in progress")
                .with_anchor(RectAnchor::BottomRight),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    // Dismiss with reduced_motion == false: entry stays Dismissing and remains mounted.
    {
        let mut mgr = rt.state().manager.borrow_mut();
        assert!(mgr.dismiss(30));
        assert_eq!(
            mgr.entry(30).unwrap().lifecycle,
            NoticeLifecycle::Dismissing
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let item_30 = notice_host_item_key(HOST_KEY, 30);
    assert!(
        rt.world().find_key(item_30).is_some(),
        "Dismissing notice must remain mounted during exit animation"
    );

    // Tick past exit duration -> entry is removed and unmounted.
    {
        let mut mgr = rt.state().manager.borrow_mut();
        let tick = mgr.tick(Duration::from_millis(220));
        assert!(tick.dismissed_ids.contains(&30));
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.world().find_key(item_30).is_none());

    // Now enable reduced_motion == true -> dismissal snaps in 0ms.
    rt.context_mut().set_reduced_motion(true);
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(NoticeEntry::compact_pill(31, "Saved").with_anchor(RectAnchor::BottomCenter));
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        assert!(mgr.reduced_motion());
        assert!(mgr.dismiss(31));
        assert!(
            mgr.entry(31).is_none(),
            "reduced_motion = true must snap dismissal immediately in 0ms"
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.world()
            .find_key(notice_host_item_key(HOST_KEY, 31))
            .is_none()
    );
}

#[test]
fn notice_host_overflow_summary_opens_right_history_drawer_and_manages_history() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_reduced_motion(true);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.set_reduced_motion(true);
        mgr.set_slot_max_visible(NoticeChannel::Transient, RectAnchor::BottomRight, 2);

        // Archive two important notices into NotificationHistoryStore first.
        mgr.push(
            NoticeEntry::standard_card(100, "Disk Warning", "Low free space")
                .with_anchor(RectAnchor::BottomRight)
                .with_severity(Severity::Warning)
                .with_action(NoticeAction::new("clean", "Clean")),
        );
        mgr.push(
            NoticeEntry::standard_card(101, "Sync Error", "Token expired")
                .with_anchor(RectAnchor::BottomRight)
                .with_severity(Severity::Error),
        );
        let _ = mgr.dismiss(100);
        let _ = mgr.dismiss(101);
        assert_eq!(mgr.history().len(), 2);
        assert_eq!(mgr.history().unread_count(), 2);

        // Push 4 active notices so hidden_count == 2 -> renders "2 more notifications" summary bar.
        for id in 200..204 {
            mgr.push(
                NoticeEntry::standard_card(id, format!("Notice {id}"), "Active item")
                    .with_anchor(RectAnchor::BottomRight),
            );
        }
    }

    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let summary_key =
        notice_host_summary_key(HOST_KEY, NoticeChannel::Transient, RectAnchor::BottomRight);
    assert!(
        rt.world().find_key(summary_key).is_some(),
        "overflow summary bar must mount when hidden_count > 0"
    );
    assert!(!rt.state().last_output.borrow().history_drawer_open);

    // Click overflow summary bar -> opens StandardModal::drawer_right history drawer.
    click_widget(&mut rt, summary_key);

    assert!(
        rt.state().last_output.borrow().history_drawer_open,
        "clicking overflow summary bar must open history drawer"
    );
    let scrim_key = notice_host_drawer_scrim_key(HOST_KEY);
    let drawer_key = notice_host_drawer_key(HOST_KEY);
    assert!(rt.world().find_key(drawer_key).is_some());
    assert!(
        rt.overlays()
            .stack()
            .entries()
            .iter()
            .any(|e| e.node == scrim_key && e.kind == OverlayKind::Modal),
        "history drawer must mount via StandardModal::drawer_right"
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 100))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 101))
            .is_some()
    );

    // Mark entry 101 as read.
    click_widget(&mut rt, notice_host_history_item_read_key(HOST_KEY, 101));
    assert_eq!(rt.state().manager.borrow().history().unread_count(), 1);

    // Mark all read.
    click_widget(&mut rt, notice_host_history_mark_all_key(HOST_KEY));
    assert_eq!(rt.state().manager.borrow().history().unread_count(), 0);

    // Clear all history.
    click_widget(&mut rt, notice_host_history_clear_key(HOST_KEY));
    assert!(rt.state().manager.borrow().history().is_empty());
}

#[test]
fn notice_host_bridges_suppression_key_to_prompt_decision_store() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(960.0, 640.0));
    rt.context_mut().set_reduced_motion(true);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::standard_card(50, "Auto Sync Enabled", "Changes upload automatically")
                .with_anchor(RectAnchor::BottomRight)
                .with_suppression_key("notice.tip.auto_sync"),
        );
    }

    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let suppress_key = notice_host_suppress_key(HOST_KEY, 50);
    assert!(
        rt.world().find_key(suppress_key).is_some(),
        "suppressible notice must render Don't show again control"
    );

    click_widget(&mut rt, suppress_key);

    assert_eq!(
        rt.state().prompt_store.borrow().get("notice.tip.auto_sync"),
        Some(NOTICE_HOST_SUPPRESSION_ACTION_ID),
        "clicking Don't show again must persist suppression in PromptDecisionStore"
    );
    assert!(
        rt.state().manager.borrow().entry(50).is_none(),
        "suppressed notice must be dismissed from NoticeManager"
    );
    assert!(rt.state().all_events.borrow().iter().any(|ev| matches!(
        ev,
        NoticeHostEvent::Suppressed {
            notice_id: 50,
            suppression_key,
        } if suppression_key == "notice.tip.auto_sync"
    )));
}

struct LegacyToastExitApp;

impl Application for LegacyToastExitApp {
    type State = ToastStack;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut stack = ToastStack::new();
        let mut entry = ToastEntry::new(77, "Legacy toast", Severity::Info)
            .with_message("Exit spring keepalive");
        entry.opacity_spring.value = 1.0;
        entry.y_spring.value = 0.0;
        stack.push(entry);
        stack
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        #[expect(deprecated)]
        let _ = ui.toast_host(
            HOST_KEY,
            state,
            ToastHostDesc::new().with_anchor(ToastAnchor::BottomEnd),
        );
    }
}

#[test]
fn legacy_toast_host_keeps_dismissing_entry_mounted_during_exit_animation() {
    let mut rt = AppRuntime::new(LegacyToastExitApp, Vec2::new(800.0, 600.0));
    rt.context_mut().set_reduced_motion(false);
    let _ = rt.frame(1.0 / 60.0);

    let item_key = toast_host_item_key(HOST_KEY, 77);
    assert!(rt.world().find_key(item_key).is_some());

    // Dismiss the toast so it enters Dismissing state; toast_host must keep it mounted.
    rt.state_mut().dismiss(77);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.world().find_key(item_key).is_some(),
        "upgraded toast_host must keep dismissing toast mounted during exit spring animation"
    );
}


#[test]
fn notice_host_history_drawer_close_button_uses_28px_transparent_close_icon() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_reduced_motion(true);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        for id in 300..304 {
            mgr.push(
                NoticeEntry::standard_card(id, format!("Notice {id}"), "Active item")
                    .with_anchor(RectAnchor::BottomRight),
            );
        }
    }

    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let summary_key =
        notice_host_summary_key(HOST_KEY, NoticeChannel::Transient, RectAnchor::BottomRight);
    click_widget(&mut rt, summary_key);
    assert!(rt.state().last_output.borrow().history_drawer_open);

    let close_key = notice_host_history_close_key(HOST_KEY);
    let close_rect = rt
        .widget_rect(close_key)
        .expect("history drawer must mount 28px icon close button");
    assert!(
        (close_rect.width() - 28.0).abs() < 0.5 && (close_rect.height() - 28.0).abs() < 0.5,
        "history drawer close button must be 28x28, got {:?}",
        close_rect.size
    );

    let span = rt
        .scene()
        .node_spans
        .get(&close_key)
        .copied()
        .expect("history drawer close button span must exist");
    let close_prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
    assert!(
        close_prims.len() >= 2,
        "history drawer close button must emit transparent surface and FluentIcon::Close icon primitive"
    );
    assert!(
        close_prims.iter().any(|p| {
            p.prim_type() == unbound_gpu::PrimType::RoundedRect
                && p.fill_token_or_uv == u32::from(unbound_theme::Token::NONE.raw())
        }),
        "history drawer close button must emit transparent (Token::NONE) ghost background"
    );
    assert!(
        close_prims
            .iter()
            .filter(|p| p.prim_type() == unbound_gpu::PrimType::RoundedRect)
            .all(|p| p.fill_token_or_uv == u32::from(unbound_theme::Token::NONE.raw())),
        "history drawer close button idle background must not emit solid fill patch"
    );

    click_widget(&mut rt, close_key);
    assert!(
        !rt.state().last_output.borrow().history_drawer_open,
        "clicking icon close button must close history drawer"
    );
    assert!(
        rt.state()
            .all_events
            .borrow()
            .iter()
            .any(|ev| matches!(ev, NoticeHostEvent::HistoryDrawerChanged { open: false })),
        "closing history drawer via icon button must emit HistoryDrawerChanged(false)"
    );
}
