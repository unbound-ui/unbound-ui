use std::cell::RefCell;
use std::rc::Rc;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppEvent, AppRuntime, Application, EventOutcome, ScrollViewConfig, ViewBuilder, WidgetSpec,
    mix_key,
};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_theme::typography::geometry;
use unbound_widgets::ScrollPersistence;
use unbound_widgets::button::ButtonDesc;

const SCROLL_KEY: u64 = 0x1200_0001;
const CARD_KEYS: [u64; 4] = [0x1200_0010, 0x1200_0011, 0x1200_0012, 0x1200_0013];
const CLIP_BOX_KEY: u64 = 0x1200_0020;
const CLIP_CHILD_KEY: u64 = 0x1200_0021;

#[derive(Default)]
struct ClipQuerySnapshot {
    unclipped: [Option<Rect>; 4],
    clipped: [Option<Rect>; 4],
    clip_child_unclipped: Option<Rect>,
    clip_child_clipped: Option<Rect>,
}

struct ClipQueryApp {
    snapshot: Rc<RefCell<ClipQuerySnapshot>>,
}

impl Application for ClipQueryApp {
    type State = ();

    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut unbound_app::AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(300.0))
            .height(Dim::px(260.0));
        view.container(0x1200_0000, root_desc, |root| {
            let mut toolbar = RawNodeDesc::container()
                .width(Dim::px(300.0))
                .height(Dim::px(60.0));
            toolbar.flex_shrink = 0.0;
            root.container(0x1200_0002, toolbar, |_| {});

            let mut scroll_desc = RawNodeDesc::container()
                .width(Dim::px(300.0))
                .height(Dim::px(100.0));
            scroll_desc.flex_shrink = 0.0;
            root.scroll_view(
                SCROLL_KEY,
                ScrollViewConfig::vertical()
                    .layout(scroll_desc)
                    .persistence(ScrollPersistence::Ephemeral),
                |scroll| {
                    let mut stack = RawNodeDesc::container().column().width(Dim::px(300.0));
                    stack.flex_shrink = 0.0;
                    scroll.container(0x1200_0003, stack, |col| {
                        for &card_key in &CARD_KEYS {
                            let mut card = RawNodeDesc::container()
                                .width(Dim::px(300.0))
                                .height(Dim::px(50.0));
                            card.flex_shrink = 0.0;
                            col.container(card_key, card, |_| {});
                        }
                    });
                },
            );

            let mut clip_box = RawNodeDesc::container()
                .width(Dim::px(100.0))
                .height(Dim::px(50.0))
                .flags(NodeFlags::CLIP);
            clip_box.flex_shrink = 0.0;
            root.container(CLIP_BOX_KEY, clip_box, |box_ui| {
                let mut child = RawNodeDesc::container()
                    .width(Dim::px(200.0))
                    .height(Dim::px(50.0));
                child.flex_shrink = 0.0;
                box_ui.container(CLIP_CHILD_KEY, child, |_| {});
            });

            let mut snap = self.snapshot.borrow_mut();
            for (idx, &card_key) in CARD_KEYS.iter().enumerate() {
                snap.unclipped[idx] = root.widget_rect(card_key);
                snap.clipped[idx] = root.widget_clipped_rect(card_key);
            }
            snap.clip_child_unclipped = root.widget_rect(CLIP_CHILD_KEY);
            snap.clip_child_clipped = root.widget_clipped_rect(CLIP_CHILD_KEY);
        });
    }
}

#[test]
fn widget_clipped_rect_intersects_scroll_and_clip_ancestors_without_mutating_widget_rect() {
    let snapshot = Rc::new(RefCell::new(ClipQuerySnapshot::default()));
    let mut runtime = AppRuntime::new(
        ClipQueryApp {
            snapshot: Rc::clone(&snapshot),
        },
        Vec2::new(300.0, 260.0),
    );

    runtime.frame(0.0);
    runtime.invalidate();
    runtime.frame(1.0 / 60.0);

    {
        let snap = snapshot.borrow();
        let c0 = snap.clipped[0].expect("card 0 should be visible at scroll 0");
        assert!((c0.origin.y - 60.0).abs() < 0.5);
        assert!((c0.height() - 50.0).abs() < 0.5);
        assert!(snap.unclipped[2].is_some());
        assert!(snap.clipped[2].is_none());
        let child_raw = snap
            .clip_child_unclipped
            .expect("clip child raw rect exists");
        let child_clipped = snap
            .clip_child_clipped
            .expect("clip child clipped rect exists");
        assert!((child_raw.width() - 200.0).abs() < 0.5);
        assert!((child_clipped.width() - 100.0).abs() < 0.5);
    }

    runtime
        .context_mut()
        .scroll_to(SCROLL_KEY, Vec2::new(0.0, 75.0));
    runtime.frame(2.0 / 60.0);
    runtime.invalidate();
    runtime.frame(3.0 / 60.0);

    let snap = snapshot.borrow();
    let c0_raw = snap.unclipped[0].expect("widget_rect keeps scrolled logical rect");
    assert!((c0_raw.origin.y - (-15.0)).abs() < 0.5);
    assert!((c0_raw.height() - 50.0).abs() < 0.5);
    assert!(
        snap.clipped[0].is_none(),
        "fully scrolled-out card must return None from widget_clipped_rect"
    );

    let c1_raw = snap.unclipped[1].expect("card 1 unclipped rect");
    let c1_clipped = snap.clipped[1].expect("card 1 partially visible");
    assert!((c1_raw.origin.y - 35.0).abs() < 0.5);
    assert!((c1_clipped.origin.y - 60.0).abs() < 0.5);
    assert!((c1_clipped.height() - 25.0).abs() < 0.5);

    let c2_clipped = snap.clipped[2].expect("card 2 fully visible");
    assert!((c2_clipped.origin.y - 85.0).abs() < 0.5);
    assert!((c2_clipped.height() - 50.0).abs() < 0.5);

    let c3_clipped = snap.clipped[3].expect("card 3 partially visible at bottom");
    assert!((c3_clipped.origin.y - 135.0).abs() < 0.5);
    assert!((c3_clipped.height() - 25.0).abs() < 0.5);
}

const SUBTREE_ROOT_KEY: u64 = 0x1200_1000;
const TOOLBAR_KEY: u64 = 0x1200_1001;
const TOOLBAR_BTN_KEY: u64 = 0x1200_1002;
const BROWSER_PANE_KEY: u64 = 0x1200_1003;
const BROWSER_CARD_KEY: u64 = 0x1200_1004;
const PORTAL_KEY: u64 = 0x1200_1005;
const PORTAL_BTN_KEY: u64 = 0x1200_1006;

struct HoverSubtreeApp;

impl Application for HoverSubtreeApp {
    type State = ();

    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut unbound_app::AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(400.0))
            .height(Dim::px(300.0));
        view.container(SUBTREE_ROOT_KEY, root_desc, |root| {
            let mut toolbar_desc = RawNodeDesc::container()
                .row()
                .width(Dim::px(400.0))
                .height(Dim::px(48.0));
            toolbar_desc.flex_shrink = 0.0;
            root.container(TOOLBAR_KEY, toolbar_desc, |bar| {
                bar.widget(
                    TOOLBAR_BTN_KEY,
                    RawNodeDesc::container()
                        .width(Dim::px(120.0))
                        .height(Dim::px(36.0)),
                    WidgetSpec::UiWidget(std::sync::Arc::new(ButtonDesc::new(
                        Rect::ZERO,
                        "Toolbar",
                    ))),
                );
            });

            let mut pane_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(400.0))
                .height(Dim::px(200.0));
            pane_desc.flex_shrink = 0.0;
            root.container(BROWSER_PANE_KEY, pane_desc, |pane| {
                let anon = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(400.0))
                    .height(Dim::px(100.0));
                pane.container(0u64, anon, |inner| {
                    inner.widget(
                        BROWSER_CARD_KEY,
                        RawNodeDesc::container()
                            .width(Dim::px(120.0))
                            .height(Dim::px(40.0)),
                        WidgetSpec::UiWidget(std::sync::Arc::new(ButtonDesc::new(
                            Rect::ZERO,
                            "Card",
                        ))),
                    );
                });

                let portal_desc = RawNodeDesc::container()
                    .absolute()
                    .bounds(220.0, 60.0, 140.0, 48.0)
                    .flags(NodeFlags::PORTAL_ROOT);
                pane.container(PORTAL_KEY, portal_desc, |portal| {
                    portal.widget(
                        PORTAL_BTN_KEY,
                        RawNodeDesc::container()
                            .width(Dim::px(120.0))
                            .height(Dim::px(36.0)),
                        WidgetSpec::UiWidget(std::sync::Arc::new(ButtonDesc::new(
                            Rect::ZERO,
                            "Floating",
                        ))),
                    );
                });
            });
        });
    }
}

#[test]
fn is_hovered_in_subtree_tracks_layout_parent_chain_and_isolates_siblings_and_portals() {
    let mut runtime = AppRuntime::new(HoverSubtreeApp, Vec2::new(400.0, 300.0));
    runtime.frame(0.0);

    assert!(!runtime.context().is_hovered_in_subtree(0));
    assert!(!runtime.context().is_hovered_in_subtree(BROWSER_PANE_KEY));
    assert!(!runtime.context().is_hovered_in_subtree(TOOLBAR_KEY));

    let card_rect = runtime
        .widget_rect(BROWSER_CARD_KEY)
        .expect("browser card rect exists");
    runtime.pointer_move(card_rect.center());
    assert_eq!(runtime.context().hovered, Some(BROWSER_CARD_KEY));
    assert!(runtime.context().is_hovered_in_subtree(BROWSER_CARD_KEY));
    assert!(runtime.context().is_hovered_in_subtree(BROWSER_PANE_KEY));
    assert!(runtime.context().is_hovered_in_subtree(SUBTREE_ROOT_KEY));
    assert!(!runtime.context().is_hovered_in_subtree(TOOLBAR_KEY));
    assert!(!runtime.context().is_hovered_in_subtree(PORTAL_KEY));

    let tb_rect = runtime
        .widget_rect(TOOLBAR_BTN_KEY)
        .expect("toolbar button rect exists");
    runtime.pointer_move(tb_rect.center());
    assert_eq!(runtime.context().hovered, Some(TOOLBAR_BTN_KEY));
    assert!(runtime.context().is_hovered_in_subtree(TOOLBAR_BTN_KEY));
    assert!(runtime.context().is_hovered_in_subtree(TOOLBAR_KEY));
    assert!(runtime.context().is_hovered_in_subtree(SUBTREE_ROOT_KEY));
    assert!(!runtime.context().is_hovered_in_subtree(BROWSER_PANE_KEY));

    let portal_rect = runtime
        .widget_rect(PORTAL_BTN_KEY)
        .expect("portal button rect exists");
    runtime.pointer_move(portal_rect.center());
    assert_eq!(runtime.context().hovered, Some(PORTAL_BTN_KEY));
    assert!(runtime.context().is_hovered_in_subtree(PORTAL_BTN_KEY));
    assert!(runtime.context().is_hovered_in_subtree(PORTAL_KEY));
    assert!(!runtime.context().is_hovered_in_subtree(BROWSER_PANE_KEY));
}

type MonitorSyncLog = Rc<RefCell<Vec<(isize, Option<u64>)>>>;

struct MonitorSyncApp {
    observed_in_reduce: MonitorSyncLog,
}

impl Application for MonitorSyncApp {
    type State = ();

    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut unbound_app::AppContext,
    ) -> EventOutcome {
        if let AppEvent::MonitorChanged { monitor_id } = event {
            self.observed_in_reduce
                .borrow_mut()
                .push((monitor_id, ctx.monitor_id()));
        }
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder) {}
}

#[test]
fn app_context_exposes_readonly_native_hwnd_and_monitor_id_and_syncs_on_monitor_change() {
    let observed = Rc::new(RefCell::new(Vec::new()));
    let mut runtime = AppRuntime::new(
        MonitorSyncApp {
            observed_in_reduce: Rc::clone(&observed),
        },
        Vec2::new(320.0, 200.0),
    );

    assert_eq!(runtime.context().native_hwnd(), None);
    assert_eq!(runtime.context().monitor_id(), None);

    runtime.set_native_hwnd(Some(0x1234_5678));
    runtime.set_monitor_id(Some(0x00AB_CDEF));
    assert_eq!(runtime.context().native_hwnd(), Some(0x1234_5678));
    assert_eq!(runtime.context().monitor_id(), Some(0x00AB_CDEF));

    runtime.set_native_hwnd(Some(0));
    runtime.set_monitor_id(Some(0));
    assert_eq!(runtime.context().native_hwnd(), None);
    assert_eq!(runtime.context().monitor_id(), None);

    let _ = runtime.notify_monitor_changed(0x4242);
    assert_eq!(runtime.context().monitor_id(), Some(0x4242));
    assert_eq!(*observed.borrow(), vec![(0x4242, Some(0x4242))]);

    let _ = runtime.notify_monitor_changed(0);
    assert_eq!(runtime.context().monitor_id(), None);
    assert_eq!(*observed.borrow(), vec![(0x4242, Some(0x4242)), (0, None)]);
}

const SIDEBAR_ITEM_KEY: u64 = 0x1200_2001;

struct SettingsSidebarIconApp;

impl Application for SettingsSidebarIconApp {
    type State = ();

    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut unbound_app::AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let col = RawNodeDesc::container()
            .column()
            .width(Dim::px(260.0))
            .height(Dim::px(120.0));
        view.container(0x1200_2000, col, |ui| {
            ui.win11_nav_sidebar_item(SIDEBAR_ITEM_KEY, FluentIcon::Settings, "Appearance", true);
        });
    }
}

#[test]
fn win11_nav_sidebar_item_uses_settings_20px_icon_size_while_preserving_16px_nav_constant() {
    assert!((geometry::NAV_ICON_SIZE - 16.0).abs() < f32::EPSILON);
    assert!((geometry::SETTINGS_NAV_ICON_SIZE - 20.0).abs() < f32::EPSILON);

    let mut runtime = AppRuntime::new(SettingsSidebarIconApp, Vec2::new(260.0, 120.0));
    runtime.frame(0.0);

    let icon_key = mix_key(SIDEBAR_ITEM_KEY, 0x51de_1c01);
    let icon_rect = runtime
        .widget_rect(icon_key)
        .expect("settings sidebar icon widget should be mounted");
    assert!(
        (icon_rect.width() - 20.0).abs() < 0.5 && (icon_rect.height() - 20.0).abs() < 0.5,
        "settings sidebar icon must lay out at 20x20, got {:?}",
        icon_rect.size
    );
}

#[derive(Default)]
struct LiveQuerySnapshot {
    live_rect: Option<Rect>,
    live_clipped: Option<Rect>,
    missing_live_rect: Option<Rect>,
    missing_live_clipped: Option<Rect>,
    world_rect: Option<Rect>,
}

struct LiveQueryApp {
    snapshot: Rc<RefCell<LiveQuerySnapshot>>,
}

impl Application for LiveQueryApp {
    type State = ();

    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut unbound_app::AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        const ROOT_KEY: u64 = 0x1782_0001;
        const CLIP_KEY: u64 = 0x1782_0002;
        const CHILD_KEY: u64 = 0x1782_0003;
        const MISSING_KEY: u64 = 0x1782_9999;

        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(240.0))
            .height(Dim::px(120.0));
        view.container(ROOT_KEY, root_desc, |root| {
            let mut clip_box = RawNodeDesc::container()
                .width(Dim::px(100.0))
                .height(Dim::px(60.0))
                .flags(NodeFlags::CLIP);
            clip_box.flex_shrink = 0.0;
            root.container(CLIP_KEY, clip_box, |box_ui| {
                let mut child = RawNodeDesc::container()
                    .width(Dim::px(200.0))
                    .height(Dim::px(40.0));
                child.flex_shrink = 0.0;
                box_ui.container(CHILD_KEY, child, |_| {});
            });

            let mut snap = self.snapshot.borrow_mut();
            snap.live_rect = root.widget_live_rect(CHILD_KEY);
            snap.live_clipped = root.widget_live_clipped_rect(CHILD_KEY);
            snap.missing_live_rect = root.widget_live_rect(MISSING_KEY);
            snap.missing_live_clipped = root.widget_live_clipped_rect(MISSING_KEY);
            snap.world_rect = root
                .world()
                .find_key(CHILD_KEY)
                .and_then(|id| root.world().get(id))
                .map(|node| node.world_rect);
        });
    }
}

#[test]
fn widget_live_rect_and_world_accessor_expose_live_nodes_without_stale_fallback() {
    let snapshot = Rc::new(RefCell::new(LiveQuerySnapshot::default()));
    let mut runtime = AppRuntime::new(
        LiveQueryApp {
            snapshot: Rc::clone(&snapshot),
        },
        Vec2::new(240.0, 120.0),
    );

    runtime.frame(0.0);
    runtime.invalidate();
    runtime.frame(1.0 / 60.0);

    let snap = snapshot.borrow();
    let live = snap.live_rect.expect("live node rect must exist");
    let clipped = snap.live_clipped.expect("live clipped rect must exist");
    let world_rect = snap
        .world_rect
        .expect("ViewBuilder::world() must expose live UiWorld node");
    assert!((live.width() - 200.0).abs() < 0.5);
    assert!((clipped.width() - 100.0).abs() < 0.5);
    assert!((world_rect.width() - 200.0).abs() < 0.5);
    assert!(snap.missing_live_rect.is_none());
    assert!(snap.missing_live_clipped.is_none());
}
