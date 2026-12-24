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
//! - Left filter column (All / Error / Warning / Unread + live counts) linked with header actions
//!   and independent non-shrinking `×N` merge badge slot (`#2791`);
//! - `suppression_key` ("Don't show again") bridge into `PromptDecisionStore`;
//! - Fluent 2 visual restraint (0 `BadgeDesc`, 0 `999.0` pill radius, `SurfaceChrome::overlay`).

use core::time::Duration;
use std::cell::RefCell;

use unbound_app::Modifiers;
use unbound_app::prelude::*;
use unbound_app::{
    AppKey, NOTICE_HOST_SUPPRESSION_ACTION_ID, NoticeHistoryFilterPreset, NoticeHostCallbacks,
    NoticeHostConfig, NoticeHostEvent, NoticeHostOutput, PromptDecisionRegistry,
    PromptDecisionStore, PromptDescriptor, PromptSuppressionScope, collect_backdrops,
    notice_host_custom_slot_key, notice_host_drawer_key, notice_host_drawer_scrim_key,
    notice_host_history_clear_key, notice_host_history_close_key, notice_host_history_filter_key,
    notice_host_history_item_badge_key, notice_host_history_item_key,
    notice_host_history_item_read_key, notice_host_history_mark_all_key, notice_host_item_key,
    notice_host_summary_key, notice_host_suppress_key,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_widgets::avoidance::AvoidanceRole;
use unbound_widgets::notice::{
    NoticeAction, NoticeChannel, NoticeCustomSlot, NoticeEntry, NoticeLifecycle, NoticeManager,
    layout_notice_card,
};
use unbound_widgets::overlay::OverlayKind;
use unbound_widgets::{Severity, SurfaceStyle};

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
    // Spec #2830 默认关闭 register_avoidance；本契约测试验证显式开启避让注册时的排除区行为。
    assert!(
        !rt.state().config.register_avoidance,
        "NoticeHostConfig default should disable register_avoidance"
    );
    rt.state_mut().config.register_avoidance = true;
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

    // Clear all history now requires a two-step confirmation (and supports undo).
    click_widget(&mut rt, notice_host_history_clear_key(HOST_KEY));
    assert_eq!(
        rt.state().manager.borrow().history().len(),
        2,
        "first clear click must enter confirmation without deleting history"
    );
    click_widget(
        &mut rt,
        unbound_app::notice_host::notice_host_history_clear_confirm_key(HOST_KEY),
    );
    assert!(rt.state().manager.borrow().history().is_empty());

    // Undo restores the cleared snapshot.
    click_widget(
        &mut rt,
        unbound_app::notice_host::notice_host_history_clear_undo_key(HOST_KEY),
    );
    assert_eq!(rt.state().manager.borrow().history().len(), 2);
}

#[test]
fn notice_host_history_drawer_filter_column_and_unclipped_merge_badge() {
    let mut rt = AppRuntime::new(NoticeHostTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_reduced_motion(true);
    rt.state_mut().config = NoticeHostConfig::new()
        .with_drawer_width(280.0)
        .with_history_drawer_open(true);

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.set_reduced_motion(true);

        // Push a deduplicated Error notice with a very long multilingual title (repeat_count = 7).
        let long_title =
            "同步失败：远端渲染管线资源索引校验异常 / Very Long Multilingual Sync Error Title";
        for _ in 0..7 {
            mgr.push(
                NoticeEntry::standard_card(901, long_title, "Checksum mismatch")
                    .with_anchor(RectAnchor::BottomRight)
                    .with_severity(Severity::Error)
                    .with_dedup_key("sync.error.checksum"),
            );
        }
        mgr.push(
            NoticeEntry::standard_card(902, "Disk Warning", "Low free space")
                .with_anchor(RectAnchor::BottomRight)
                .with_severity(Severity::Warning),
        );
        mgr.push(
            NoticeEntry::standard_card(903, "Export Info", "Export finished")
                .with_anchor(RectAnchor::BottomRight)
                .with_severity(Severity::Info)
                .with_action(NoticeAction::new("open", "Open")),
        );
        let _ = mgr.dismiss(901);
        let _ = mgr.dismiss(902);
        let _ = mgr.dismiss(903);
        let _ = mgr.history_mut().mark_read(903);
        assert_eq!(mgr.history().len(), 3);
        assert_eq!(mgr.history().get(901).unwrap().repeat_count, 7);
    }

    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    // 1. All 4 filter presets mount and default filter is All.
    assert_eq!(
        rt.state().last_output.borrow().history_filter,
        NoticeHistoryFilterPreset::All
    );
    for preset in NoticeHistoryFilterPreset::ALL {
        assert!(
            rt.world()
                .find_key(notice_host_history_filter_key(HOST_KEY, preset))
                .is_some(),
            "filter button for {preset:?} must mount"
        );
    }

    // 2. Merge count badge mounts in an independent non-shrinking slot and stays inside row bounds.
    let row_rect = rt
        .widget_rect(notice_host_history_item_key(HOST_KEY, 901))
        .expect("history row 901 rect");
    let badge_key = notice_host_history_item_badge_key(HOST_KEY, 901);
    let badge_rect = rt
        .widget_rect(badge_key)
        .expect("independent merge badge must mount for repeat_count > 1");
    assert!(
        badge_rect.width() >= 28.0,
        "merge count badge must not shrink below minimum width, got {}",
        badge_rect.width()
    );
    assert!(
        badge_rect.max().x <= row_rect.max().x + 0.5,
        "merge count badge must stay unclipped within narrow drawer row: badge={badge_rect:?}, row={row_rect:?}"
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_badge_key(HOST_KEY, 902))
            .is_none(),
        "repeat_count == 1 entry must not mount merge badge"
    );
    for prim in &rt.scene().primitives {
        assert!(
            prim.radii()[0] < 900.0,
            "Fluent 2 restraint forbids 999.0 pill radius on merge badge, found {}",
            prim.radii()[0]
        );
    }

    // 3. Switch filter to Error -> only entry 901 mounts and event fires.
    click_widget(
        &mut rt,
        notice_host_history_filter_key(HOST_KEY, NoticeHistoryFilterPreset::Error),
    );
    assert_eq!(
        rt.state().last_output.borrow().history_filter,
        NoticeHistoryFilterPreset::Error
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 901))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 902))
            .is_none()
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 903))
            .is_none()
    );
    assert!(rt.state().all_events.borrow().iter().any(|ev| matches!(
        ev,
        NoticeHostEvent::HistoryFilterChanged {
            filter: NoticeHistoryFilterPreset::Error
        }
    )));

    // 4. Mark all read while filtered to Error -> only marks 901 read, leaving 902 unread.
    click_widget(&mut rt, notice_host_history_mark_all_key(HOST_KEY));
    {
        let mgr = rt.state().manager.borrow();
        assert!(mgr.history().get(901).unwrap().read);
        assert!(!mgr.history().get(902).unwrap().read);
    }

    // 5. Clear all + confirm while filtered to Error -> only removes 901; Undo restores it.
    click_widget(&mut rt, notice_host_history_clear_key(HOST_KEY));
    click_widget(
        &mut rt,
        unbound_app::notice_host::notice_host_history_clear_confirm_key(HOST_KEY),
    );
    assert_eq!(rt.state().manager.borrow().history().len(), 2);
    assert!(rt.state().manager.borrow().history().get(901).is_none());
    assert!(rt.state().manager.borrow().history().get(902).is_some());

    click_widget(
        &mut rt,
        unbound_app::notice_host::notice_host_history_clear_undo_key(HOST_KEY),
    );
    assert_eq!(rt.state().manager.borrow().history().len(), 3);
    assert!(rt.state().manager.borrow().history().get(901).is_some());

    // 6. Switch filter to Unread -> only entry 902 mounts.
    click_widget(
        &mut rt,
        notice_host_history_filter_key(HOST_KEY, NoticeHistoryFilterPreset::Unread),
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 901))
            .is_none()
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 902))
            .is_some()
    );
    assert!(
        rt.world()
            .find_key(notice_host_history_item_key(HOST_KEY, 903))
            .is_none()
    );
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

const UNDERLYING_BTN_KEY: u64 = 0x1883_0090;
const CUSTOM_SLOT_CHILD_KEY: u64 = 0x1883_0091;

struct NoticeExitContractState {
    manager: RefCell<NoticeManager>,
    config: NoticeHostConfig,
    registry: PromptDecisionRegistry,
    prompt_store: RefCell<PromptDecisionStore>,
    underlying_btn_rect: Rect,
    underlying_clicks: RefCell<u32>,
    mount_custom_slot: bool,
}

struct NoticeExitContractApp;

impl Application for NoticeExitContractApp {
    type State = NoticeExitContractState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut registry = PromptDecisionRegistry::empty();
        let _ = registry.register(
            PromptDescriptor::new("notice.tip.exit_sync", "Exit sync tip", "Exit sync tip")
                .scope(PromptSuppressionScope::Persistent)
                .action(NOTICE_HOST_SUPPRESSION_ACTION_ID, "Suppress", "Suppress"),
        );
        NoticeExitContractState {
            manager: RefCell::new(NoticeManager::new()),
            config: NoticeHostConfig::new(),
            registry,
            prompt_store: RefCell::new(PromptDecisionStore::new()),
            underlying_btn_rect: Rect::new(0.0, 0.0, 1.0, 1.0),
            underlying_clicks: RefCell::new(0),
            mount_custom_slot: false,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event
            && node == UNDERLYING_BTN_KEY
        {
            *state.underlying_clicks.borrow_mut() += 1;
            return EventOutcome::new(DirtyFlags::ALL);
        }
        EventOutcome::new(DirtyFlags::ALL)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        if state.underlying_btn_rect.width() > 4.0 {
            let r = state.underlying_btn_rect;
            ui.add_with_layout(
                UNDERLYING_BTN_KEY,
                unbound_abi::RawNodeDesc::container().absolute().bounds(
                    r.origin.x,
                    r.origin.y,
                    r.width(),
                    r.height(),
                ),
                ButtonDesc::label("Underlying Target"),
            );
        }

        let mut manager = state.manager.borrow_mut();
        let mut store = state.prompt_store.borrow_mut();
        let mut render_slot = |slot_ui: &mut ViewBuilder<'_>,
                               _entry: &NoticeEntry,
                               _slot: &NoticeCustomSlot,
                               bounds: Rect| {
            slot_ui.button(
                CUSTOM_SLOT_CHILD_KEY,
                ButtonDesc::new(
                    Rect::new(
                        0.0,
                        0.0,
                        bounds.width().max(40.0),
                        bounds.height().max(20.0),
                    ),
                    "Slot Action",
                ),
            );
        };
        let mut callbacks =
            NoticeHostCallbacks::new().with_prompt_decisions(&state.registry, &mut store);
        if state.mount_custom_slot {
            callbacks = callbacks.with_custom_slot(&mut render_slot);
        }
        let _ = ui.notice_host_with(HOST_KEY, &mut manager, state.config.clone(), callbacks);
    }
}

fn first_prim_y_and_opacity(rt: &AppRuntime<NoticeExitContractApp>, key: u64) -> (f32, f32) {
    if let Some(backdrop) = rt.scene().backdrops.iter().find(|b| b.node == key) {
        return (backdrop.rect.origin.y, backdrop.opacity);
    }
    let span = rt
        .scene()
        .node_spans
        .get(&key)
        .copied()
        .unwrap_or_else(|| panic!("expected scene backdrop or span for key {key:#x}"));
    assert!(
        span.1 > span.0,
        "expected non-empty primitive span for key {key:#x}"
    );
    let prim = &rt.scene().primitives[span.0 as usize];
    (prim.local_pos[1], prim.opacity())
}

#[test]
fn notice_host_dismissing_bottom_right_and_top_right_slides_monotonically_without_jump_or_hit() {
    // 1. BottomRight：3 条通知点击关闭最底项，首帧零跳变（即使 config.exit_duration != manager.exit_duration），
    //    随后严格单调向下滑出，且退场期间零 HitRegion 拦截、不冻结兄弟 TTL。
    let mut rt = AppRuntime::new(NoticeExitContractApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.context_mut().set_reduced_motion(false);
    rt.state_mut().config = NoticeHostConfig::new().with_exit_duration(Duration::from_millis(360));
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.set_exit_duration(Duration::from_millis(180));
        for id in 1..=3 {
            mgr.push(
                NoticeEntry::standard_card(id, format!("Bottom Notice {id}"), "Details")
                    .with_anchor(RectAnchor::BottomRight)
                    .with_duration(Some(Duration::from_secs(5))),
            );
        }
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let bottom_id = rt
        .state()
        .manager
        .borrow()
        .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)[0]
        .id;
    let bottom_key = notice_host_item_key(HOST_KEY, bottom_id);
    let bottom_rect = rt.widget_rect(bottom_key).expect("bottom notice rect");
    let (y_before, op_before) = first_prim_y_and_opacity(&rt, bottom_key);
    assert!((op_before - 1.0).abs() < 1e-2);

    // 在最底通知正后方放置底层按钮，验证退场期间点击穿透至底层。
    rt.state_mut().underlying_btn_rect = bottom_rect;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let close_rect = {
        let mgr = rt.state().manager.borrow();
        let entry = mgr.entry(bottom_id).expect("bottom entry");
        layout_notice_card(entry, bottom_rect, false)
            .close_rect
            .expect("close button rect")
    };
    let close_center = Vec2::new(
        close_rect.origin.x + close_rect.width() * 0.5,
        close_rect.origin.y + close_rect.height() * 0.5,
    );
    let _ = rt.pointer_move(close_center);
    let _ = rt.pointer_down(close_center, PointerButton::Left);
    let _ = rt.pointer_up(close_center, PointerButton::Left);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    // 首帧退场：即使 config.exit_duration(360ms) != manager.exit_duration(180ms)，
    // 仍严格满足 progress == 1.0, offset_y == 0.0，绝不向上弹跳或首帧跳变。
    assert_eq!(
        rt.state()
            .manager
            .borrow()
            .entry(bottom_id)
            .unwrap()
            .lifecycle,
        NoticeLifecycle::Dismissing
    );
    let (y_first, op_first) = first_prim_y_and_opacity(&rt, bottom_key);
    assert!(
        (y_first - y_before).abs() < 1e-2,
        "first dismissing frame must not jump: before={y_before}, first={y_first}"
    );
    assert!(
        (op_first - 1.0).abs() < 1e-2,
        "first dismissing frame must start at opacity 1.0, got {op_first}"
    );

    // 退场期间指针停在原位并点击：不得计入 any_hovered，且点击直接穿透到底层按钮。
    let card_center = Vec2::new(
        bottom_rect.origin.x + bottom_rect.width() * 0.5,
        bottom_rect.origin.y + bottom_rect.height() * 0.5,
    );
    let _ = rt.pointer_move(card_center);
    let _ = rt.pointer_down(card_center, PointerButton::Left);
    let _ = rt.pointer_up(card_center, PointerButton::Left);
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.state().manager.borrow().hovered(),
        "hovering dismissing notice must not freeze sibling TTL"
    );
    assert!(
        *rt.state().underlying_clicks.borrow() >= 1,
        "dismissing notice must not intercept clicks from underlying button"
    );

    // 推进 90ms（退场中点）：BottomRight 必须单调向下滑出（y_mid > y_before）并淡出。
    let _ = rt
        .state()
        .manager
        .borrow_mut()
        .tick(Duration::from_millis(90));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let (y_mid, op_mid) = first_prim_y_and_opacity(&rt, bottom_key);
    assert!(
        y_mid > y_before + 4.0,
        "BottomRight dismissing notice must slide monotonically downward: before={y_before}, mid={y_mid}"
    );
    assert!(
        op_mid > 0.2 && op_mid < 0.8,
        "expected mid-fade opacity, got {op_mid}"
    );

    // 2. TopRight 对称回归：关闭最顶项后首帧零跳变，随后严格单调向上滑出（y_mid < y_before）。
    let mut top_rt = AppRuntime::new(NoticeExitContractApp, Vec2::new(1024.0, 720.0));
    top_rt
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    top_rt.context_mut().set_reduced_motion(false);
    {
        let mut mgr = top_rt.state().manager.borrow_mut();
        mgr.set_exit_duration(Duration::from_millis(180));
        for id in 11..=13 {
            mgr.push(
                NoticeEntry::standard_card(id, format!("Top Notice {id}"), "Details")
                    .with_anchor(RectAnchor::TopRight),
            );
        }
    }
    top_rt.invalidate();
    let _ = top_rt.frame(1.0 / 60.0);

    let top_id = top_rt
        .state()
        .manager
        .borrow()
        .render_entries(NoticeChannel::Transient, RectAnchor::TopRight)[0]
        .id;
    let top_key = notice_host_item_key(HOST_KEY, top_id);
    let top_rect = top_rt.widget_rect(top_key).expect("top notice rect");
    let (top_y_before, _) = first_prim_y_and_opacity(&top_rt, top_key);

    let top_close_rect = {
        let mgr = top_rt.state().manager.borrow();
        let entry = mgr.entry(top_id).expect("top entry");
        layout_notice_card(entry, top_rect, false)
            .close_rect
            .expect("top close button rect")
    };
    let top_close_center = Vec2::new(
        top_close_rect.origin.x + top_close_rect.width() * 0.5,
        top_close_rect.origin.y + top_close_rect.height() * 0.5,
    );
    let _ = top_rt.pointer_move(top_close_center);
    let _ = top_rt.pointer_down(top_close_center, PointerButton::Left);
    let _ = top_rt.pointer_up(top_close_center, PointerButton::Left);
    top_rt.invalidate();
    let _ = top_rt.frame(1.0 / 60.0);

    let (top_y_first, _) = first_prim_y_and_opacity(&top_rt, top_key);
    assert!(
        (top_y_first - top_y_before).abs() < 1e-2,
        "TopRight first dismissing frame must not jump: before={top_y_before}, first={top_y_first}"
    );

    let _ = top_rt
        .state()
        .manager
        .borrow_mut()
        .tick(Duration::from_millis(90));
    top_rt.invalidate();
    let _ = top_rt.frame(1.0 / 60.0);
    let (top_y_mid, _) = first_prim_y_and_opacity(&top_rt, top_key);
    assert!(
        top_y_mid < top_y_before - 4.0,
        "TopRight dismissing notice must slide monotonically upward: before={top_y_before}, mid={top_y_mid}"
    );
}

#[test]
fn notice_host_respects_categorized_motion_policy_and_syncs_suppress_and_custom_slot() {
    // 1. 仅禁 Movement：原地纯淡出（offset_y == 0, opacity 降低）。
    let mut rt = AppRuntime::new(NoticeExitContractApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let no_move = unbound_anim::MotionPolicy::normal().with_category(
        unbound_anim::MotionCategory::Movement,
        unbound_anim::CategoryMotionPolicy::new(false, 1.0),
    );
    rt.set_motion_policy(no_move);
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.set_exit_duration(Duration::from_millis(180));
        mgr.push(
            NoticeEntry::standard_card(40, "Fade Only", "No vertical slide")
                .with_anchor(RectAnchor::BottomRight),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let key_40 = notice_host_item_key(HOST_KEY, 40);
    let (y_before_40, _) = first_prim_y_and_opacity(&rt, key_40);

    assert!(rt.state().manager.borrow_mut().dismiss(40));
    let _ = rt
        .state()
        .manager
        .borrow_mut()
        .tick(Duration::from_millis(90));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let (y_mid_40, op_mid_40) = first_prim_y_and_opacity(&rt, key_40);
    assert!((y_mid_40 - y_before_40).abs() < 1e-2);
    assert!(op_mid_40 > 0.2 && op_mid_40 < 0.8);

    // 2. 仅禁 SurfaceFade：保持 opacity == 1.0 滑出。
    let no_fade = unbound_anim::MotionPolicy::normal().with_category(
        unbound_anim::MotionCategory::SurfaceFade,
        unbound_anim::CategoryMotionPolicy::new(false, 1.0),
    );
    rt.set_motion_policy(no_fade);
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::standard_card(41, "Slide Only", "Opaque slide out")
                .with_anchor(RectAnchor::BottomRight),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let key_41 = notice_host_item_key(HOST_KEY, 41);
    let (y_before_41, _) = first_prim_y_and_opacity(&rt, key_41);

    assert!(rt.state().manager.borrow_mut().dismiss(41));
    let _ = rt
        .state()
        .manager
        .borrow_mut()
        .tick(Duration::from_millis(90));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let (y_mid_41, op_mid_41) = first_prim_y_and_opacity(&rt, key_41);
    assert!(y_mid_41 > y_before_41 + 4.0);
    assert!((op_mid_41 - 1.0).abs() < 1e-2);

    // 3. 总开关关闭（enabled = false）：同步驱动 NoticeManager 走 0ms 瞬切。
    let disabled = unbound_anim::MotionPolicy::disabled();
    rt.set_motion_policy(disabled);
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::standard_card(42, "Instant Off", "Snaps immediately")
                .with_anchor(RectAnchor::BottomRight),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.state().manager.borrow_mut().dismiss(42));
    assert!(
        rt.state().manager.borrow().entry(42).is_none(),
        "motion_policy.enabled == false must snap dismissal in 0ms"
    );

    // 4. custom_slot 与 suppress_row 在退场期同步偏移淡出且 suppress_row 禁用点击。
    let mut slot_rt = AppRuntime::new(NoticeExitContractApp, Vec2::new(1024.0, 720.0));
    slot_rt
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    slot_rt.set_motion_policy(unbound_anim::MotionPolicy::normal());
    slot_rt.state_mut().mount_custom_slot = true;
    {
        let mut mgr = slot_rt.state().manager.borrow_mut();
        mgr.set_exit_duration(Duration::from_millis(180));
        mgr.push(
            NoticeEntry::standard_card(50, "Sync Tip", "Body text")
                .with_anchor(RectAnchor::BottomRight)
                .with_suppression_key("notice.tip.exit_sync")
                .with_custom_slot(
                    NoticeCustomSlot::new("custom-action").with_min_size(120.0, 28.0),
                ),
        );
    }
    slot_rt.invalidate();
    let _ = slot_rt.frame(1.0 / 60.0);

    let suppress_key = notice_host_suppress_key(HOST_KEY, 50);
    let custom_wrapper_key = notice_host_custom_slot_key(HOST_KEY, 50);
    let suppress_rect = slot_rt.widget_rect(suppress_key).expect("suppress rect");
    let custom_rect_before = slot_rt
        .widget_rect(custom_wrapper_key)
        .expect("custom slot wrapper rect");
    let (sup_y_before, sup_op_before) = first_prim_y_and_opacity(&slot_rt, suppress_key);
    let (_, slot_child_op_before) = first_prim_y_and_opacity(&slot_rt, CUSTOM_SLOT_CHILD_KEY);
    assert!((sup_op_before - 1.0).abs() < 1e-2);
    assert!((slot_child_op_before - 1.0).abs() < 1e-2);

    assert!(slot_rt.state().manager.borrow_mut().dismiss(50));
    let _ = slot_rt
        .state()
        .manager
        .borrow_mut()
        .tick(Duration::from_millis(90));
    slot_rt.invalidate();
    let _ = slot_rt.frame(1.0 / 60.0);

    let (sup_y_mid, sup_op_mid) = first_prim_y_and_opacity(&slot_rt, suppress_key);
    let custom_rect_mid = slot_rt
        .widget_rect(custom_wrapper_key)
        .expect("custom slot wrapper rect mid-exit");
    let (_, slot_child_op_mid) = first_prim_y_and_opacity(&slot_rt, CUSTOM_SLOT_CHILD_KEY);

    assert!(
        sup_y_mid > sup_y_before + 4.0,
        "suppress_row must slide with card during dismissal: before={sup_y_before}, mid={sup_y_mid}"
    );
    assert!(sup_op_mid > 0.2 && sup_op_mid < 0.8);
    assert!(
        custom_rect_mid.origin.y > custom_rect_before.origin.y + 4.0,
        "custom_slot wrapper must slide with card during dismissal"
    );
    assert!(
        slot_child_op_mid > 0.2 && slot_child_op_mid < 0.8,
        "custom_slot children must fade via opacity scope, got {slot_child_op_mid}"
    );

    // 退场期间点击 suppress_row 原位：不得写入 PromptDecisionStore。
    let sup_center = Vec2::new(
        suppress_rect.origin.x + suppress_rect.width() * 0.5,
        suppress_rect.origin.y + suppress_rect.height() * 0.5,
    );
    let _ = slot_rt.pointer_move(sup_center);
    let _ = slot_rt.pointer_down(sup_center, PointerButton::Left);
    let _ = slot_rt.pointer_up(sup_center, PointerButton::Left);
    slot_rt.invalidate();
    let _ = slot_rt.frame(1.0 / 60.0);
    assert_eq!(
        slot_rt
            .state()
            .prompt_store
            .borrow()
            .get("notice.tip.exit_sync"),
        None,
        "clicking dismissing suppress_row must not record suppression"
    );
}

// ============================================================================
// ADR-0150：指针手势强吸收、Z 序感知轻退与 Toast 不抢焦回归契约测试（#2290）
// ============================================================================

const ABSORB_HOST_KEY: u64 = 0x2290_0001;
const ABSORB_ADDR_BAR_KEY: u64 = 0x2290_0002;
const ABSORB_UNDER_BTN_KEY: u64 = 0x2290_0003;
const ABSORB_OUTSIDE_BTN_KEY: u64 = 0x2290_0004;
const ABSORB_MODAL_KEY: u64 = 0x2290_0005;
const ABSORB_MODAL_BTN_KEY: u64 = 0x2290_0006;

#[derive(Clone, Debug, PartialEq, Eq)]
enum RecordedHostEvent {
    PointerDown(Option<u64>),
    PointerUp(Option<u64>),
    DragStart(u64),
    Drag(u64),
    DragEnd(u64),
    Click(u64),
    DoubleClick(u64),
    OverlayDismissed(u64),
}

struct GestureAbsorptionTestState {
    manager: RefCell<NoticeManager>,
    config: NoticeHostConfig,
    address_bar_state: unbound_widgets::AddressBarState,
    mount_address_bar: bool,
    mount_modal_over_address_bar: bool,
    recorded_events: RefCell<Vec<RecordedHostEvent>>,
    last_output: RefCell<NoticeHostOutput>,
    all_events: RefCell<Vec<NoticeHostEvent>>,
}

struct GestureAbsorptionTestApp;

impl GestureAbsorptionTestApp {
    fn address_bar_desc() -> unbound_widgets::AddressBarDesc {
        unbound_widgets::AddressBarDesc::new(
            Rect::new(260.0, 16.0, 500.0, 36.0),
            vec!["Workspace".into(), "Projects".into()],
        )
        .with_history_paths(vec!["/Workspace/Projects".into(), "/Workspace/Docs".into()])
    }
}

impl Application for GestureAbsorptionTestApp {
    type State = GestureAbsorptionTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        GestureAbsorptionTestState {
            manager: RefCell::new(NoticeManager::new()),
            config: NoticeHostConfig::new(),
            address_bar_state: unbound_widgets::AddressBarState::new(),
            mount_address_bar: true,
            mount_modal_over_address_bar: false,
            recorded_events: RefCell::new(Vec::new()),
            last_output: RefCell::new(NoticeHostOutput::default()),
            all_events: RefCell::new(Vec::new()),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown { target, .. } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::PointerDown(target));
            }
            AppEvent::PointerUp { target, .. } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::PointerUp(target));
            }
            AppEvent::DragStart { node, .. } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::DragStart(node));
            }
            AppEvent::Drag { node, .. } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::Drag(node));
            }
            AppEvent::DragEnd { node, .. } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::DragEnd(node));
            }
            AppEvent::Click { node, .. } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::Click(node));
            }
            AppEvent::DoubleClick { node, .. } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::DoubleClick(node));
            }
            AppEvent::OverlayDismissed { node } => {
                state
                    .recorded_events
                    .borrow_mut()
                    .push(RecordedHostEvent::OverlayDismissed(node));
                if node == ABSORB_ADDR_BAR_KEY {
                    state.address_bar_state.cancel_edit();
                }
            }
            _ => {}
        }
        EventOutcome::new(DirtyFlags::ALL)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        if state.mount_address_bar {
            ui.address_bar(
                ABSORB_ADDR_BAR_KEY,
                Self::address_bar_desc(),
                &state.address_bar_state,
            );
        }
        // 放置在 TopCenter 通知下方以验证重叠拦截与退场放行。
        ui.button(
            ABSORB_UNDER_BTN_KEY,
            ButtonDesc::new(Rect::new(340.0, 20.0, 320.0, 56.0), "Underlying Button"),
        );
        // 放置在远离通知区的独立按钮以验证取消/失焦后的常规点击恢复。
        ui.button(
            ABSORB_OUTSIDE_BTN_KEY,
            ButtonDesc::new(Rect::new(40.0, 520.0, 160.0, 36.0), "Outside Button"),
        );

        let mut manager = state.manager.borrow_mut();
        let out = ui.notice_host(ABSORB_HOST_KEY, &mut manager, state.config.clone());
        state.all_events.borrow_mut().extend(out.events.clone());
        *state.last_output.borrow_mut() = out;
        drop(manager);

        if state.mount_modal_over_address_bar {
            let modal_rect = Rect::new(260.0, 10.0, 500.0, 200.0);
            let modal_entry = unbound_widgets::overlay::OverlayEntry::modal(
                ABSORB_MODAL_KEY,
                modal_rect,
                unbound_input::ScopeId::from_raw(ABSORB_MODAL_KEY),
            );
            ui.overlay_layer(ABSORB_MODAL_KEY, modal_entry, |modal| {
                modal.button(
                    ABSORB_MODAL_BTN_KEY,
                    ButtonDesc::new(Rect::new(280.0, 20.0, 200.0, 32.0), "Modal Action"),
                );
            });
        }
    }
}

fn pointer_click_at<A: Application>(rt: &mut AppRuntime<A>, pos: Vec2) {
    let _ = rt.pointer_move(pos);
    let _ = rt.pointer_down(pos, PointerButton::Left);
    let _ = rt.pointer_up(pos, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
}

#[test]
fn notice_host_overlap_absorbs_all_pointer_events_and_prevents_address_bar_clickthrough() {
    let mut rt = AppRuntime::new(GestureAbsorptionTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(101, "Sync Ready", "All files synchronized cleanly.")
                .with_anchor(RectAnchor::TopCenter)
                .with_copyable(true)
                .with_dismissible(true)
                .with_action(NoticeAction::new("inspect", "Inspect")),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let item_key = notice_host_item_key(ABSORB_HOST_KEY, 101);
    let card_rect = rt.widget_rect(item_key).expect("notice card rect");
    let entry = rt.state().manager.borrow().entry(101).unwrap().clone();
    let layout = layout_notice_card(&entry, card_rect, false);

    // 1. 点击通知复制按钮：剪贴板生效，宿主零收到指针/点击事件，底层地址栏保持关闭。
    rt.state().recorded_events.borrow_mut().clear();
    rt.context_mut().clipboard_set("");
    let copy_pos = layout.copy_rect.expect("copy button rect").center();
    pointer_click_at(&mut rt, copy_pos);
    assert!(
        rt.context()
            .clipboard_get()
            .as_deref()
            .is_some_and(|s| s.contains("Sync Ready")),
        "copy button must copy notice text to clipboard"
    );
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "host reduce must receive zero pointer/click events on notice copy click: {:?}",
        rt.state().recorded_events.borrow()
    );
    assert!(!rt.state().address_bar_state.editing);

    // 2. 双击通知卡片留白区：宿主零收到 PointerDown/Up/Click/DoubleClick。
    rt.state().recorded_events.borrow_mut().clear();
    let blank_pos = Vec2::new(card_rect.origin.x + 8.0, card_rect.origin.y + 8.0);
    pointer_click_at(&mut rt, blank_pos);
    pointer_click_at(&mut rt, blank_pos);
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "host reduce must receive zero events when double-clicking notice blank area: {:?}",
        rt.state().recorded_events.borrow()
    );

    // 3. 点击通知动作按钮：动作回调触发且宿主零收到指针/点击事件。
    rt.state().recorded_events.borrow_mut().clear();
    let action_pos = layout.actions[0].rect.center();
    pointer_click_at(&mut rt, action_pos);
    assert!(
        rt.state()
            .all_events
            .borrow()
            .contains(&NoticeHostEvent::ActionInvoked {
                notice_id: 101,
                action_id: String::from("inspect"),
            }),
        "notice action button must emit ActionInvoked"
    );
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "host reduce must receive zero events on notice action click: {:?}",
        rt.state().recorded_events.borrow()
    );

    // 4. 点击通知关闭按钮：通知关闭且宿主零收到指针/点击事件。
    rt.state().recorded_events.borrow_mut().clear();
    let close_pos = layout.close_rect.expect("close button rect").center();
    pointer_click_at(&mut rt, close_pos);
    assert!(
        rt.state()
            .all_events
            .borrow()
            .contains(&NoticeHostEvent::Dismissed { notice_id: 101 }),
        "notice close button must emit Dismissed"
    );
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "host reduce must receive zero events on notice close click: {:?}",
        rt.state().recorded_events.borrow()
    );
}

#[test]
fn notice_host_click_preserves_focused_open_address_bar_and_higher_modal_dismisses() {
    let mut rt = AppRuntime::new(GestureAbsorptionTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());

    // 先将地址栏置为编辑展开态并获取键盘焦点。
    rt.state_mut().address_bar_state.editing = true;
    rt.state_mut().address_bar_state.dropdown_open = true;
    rt.state_mut().address_bar_state.edit_buffer = String::from("/Workspace/Projects");
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(201, "Top Overlap", "Overlaps the address bar")
                .with_anchor(RectAnchor::TopCenter)
                .with_copyable(true),
        );
        mgr.push(
            NoticeEntry::standard_card(202, "Corner Non-Overlap", "Far from address bar")
                .with_anchor(RectAnchor::BottomRight)
                .with_copyable(true),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    rt.focus_node(Some(ABSORB_ADDR_BAR_KEY));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.context().focused_raw(), Some(ABSORB_ADDR_BAR_KEY));

    // 1. 点击重叠的 TopCenter 通知复制按钮：不失焦、不关闭地址栏下拉。
    rt.state().recorded_events.borrow_mut().clear();
    rt.context_mut().clipboard_set("");
    let top_item_key = notice_host_item_key(ABSORB_HOST_KEY, 201);
    let top_rect = rt.widget_rect(top_item_key).expect("top notice rect");
    let top_entry = rt.state().manager.borrow().entry(201).unwrap().clone();
    let top_copy_pos = layout_notice_card(&top_entry, top_rect, false)
        .copy_rect
        .expect("top copy rect")
        .center();
    pointer_click_at(&mut rt, top_copy_pos);
    assert!(
        rt.context()
            .clipboard_get()
            .as_deref()
            .is_some_and(|s| s.contains("Top Overlap"))
    );
    assert_eq!(
        rt.context().focused_raw(),
        Some(ABSORB_ADDR_BAR_KEY),
        "clicking overlapping Toast must not steal or blur AddressBar focus"
    );
    assert!(
        rt.state().address_bar_state.editing && rt.state().address_bar_state.dropdown_open,
        "clicking overlapping Toast must not dismiss open AddressBar"
    );
    assert!(
        !rt.state()
            .recorded_events
            .borrow()
            .contains(&RecordedHostEvent::OverlayDismissed(ABSORB_ADDR_BAR_KEY))
    );

    // 2. 点击非重叠的 BottomRight 通知复制按钮：同样不失焦、不关闭地址栏下拉。
    rt.state().recorded_events.borrow_mut().clear();
    rt.context_mut().clipboard_set("");
    let corner_item_key = notice_host_item_key(ABSORB_HOST_KEY, 202);
    let corner_rect = rt.widget_rect(corner_item_key).expect("corner notice rect");
    let corner_entry = rt.state().manager.borrow().entry(202).unwrap().clone();
    let corner_copy_pos = layout_notice_card(&corner_entry, corner_rect, false)
        .copy_rect
        .expect("corner copy rect")
        .center();
    pointer_click_at(&mut rt, corner_copy_pos);
    assert!(
        rt.context()
            .clipboard_get()
            .as_deref()
            .is_some_and(|s| s.contains("Corner Non-Overlap"))
    );
    assert_eq!(
        rt.context().focused_raw(),
        Some(ABSORB_ADDR_BAR_KEY),
        "clicking non-overlapping Toast must not blur AddressBar focus"
    );
    assert!(
        rt.state().address_bar_state.editing && rt.state().address_bar_state.dropdown_open,
        "clicking non-overlapping Toast must not dismiss open AddressBar"
    );

    // 3. 挂载更高 Z 档非 Toast 浮层（Modal）覆盖地址栏 bar_rect：
    // 点击落在 bar_rect 几何投影内但命中 Modal 时，不得误判为 inside_bar == true，应轻退地址栏。
    rt.state().manager.borrow_mut().clear();
    rt.state_mut().mount_modal_over_address_bar = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    rt.state().recorded_events.borrow_mut().clear();
    let modal_overlap_pos = Vec2::new(320.0, 30.0);
    pointer_click_at(&mut rt, modal_overlap_pos);
    assert!(
        rt.state()
            .recorded_events
            .borrow()
            .contains(&RecordedHostEvent::OverlayDismissed(ABSORB_ADDR_BAR_KEY)),
        "clicking higher-Z Modal overlapping bar_rect must dismiss underlying AddressBar"
    );
}

#[test]
fn notice_host_dismissing_card_passes_pointer_through_to_underlying_button() {
    let mut rt = AppRuntime::new(GestureAbsorptionTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::normal());
    rt.state_mut().mount_address_bar = false;

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.set_exit_duration(Duration::from_millis(200));
        mgr.push(
            NoticeEntry::system_banner(301, "Fading Banner", "Will pass through while dismissing")
                .with_anchor(RectAnchor::TopCenter),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    // 触发退场并推进至半程（is_dismissing() == true）。
    assert!(rt.state().manager.borrow_mut().dismiss(301));
    let _ = rt
        .state()
        .manager
        .borrow_mut()
        .tick(Duration::from_millis(100));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.state()
            .manager
            .borrow()
            .entry(301)
            .is_some_and(NoticeEntry::is_dismissing)
    );

    // 点击被退场通知覆盖的底层按钮：放行底层交互。
    rt.state().recorded_events.borrow_mut().clear();
    let btn_center = rt
        .widget_rect(ABSORB_UNDER_BTN_KEY)
        .expect("underlying button rect")
        .center();
    pointer_click_at(&mut rt, btn_center);
    assert!(
        rt.state()
            .recorded_events
            .borrow()
            .contains(&RecordedHostEvent::Click(ABSORB_UNDER_BTN_KEY)),
        "dismissing notice must pass pointer clicks through to underlying button: {:?}",
        rt.state().recorded_events.borrow()
    );
}

#[test]
fn notice_host_body_drag_selection_absorbs_full_gesture_without_host_leak() {
    let mut rt = AppRuntime::new(GestureAbsorptionTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(
                401,
                "Selectable Notice",
                "Drag across this diagnostic text",
            )
            .with_anchor(RectAnchor::TopCenter)
            .with_copyable(true),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let item_key = notice_host_item_key(ABSORB_HOST_KEY, 401);
    let rect = rt.widget_rect(item_key).expect("notice card rect");
    let start = Vec2::new(rect.origin.x + 56.0, rect.origin.y + rect.height() * 0.45);
    let mid = Vec2::new(rect.origin.x + 110.0, rect.origin.y + rect.height() * 0.45);
    let end = Vec2::new(rect.origin.x + 170.0, rect.origin.y + rect.height() * 0.45);

    rt.state().recorded_events.borrow_mut().clear();
    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let _ = rt.pointer_move(mid);
    let _ = rt.pointer_move(end);
    let _ = rt.pointer_up(end, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    assert!(
        rt.widget_selected_text(item_key)
            .is_some_and(|text| !text.is_empty()),
        "dragging across notice body must select text"
    );
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "drag selection gesture on notice must leak zero events to host reduce: {:?}",
        rt.state().recorded_events.borrow()
    );
}

#[test]
fn pointer_gesture_absorption_resets_cleanly_on_cancel_and_window_focus_loss() {
    let mut rt = AppRuntime::new(GestureAbsorptionTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(501, "Cancel Test", "Press then cancel")
                .with_anchor(RectAnchor::TopCenter)
                .with_copyable(true),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let item_key = notice_host_item_key(ABSORB_HOST_KEY, 501);
    let card_center = rt.widget_rect(item_key).expect("notice card rect").center();
    let outside_btn_center = rt
        .widget_rect(ABSORB_OUTSIDE_BTN_KEY)
        .expect("outside button rect")
        .center();

    // 1. 按下强吸收通知后触发 cancel_pointer：吸收态彻底清零，随后点击普通按钮正常送达。
    let _ = rt.pointer_move(card_center);
    let _ = rt.pointer_down(card_center, PointerButton::Left);
    let _ = rt.cancel_pointer();
    rt.state().recorded_events.borrow_mut().clear();
    pointer_click_at(&mut rt, outside_btn_center);
    assert!(
        rt.state()
            .recorded_events
            .borrow()
            .contains(&RecordedHostEvent::Click(ABSORB_OUTSIDE_BTN_KEY)),
        "click after cancel_pointer must reach outside button: {:?}",
        rt.state().recorded_events.borrow()
    );

    // 2. 按下强吸收通知后窗口失焦再复焦：吸收态彻底清零，随后点击普通按钮正常送达。
    let _ = rt.pointer_move(card_center);
    let _ = rt.pointer_down(card_center, PointerButton::Left);
    let _ = rt.set_window_focused(false);
    let _ = rt.set_window_focused(true);
    rt.state().recorded_events.borrow_mut().clear();
    pointer_click_at(&mut rt, outside_btn_center);
    assert!(
        rt.state()
            .recorded_events
            .borrow()
            .contains(&RecordedHostEvent::Click(ABSORB_OUTSIDE_BTN_KEY)),
        "click after window focus loss must reach outside button: {:?}",
        rt.state().recorded_events.borrow()
    );
}

#[test]
fn pointer_gesture_absorption_preserves_left_gesture_across_concurrent_right_click() {
    let mut rt = AppRuntime::new(GestureAbsorptionTestApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(601, "Multi Button Guard", "Hold left while clicking right")
                .with_anchor(RectAnchor::TopCenter)
                .with_copyable(true),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let item_key = notice_host_item_key(ABSORB_HOST_KEY, 601);
    let card_rect = rt.widget_rect(item_key).expect("notice card rect");
    let card_center = card_rect.center();
    let outside_btn_center = rt
        .widget_rect(ABSORB_OUTSIDE_BTN_KEY)
        .expect("outside button rect")
        .center();

    // 1. 左键按住强吸收通知期间，在通知上按下并抬起右键，随后左键拖拽并抬起：
    //    左键吸收态不得被右键抹除，宿主零收到左键 Drag/Up/Click，底层 AddressBar 保持关闭。
    rt.state().recorded_events.borrow_mut().clear();
    let _ = rt.pointer_move(card_center);
    let _ = rt.pointer_down(card_center, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    let _ = rt.pointer_down(card_center, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_up(card_center, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);

    // NoticeEntry 仅强吸收左键，右键事件本身可正常路由；清空右键记录后验证仍在进行的左键拖拽与抬起零泄漏。
    rt.state().recorded_events.borrow_mut().clear();
    let drag_end = Vec2::new(card_center.x + 24.0, card_center.y);
    let _ = rt.pointer_move(drag_end);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_up(drag_end, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "concurrent right-click on absorbed notice must not leak left gesture to host: {:?}",
        rt.state().recorded_events.borrow()
    );
    assert!(!rt.state().address_bar_state.editing);

    // 若子场景 1 在可复制通知上的右键弹出了内置文本右键菜单，先按 Esc 关闭以隔离场景 2。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.25);

    // 2. 在左键按住强吸收通知期间于外部普通按钮按下并抬起右键：
    //    外部右键不得破坏左键活跃吸收态，随后左键抬起与合成 Click 仍零穿透至宿主。
    let _ = rt.pointer_move(card_center);
    let _ = rt.pointer_down(card_center, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_down(outside_btn_center, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_up(outside_btn_center, PointerButton::Right);
    let _ = rt.frame(1.0 / 60.0);

    rt.state().recorded_events.borrow_mut().clear();
    let _ = rt.pointer_up(card_center, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "left PointerUp/Click after concurrent outside right-click must remain absorbed: {:?}",
        rt.state().recorded_events.borrow()
    );
    assert!(!rt.state().address_bar_state.editing);
}

#[test]
fn notice_host_toast_click_preserves_open_select_popup_and_active_search_box() {
    const GUARD_HOST_KEY: u64 = 0x1491_0001;
    const GUARD_SELECT_KEY: u64 = 0x1491_0002;
    const GUARD_SEARCH_KEY: u64 = 0x1491_0003;

    struct ToastDismissGuardState {
        manager: RefCell<NoticeManager>,
    }

    impl Default for ToastDismissGuardState {
        fn default() -> Self {
            Self {
                manager: RefCell::new(NoticeManager::new()),
            }
        }
    }

    struct ToastDismissGuardApp;

    impl Application for ToastDismissGuardApp {
        type State = ToastDismissGuardState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Self::State::default()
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
            ui.column(0x1491_0000, |col| {
                col.select(
                    GUARD_SELECT_KEY,
                    SelectDesc::new(
                        Rect::new(0.0, 0.0, 200.0, 32.0),
                        vec!["Alpha".into(), "Beta".into(), "Gamma".into()],
                    )
                    .selected(0),
                );
                col.search_box(
                    GUARD_SEARCH_KEY,
                    unbound_widgets::SearchBoxDesc::new(Rect::new(0.0, 0.0, 260.0, 32.0))
                        .with_placeholder("Search"),
                );
            });
            let mut mgr = state.manager.borrow_mut();
            let _ = ui.notice_host(GUARD_HOST_KEY, &mut mgr, NoticeHostConfig::default());
        }
    }

    let mut rt = AppRuntime::new(ToastDismissGuardApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());

    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(701, "Toast Guard", "Copy without dismissing popups")
                .with_anchor(RectAnchor::TopCenter)
                .with_copyable(true),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let item_key = notice_host_item_key(GUARD_HOST_KEY, 701);
    let card_rect = rt.widget_rect(item_key).expect("toast card rect");
    let layout = {
        let mgr = rt.state().manager.borrow();
        let entry = mgr.entry(701).expect("notice 701");
        layout_notice_card(entry, card_rect, false)
    };
    let copy_pos = layout.copy_rect.expect("copy button rect").center();

    // 1. 展开 Select 下拉弹层，再点击 OverlayKind::Toast 通知复制按钮：
    //    Select 弹层必须保持展开，不被外部轻退。
    let select_rect = rt.widget_rect(GUARD_SELECT_KEY).expect("select rect");
    let select_click_pos = Vec2::new(select_rect.origin.x + 24.0, select_rect.center().y);
    let _ = rt.pointer_move(select_click_pos);
    let _ = rt.pointer_down(select_click_pos, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.pointer_up(select_click_pos, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.context().select_is_open(GUARD_SELECT_KEY),
        "select popup must open before clicking toast"
    );

    pointer_click_at(&mut rt, copy_pos);
    assert!(
        rt.context().select_is_open(GUARD_SELECT_KEY),
        "clicking OverlayKind::Toast must not light-dismiss open Select popup"
    );

    // 2. 点击空白区关闭 Select 后，聚焦并输入 SearchBox，再点击 Toast 通知复制按钮：
    //    SearchBox 必须保持聚焦且输入内容完整保留。
    pointer_click_at(&mut rt, Vec2::new(900.0, 650.0));
    assert!(!rt.context().select_is_open(GUARD_SELECT_KEY));

    let search_rect = rt.widget_rect(GUARD_SEARCH_KEY).expect("search box rect");
    let search_click_pos = Vec2::new(search_rect.origin.x + 24.0, search_rect.center().y);
    pointer_click_at(&mut rt, search_click_pos);
    rt.focus_node(Some(GUARD_SEARCH_KEY));
    let _ = rt.text("rust");
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.context().focused_raw(), Some(GUARD_SEARCH_KEY));
    assert_eq!(
        rt.search_box_value(GUARD_SEARCH_KEY).as_deref(),
        Some("rust")
    );

    pointer_click_at(&mut rt, copy_pos);
    assert_eq!(
        rt.context().focused_raw(),
        Some(GUARD_SEARCH_KEY),
        "clicking OverlayKind::Toast must not blur focused SearchBox"
    );
    assert_eq!(
        rt.search_box_value(GUARD_SEARCH_KEY).as_deref(),
        Some("rust"),
        "clicking OverlayKind::Toast must preserve SearchBox text"
    );
}

#[test]
fn notice_host_compact_pill_overflow_bar_and_suppress_row_absorb_without_clickthrough() {
    const COV_HOST_KEY: u64 = 0x1492_0001;
    const COV_BG_BTN_KEY: u64 = 0x1492_0002;

    struct HostControlsOverlapState {
        manager: RefCell<NoticeManager>,
        prompt_registry: PromptDecisionRegistry,
        prompt_store: RefCell<PromptDecisionStore>,
        all_events: RefCell<Vec<NoticeHostEvent>>,
        last_output: RefCell<NoticeHostOutput>,
        recorded_events: RefCell<Vec<RecordedHostEvent>>,
    }

    impl Default for HostControlsOverlapState {
        fn default() -> Self {
            let mut registry = PromptDecisionRegistry::empty();
            registry.register(
                PromptDescriptor::new("notice.tip.absorb_sync", "Absorb sync", "Absorb sync")
                    .scope(PromptSuppressionScope::Persistent)
                    .action(NOTICE_HOST_SUPPRESSION_ACTION_ID, "Suppress", "Suppress"),
            );
            Self {
                manager: RefCell::new(NoticeManager::new()),
                prompt_registry: registry,
                prompt_store: RefCell::new(PromptDecisionStore::new()),
                all_events: RefCell::new(Vec::new()),
                last_output: RefCell::new(NoticeHostOutput::default()),
                recorded_events: RefCell::new(Vec::new()),
            }
        }
    }

    struct HostControlsOverlapApp;

    impl Application for HostControlsOverlapApp {
        type State = HostControlsOverlapState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Self::State::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::PointerDown { target, .. } => {
                    state
                        .recorded_events
                        .borrow_mut()
                        .push(RecordedHostEvent::PointerDown(target));
                }
                AppEvent::PointerUp { target, .. } => {
                    state
                        .recorded_events
                        .borrow_mut()
                        .push(RecordedHostEvent::PointerUp(target));
                }
                AppEvent::Click { node, .. } => {
                    state
                        .recorded_events
                        .borrow_mut()
                        .push(RecordedHostEvent::Click(node));
                }
                AppEvent::DoubleClick { node, .. } => {
                    state
                        .recorded_events
                        .borrow_mut()
                        .push(RecordedHostEvent::DoubleClick(node));
                }
                _ => {}
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 铺满视口的底层可点击按钮，确保所有锚点下的通知控件均与其几何重叠。
            ui.button(
                COV_BG_BTN_KEY,
                ButtonDesc::new(Rect::new(0.0, 0.0, 1024.0, 720.0), "Background"),
            );
            let mut mgr = state.manager.borrow_mut();
            let mut store = state.prompt_store.borrow_mut();
            let output = ui.notice_host_with(
                COV_HOST_KEY,
                &mut mgr,
                NoticeHostConfig::default(),
                NoticeHostCallbacks::new()
                    .with_prompt_decisions(&state.prompt_registry, &mut store),
            );
            state
                .all_events
                .borrow_mut()
                .extend(output.events.iter().cloned());
            *state.last_output.borrow_mut() = output;
        }
    }

    let mut rt = AppRuntime::new(HostControlsOverlapApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());

    // 1. CompactPill 重叠点击：零穿透至底层铺满按钮。
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(NoticeEntry::compact_pill(801, "Saved").with_anchor(RectAnchor::BottomCenter));
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let pill_key = notice_host_item_key(COV_HOST_KEY, 801);
    let pill_center = rt
        .widget_rect(pill_key)
        .expect("compact pill rect")
        .center();
    rt.state().recorded_events.borrow_mut().clear();
    pointer_click_at(&mut rt, pill_center);
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "clicking overlapping CompactPill must not leak to background button: {:?}",
        rt.state().recorded_events.borrow()
    );

    // 2. 抑制行（NoticeHostActionButtonWidget）重叠点击：持久化抑制生效且零穿透。
    {
        let mut mgr = rt.state().manager.borrow_mut();
        mgr.push(
            NoticeEntry::standard_card(802, "Auto Sync", "Uploads automatically")
                .with_anchor(RectAnchor::BottomRight)
                .with_suppression_key("notice.tip.absorb_sync"),
        );
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let suppress_key = notice_host_suppress_key(COV_HOST_KEY, 802);
    let suppress_center = rt
        .widget_rect(suppress_key)
        .expect("suppression row rect")
        .center();
    rt.state().recorded_events.borrow_mut().clear();
    pointer_click_at(&mut rt, suppress_center);
    assert_eq!(
        rt.state()
            .prompt_store
            .borrow()
            .get("notice.tip.absorb_sync"),
        Some(NOTICE_HOST_SUPPRESSION_ACTION_ID),
        "clicking suppression row must persist suppression decision"
    );
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "clicking overlapping suppression row must not leak to background button: {:?}",
        rt.state().recorded_events.borrow()
    );

    // 3. 溢出汇总条（NoticeOverflowBarWidget）重叠点击：打开历史抽屉且零穿透。
    {
        let mut mgr = rt.state().manager.borrow_mut();
        for i in 0..5u64 {
            mgr.push(
                NoticeEntry::standard_card(
                    810 + i,
                    format!("Overflow {i}"),
                    format!("Message {i}"),
                )
                .with_anchor(RectAnchor::BottomRight),
            );
        }
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let summary_key = notice_host_summary_key(
        COV_HOST_KEY,
        NoticeChannel::Transient,
        RectAnchor::BottomRight,
    );
    let summary_center = rt
        .widget_rect(summary_key)
        .expect("overflow summary bar rect")
        .center();
    rt.state().recorded_events.borrow_mut().clear();
    pointer_click_at(&mut rt, summary_center);
    assert!(
        rt.state().last_output.borrow().history_drawer_open,
        "clicking overflow summary bar must open history drawer"
    );
    assert!(
        rt.state().recorded_events.borrow().is_empty(),
        "clicking overlapping overflow summary bar must not leak to background button: {:?}",
        rt.state().recorded_events.borrow()
    );
}
