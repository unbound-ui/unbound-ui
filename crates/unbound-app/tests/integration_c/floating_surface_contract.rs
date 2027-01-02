use unbound_app::flyout::{FlyoutAvoidanceConfig, FlyoutDesc, FlyoutExtent, FlyoutPadding};
use unbound_app::idle_auto_hide::{IdleAutoHideConfig, IdleAutoHideController, IdleAutoHidePhase};
use unbound_app::prelude::*;
use unbound_app::{AppKey, Edges, FocusId, ModalSizePreset, StandardModal, collect_backdrops};
use unbound_input::PointerButton;
use unbound_theme::SurfaceStyle;
use unbound_widgets::avoidance::{AvoidanceRole, ExclusionZone};
use unbound_widgets::overlay::{OverlayKind, OverlayMotionKind, OverlayPaddingPreset};
use unbound_widgets::{ButtonDesc, ScrollState, TooltipDesc};

const HOST_BTN: u64 = 0xF100_0001;
const ISLAND_KEY: u64 = 0xF100_0010;
const ISLAND_BTN: u64 = 0xF100_0011;
const POPOVER_KEY: u64 = 0xF100_0020;
const POPOVER_BTN: u64 = 0xF100_0021;
const SCROLL_KEY: u64 = 0xF100_0030;
const MODAL_KEY: u64 = 0xF100_0040;

struct TooltipAndFocusState {
    show_island: bool,
    show_popover: bool,
}

struct TooltipAndFocusApp;

impl Application for TooltipAndFocusApp {
    type State = TooltipAndFocusState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TooltipAndFocusState {
            show_island: false,
            show_popover: false,
        }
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
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let host_rect = Rect::new(40.0, 200.0, 140.0, 36.0);

        ui.container(
            ui_key!("fs_host_btn_wrap"),
            RawNodeDesc::container().absolute().bounds(
                host_rect.origin.x,
                host_rect.origin.y,
                host_rect.width(),
                host_rect.height(),
            ),
            |c| {
                c.button(HOST_BTN, ButtonDesc::label("Host Button"));
            },
        );
        ui.tooltip_for(
            HOST_BTN,
            TooltipDesc::labeled(host_rect, viewport, "Host tooltip"),
        );

        if state.show_island {
            let desc = FloatingSurfaceDesc::row(Vec2::new(40.0, 40.0))
                .with_padding_preset(OverlayPaddingPreset::Compact)
                .with_motion(OverlayMotionKind::Fade);
            let _ = ui.floating_surface(ISLAND_KEY, desc, |island| {
                island.button(ISLAND_BTN, ButtonDesc::label("Island Action"));
            });
            ui.tooltip_for(
                ISLAND_BTN,
                TooltipDesc::labeled(
                    Rect::new(40.0, 40.0, 120.0, 36.0),
                    viewport,
                    "Island tooltip",
                ),
            );
        }

        if state.show_popover {
            let pop_desc = FlyoutDesc::floating(Vec2::new(360.0, 160.0), 220.0)
                .with_padding_preset(OverlayPaddingPreset::Comfortable);
            let _ = ui.flyout_simple(POPOVER_KEY, pop_desc, |body| {
                body.button(POPOVER_BTN, ButtonDesc::label("Popover Action"));
            });
            ui.tooltip_for(
                POPOVER_BTN,
                TooltipDesc::labeled(
                    Rect::new(360.0, 160.0, 140.0, 36.0),
                    viewport,
                    "Popover tooltip",
                ),
            );
        }
    }
}

#[test]
fn floating_surface_preserves_host_and_island_managed_tooltips_and_does_not_steal_focus() {
    let mut rt = AppRuntime::new(TooltipAndFocusApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    rt.pointer_down(Vec2::new(100.0, 218.0), PointerButton::Left);
    rt.pointer_up(Vec2::new(100.0, 218.0), PointerButton::Left);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(HOST_BTN)));

    rt.state_mut().show_island = true;
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    assert!(rt.overlays().stack().contains(ISLAND_KEY));
    assert!(rt.overlays().is_non_blocking_overlay(ISLAND_KEY));
    assert!(!rt.overlays().has_blocking_overlay());
    assert_eq!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN)),
        "opening FloatingSurface must not steal focus from host control"
    );

    rt.pointer_move(Vec2::new(100.0, 218.0));
    let _ = rt.tick_with_clock(0.1, 0.45);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(HOST_BTN),
        "host button managed tooltip must trigger while FloatingSurface is mounted"
    );

    let island_btn_rect = rt
        .widget_rect(ISLAND_BTN)
        .expect("island button must lay out");
    let island_center = island_btn_rect.center();
    rt.pointer_move(island_center);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(ISLAND_BTN),
        "island internal button managed tooltip must trigger normally"
    );

    rt.pointer_down(Vec2::new(700.0, 500.0), PointerButton::Left);
    rt.pointer_up(Vec2::new(700.0, 500.0), PointerButton::Left);
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert!(
        rt.overlays().stack().contains(ISLAND_KEY),
        "FloatingSurface must not light-dismiss on outside click or Escape"
    );

    rt.state_mut().show_popover = true;
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.overlays().has_blocking_overlay());

    rt.pointer_move(Vec2::new(100.0, 218.0));
    let _ = rt.tick_with_clock(0.1, 0.45);
    assert_eq!(
        rt.active_managed_tooltip(),
        None,
        "blocking Popover must still suppress host tooltip outside its subtree"
    );

    let pop_btn_rect = rt
        .widget_rect(POPOVER_BTN)
        .expect("popover button must lay out");
    rt.pointer_move(pop_btn_rect.center());
    let _ = rt.tick_with_clock(0.1, 0.45);
    assert_eq!(
        rt.active_managed_tooltip(),
        Some(POPOVER_BTN),
        "tooltip inside active Popover subtree must remain allowed"
    );
}

struct ScrollWheelState {
    show_modal: bool,
}

struct ScrollWheelApp;

impl Application for ScrollWheelApp {
    type State = ScrollWheelState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ScrollWheelState { show_modal: false }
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
        ui.container(
            ui_key!("fs_scroll_host"),
            RawNodeDesc::container()
                .absolute()
                .bounds(0.0, 0.0, 800.0, 600.0),
            |host| {
                host.scroll_view(SCROLL_KEY, ScrollViewConfig::vertical(), |sv| {
                    sv.container(
                        ui_key!("fs_scroll_inner"),
                        RawNodeDesc::container()
                            .column()
                            .width(Dim::px(800.0))
                            .height(Dim::px(1400.0)),
                        |_| {},
                    );
                });
            },
        );

        let desc = FloatingSurfaceDesc::row(Vec2::new(40.0, 40.0))
            .with_width(FlyoutExtent::Fixed(220.0))
            .with_height(FlyoutExtent::Fixed(48.0));
        let _ = ui.floating_surface(ISLAND_KEY, desc, |island| {
            island.button(ISLAND_BTN, ButtonDesc::label("Zoom 100%"));
        });

        if state.show_modal {
            ui.modal(
                StandardModal::new(MODAL_KEY, ModalSizePreset::Sm).title("Confirm"),
                |body| {
                    body.text_primary(ui_key!("fs_modal_text"), "Blocking modal", 14.0, 400);
                },
            );
        }
    }
}

#[test]
fn floating_surface_does_not_block_sibling_or_underlying_scroll_area_wheel() {
    let mut rt = AppRuntime::new(ScrollWheelApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    rt.wheel(Vec2::new(450.0, 300.0), Vec2::new(0.0, -2.0));
    let offset_after_outside = rt.with_state::<ScrollState, _>(SCROLL_KEY, |s| s.offset().y);
    assert!(
        offset_after_outside > 10.0,
        "sibling scroll area must scroll outside FloatingSurface, got {offset_after_outside}"
    );

    let island_btn_rect = rt
        .widget_rect(ISLAND_BTN)
        .expect("floating surface button must lay out");
    rt.wheel(island_btn_rect.center(), Vec2::new(0.0, -2.0));
    let offset_after_over_island = rt.with_state::<ScrollState, _>(SCROLL_KEY, |s| s.offset().y);
    assert!(
        offset_after_over_island > offset_after_outside + 10.0,
        "non-scrolling FloatingSurface must not block underlying scroll area wheel: before={offset_after_outside}, after={offset_after_over_island}"
    );

    rt.state_mut().show_modal = true;
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    rt.wheel(Vec2::new(450.0, 300.0), Vec2::new(0.0, -2.0));
    let offset_after_modal = rt.with_state::<ScrollState, _>(SCROLL_KEY, |s| s.offset().y);
    assert!(
        (offset_after_modal - offset_after_over_island).abs() < 0.01,
        "blocking Modal must still prevent background scroll area wheel"
    );
}

struct CompositionState {
    idle: IdleAutoHideController,
    avoid_exclusion: bool,
}

struct CompositionApp;

impl Application for CompositionApp {
    type State = CompositionState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let cfg = IdleAutoHideConfig {
            enabled: true,
            idle_delay_ms: 500,
            fade_out_ms: 0,
            ..Default::default()
        };
        CompositionState {
            idle: IdleAutoHideController::new(cfg),
            avoid_exclusion: true,
        }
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
        if state.avoid_exclusion {
            ui.register_avoidance_exclusion_zone(ExclusionZone::new(Rect::new(
                0.0, 0.0, 260.0, 120.0,
            )));
        }
        let mut desc = FloatingSurfaceDesc::row(Vec2::new(20.0, 20.0))
            .with_width(FlyoutExtent::Fixed(180.0))
            .with_height(FlyoutExtent::Fixed(44.0))
            .with_padding_preset(OverlayPaddingPreset::Compact)
            .with_idle_auto_hide(&state.idle);
        if state.avoid_exclusion {
            desc = desc.with_avoidance(FlyoutAvoidanceConfig {
                role: AvoidanceRole::Movable,
                ..FlyoutAvoidanceConfig::default()
            });
        }
        let _ = ui.floating_surface(ISLAND_KEY, desc, |island| {
            island.button(ISLAND_BTN, ButtonDesc::label("Floating Tool"));
        });
    }
}

#[test]
fn floating_surface_composes_surface_chrome_avoidance_and_idle_auto_hide() {
    let mut rt = AppRuntime::new(CompositionApp, Vec2::new(800.0, 600.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.context_mut().motion_policy.reduced_motion = true;
    rt.frame(1.0 / 60.0);

    let acrylic_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
    assert!(
        !acrylic_backdrops.is_empty(),
        "FloatingSurface must emit backdrop via SurfaceChrome::overlay in Acrylic style"
    );
    let resolved_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == ISLAND_KEY)
        .expect("FloatingSurface must register in OverlayStack")
        .bounds;
    let exclusion = Rect::new(0.0, 0.0, 260.0, 120.0);
    assert!(
        !resolved_bounds.intersects(&exclusion),
        "FloatingSurface with AvoidanceSession must shift clear of exclusion zone: {resolved_bounds:?}"
    );

    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.frame(1.0 / 60.0);
    let solid_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
    assert!(
        solid_backdrops.is_empty(),
        "FloatingSurface must respond to global SurfaceStyle::Solid by disabling backdrop blur"
    );

    let _ = rt
        .state_mut()
        .idle
        .tick(1.0, unbound_anim::MotionPolicy::reduced());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.overlays().stack().contains(ISLAND_KEY),
        "hidden FloatingSurface must unregister from OverlayManager"
    );
    assert!(
        rt.widget_rect(ISLAND_BTN).is_none(),
        "hidden FloatingSurface must unmount its subtree and emit zero hit regions"
    );

    rt.state_mut()
        .idle
        .reset_idle_timer(unbound_anim::MotionPolicy::reduced());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.overlays().stack().contains(ISLAND_KEY));
    assert!(rt.widget_rect(ISLAND_BTN).is_some());
}

#[test]
fn floating_surface_applies_idle_opacity_during_fade_out() {
    let mut rt = AppRuntime::new(CompositionApp, Vec2::new(800.0, 600.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.state_mut().avoid_exclusion = false;
    rt.state_mut().idle = IdleAutoHideController::new(IdleAutoHideConfig {
        enabled: true,
        idle_delay_ms: 100,
        fade_out_ms: 200,
        ..Default::default()
    });
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let policy = unbound_anim::MotionPolicy::normal();
    let _ = rt.state_mut().idle.tick(0.15, policy);
    let _ = rt.state_mut().idle.tick(0.10, policy);
    assert_eq!(rt.state().idle.phase(), IdleAutoHidePhase::FadingOut);
    let mid_opacity = rt.state().idle.opacity();
    assert!(
        mid_opacity > 0.05 && mid_opacity < 0.95,
        "expected mid-fade opacity in (0.05, 0.95), got {mid_opacity}"
    );

    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let overlay_node = rt
        .world()
        .find_key(ISLAND_KEY)
        .expect("fading FloatingSurface must remain mounted");
    let node_opacity = rt.world().get(overlay_node).expect("node").desc.opacity;
    assert!(
        (node_opacity - mid_opacity).abs() < 0.02,
        "container_desc opacity ({node_opacity}) must track idle_opacity ({mid_opacity})"
    );
    let has_faded_surface = rt
        .scene()
        .primitives
        .iter()
        .any(|p| (p.opacity() - mid_opacity).abs() < 0.05);
    assert!(
        has_faded_surface,
        "SurfaceChrome::overlay and child primitives must reflect mid-fade opacity ({mid_opacity})"
    );
}

#[test]
fn flyout_padding_preset_and_overlay_motion_kind_contract() {
    let none_pad = FlyoutPadding::from(OverlayPaddingPreset::None);
    assert_eq!(none_pad.as_preset(), Some(OverlayPaddingPreset::None));
    assert_eq!(none_pad.to_edges(), Edges::ZERO);

    let compact_desc = FlyoutDesc::floating(Vec2::new(20.0, 20.0), 200.0)
        .with_padding_preset(OverlayPaddingPreset::Compact)
        .with_kind(OverlayKind::FloatingChrome);
    assert_eq!(
        compact_desc.padding.as_preset(),
        Some(OverlayPaddingPreset::Compact)
    );
    assert_eq!(compact_desc.motion, OverlayMotionKind::Fade);
    assert_eq!(
        compact_desc.resolved_motion(true).effective_kind,
        OverlayMotionKind::None
    );
    assert!(!compact_desc.resolved_motion(true).allow_spatial_motion);
}

#[test]
fn floating_surface_constrain_to_rect_clamps_inside_local_container() {
    const LOCAL_ISLAND_KEY: u64 = 0xF100_0501;
    const LOCAL_ISLAND_BTN: u64 = 0xF100_0502;
    const LOCAL_BOUNDS: Rect = Rect::new(100.0, 80.0, 260.0, 200.0);
    const MARGIN: f32 = 8.0;

    struct ConstrainedIslandApp;

    impl Application for ConstrainedIslandApp {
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
            let desc = FloatingSurfaceDesc::row(Vec2::new(340.0, 260.0))
                .with_width(FlyoutExtent::Fixed(180.0))
                .with_height(FlyoutExtent::Fixed(48.0))
                .with_safe_margin(MARGIN)
                .with_constrain_to_rect(LOCAL_BOUNDS);
            let _ = ui.floating_surface(LOCAL_ISLAND_KEY, desc, |island| {
                island.button(LOCAL_ISLAND_BTN, ButtonDesc::label("Constrained"));
            });
        }
    }

    let mut rt = AppRuntime::new(ConstrainedIslandApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    let node = rt
        .world()
        .find_key(LOCAL_ISLAND_KEY)
        .expect("constrained FloatingSurface must mount");
    let rect = rt.world().get(node).expect("node").world_rect;
    let safe_left = LOCAL_BOUNDS.origin.x + MARGIN;
    let safe_top = LOCAL_BOUNDS.origin.y + MARGIN;
    let safe_right = LOCAL_BOUNDS.max().x - MARGIN;
    let safe_bottom = LOCAL_BOUNDS.max().y - MARGIN;

    assert!(
        rect.origin.x >= safe_left - 0.5 && rect.max().x <= safe_right + 0.5,
        "FloatingSurface x range [{}, {}] must stay within local safe [{safe_left}, {safe_right}]",
        rect.origin.x,
        rect.max().x
    );
    assert!(
        rect.origin.y >= safe_top - 0.5 && rect.max().y <= safe_bottom + 0.5,
        "FloatingSurface y range [{}, {}] must stay within local safe [{safe_top}, {safe_bottom}]",
        rect.origin.y,
        rect.max().y
    );
}

#[test]
fn anchored_flyout_constrain_to_rect_flips_and_clamps_inside_local_container() {
    const LOCAL_ANCHOR_KEY: u64 = 0xF100_0510;
    const LOCAL_FLYOUT_KEY: u64 = 0xF100_0511;
    const LOCAL_FLYOUT_BTN: u64 = 0xF100_0512;
    const LOCAL_BOUNDS: Rect = Rect::new(120.0, 100.0, 300.0, 220.0);
    const MARGIN: f32 = 6.0;

    struct ConstrainedFlyoutApp;

    impl Application for ConstrainedFlyoutApp {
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
            ui.container(
                ui_key!("constrained_flyout_anchor_wrap"),
                RawNodeDesc::container()
                    .absolute()
                    .bounds(300.0, 270.0, 100.0, 36.0),
                |c| {
                    c.button(LOCAL_ANCHOR_KEY, ButtonDesc::label("Anchor"));
                },
            );
            let desc =
                FlyoutDesc::anchored(LOCAL_ANCHOR_KEY, unbound_widgets::Placement::BottomStart)
                    .with_width(FlyoutExtent::Fixed(180.0))
                    .with_height(FlyoutExtent::Fixed(80.0))
                    .with_safe_margin(MARGIN)
                    .with_constrain_to_rect(LOCAL_BOUNDS);
            let _ = ui.flyout_simple(LOCAL_FLYOUT_KEY, desc, |body| {
                body.button(LOCAL_FLYOUT_BTN, ButtonDesc::label("Item"));
            });
        }
    }

    let mut rt = AppRuntime::new(ConstrainedFlyoutApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    let node = rt
        .world()
        .find_key(LOCAL_FLYOUT_KEY)
        .expect("constrained anchored Flyout must mount");
    let rect = rt.world().get(node).expect("node").world_rect;
    let safe_left = LOCAL_BOUNDS.origin.x + MARGIN;
    let safe_top = LOCAL_BOUNDS.origin.y + MARGIN;
    let safe_right = LOCAL_BOUNDS.max().x - MARGIN;
    let safe_bottom = LOCAL_BOUNDS.max().y - MARGIN;

    assert!(
        rect.origin.x >= safe_left - 0.5 && rect.max().x <= safe_right + 0.5,
        "anchored Flyout x range [{}, {}] must stay within local safe [{safe_left}, {safe_right}]",
        rect.origin.x,
        rect.max().x
    );
    assert!(
        rect.origin.y >= safe_top - 0.5 && rect.max().y <= safe_bottom + 0.5,
        "anchored Flyout y range [{}, {}] must stay within local safe [{safe_top}, {safe_bottom}]",
        rect.origin.y,
        rect.max().y
    );
    assert!(
        rect.max().y <= 270.0 + 0.5,
        "anchored Flyout must flip above bottom-edge anchor inside local bounds (got max_y={})",
        rect.max().y
    );
}
