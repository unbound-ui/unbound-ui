use unbound_app::prelude::*;
use unbound_app::{Edges, ModalSizePreset, StandardModal, collect_backdrops};
use unbound_input::{DefaultActionPolicy, EscapePolicy};

const HOST_BTN_KEY: u64 = 0xD173_4001;
const DRAWER_SCRIM_KEY: u64 = 0xD173_4010;
const DRAWER_CARD_KEY: u64 = 0xD173_4011;
const DRAWER_BTN_A: u64 = 0xD173_4012;
const DRAWER_BTN_B: u64 = 0xD173_4013;

const PALETTE_KEY: u64 = 0xD173_4030;
const TOUR_KEY: u64 = 0xD173_4040;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawerSideMode {
    Left,
    Right,
}

struct DrawerSymmetryState {
    side: DrawerSideMode,
    open: bool,
    dismissed: Vec<u64>,
    clicked: Vec<u64>,
}

struct DrawerSymmetryApp;

impl Application for DrawerSymmetryApp {
    type State = DrawerSymmetryState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DrawerSymmetryState {
            side: DrawerSideMode::Left,
            open: true,
            dismissed: Vec::new(),
            clicked: Vec::new(),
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
                if node == DRAWER_SCRIM_KEY {
                    state.open = false;
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::Click { node, .. } => {
                state.clicked.push(node);
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            HOST_BTN_KEY,
            ButtonDesc::new(Rect::new(360.0, 40.0, 120.0, 32.0), "Host Button"),
        );
        if state.open {
            let build_body = |drawer: &mut ViewBuilder<'_>| {
                drawer.button(DRAWER_BTN_A, ButtonDesc::label("Action A"));
                drawer.button(DRAWER_BTN_B, ButtonDesc::label("Action B"));
            };
            match state.side {
                DrawerSideMode::Left => {
                    ui.drawer_left(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0, build_body);
                }
                DrawerSideMode::Right => {
                    ui.drawer_right(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0, build_body);
                }
            }
        }
    }
}

#[test]
fn drawer_left_and_right_share_standard_modal_contract_and_surface_chrome() {
    let left_cfg = StandardModal::drawer_left(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0)
        .default_action(DefaultActionPolicy::Confirm(DRAWER_BTN_A))
        .with_resizable(ResizableSpec::new(UiStateScope::Ephemeral));
    let right_cfg = StandardModal::drawer_right(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 300.0)
        .default_action(DefaultActionPolicy::Confirm(DRAWER_BTN_A))
        .with_resizable(ResizableSpec::new(UiStateScope::Ephemeral));

    assert_eq!(
        left_cfg.placement,
        ModalPlacement::DockedLeft { margin: 0.0 }
    );
    assert_eq!(
        right_cfg.placement,
        ModalPlacement::DockedRight { margin: 0.0 }
    );
    assert_eq!(
        left_cfg.resolved_content_padding(),
        OverlayPaddingPreset::Comfortable.to_edges()
    );
    assert_eq!(
        left_cfg.resolved_content_padding(),
        right_cfg.resolved_content_padding()
    );
    assert_eq!(left_cfg.resolved_escape_policy(), EscapePolicy::Dismiss);
    assert_eq!(
        left_cfg.resolved_escape_policy(),
        right_cfg.resolved_escape_policy()
    );
    assert_eq!(
        left_cfg.resolved_default_action(),
        DefaultActionPolicy::Confirm(DRAWER_BTN_A)
    );
    assert_eq!(
        left_cfg.resolved_default_action(),
        right_cfg.resolved_default_action()
    );
    assert_eq!(
        left_cfg.resize_behavior_mode(),
        ResizeBehaviorMode::SingleEdge
    );
    assert_eq!(
        right_cfg.resize_behavior_mode(),
        ResizeBehaviorMode::SingleEdge
    );
    assert_ne!(left_cfg.resolve_resize_edges_mask(), 0);
    assert_ne!(right_cfg.resolve_resize_edges_mask(), 0);
    assert_ne!(
        left_cfg.resolve_resize_edges_mask() & ResizeHandle::Right.bit(),
        0
    );
    assert_ne!(
        right_cfg.resolve_resize_edges_mask() & ResizeHandle::Left.bit(),
        0
    );

    for side in [DrawerSideMode::Left, DrawerSideMode::Right] {
        let mut rt = AppRuntime::new(DrawerSymmetryApp, Vec2::new(960.0, 640.0));
        rt.state_mut().side = side;
        rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);

        let acrylic_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
        assert!(
            !acrylic_backdrops.is_empty(),
            "drawer must use SurfaceRole::Panel acrylic backdrop in SurfaceStyle::Acrylic"
        );

        rt.context_mut().set_surface_style(SurfaceStyle::Solid);
        let _ = rt.frame(1.0 / 60.0);
        let solid_backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
        assert!(
            solid_backdrops.is_empty(),
            "drawer must remain zero-blur in SurfaceStyle::Solid"
        );

        assert_eq!(
            rt.focus().active_modal_scope(),
            Some(ScopeId::from_raw(DRAWER_SCRIM_KEY)),
            "drawer must install FocusTrapLevel::Modal"
        );
        let session = rt
            .overlays()
            .keyboard_session(DRAWER_SCRIM_KEY)
            .expect("drawer keyboard session");
        assert_eq!(session.escape_policy, EscapePolicy::Dismiss);

        let drawer_bounds = rt
            .overlays()
            .stack()
            .entries()
            .iter()
            .find(|e| e.node == DRAWER_SCRIM_KEY)
            .expect("drawer overlay entry")
            .bounds;
        let inside = Vec2::new(
            drawer_bounds.origin.x + drawer_bounds.width() * 0.5,
            drawer_bounds.max().y - 16.0,
        );
        let _ = rt.pointer_down(inside, PointerButton::Left);
        let _ = rt.pointer_up(inside, PointerButton::Left);
        assert!(
            !rt.state().clicked.contains(&DRAWER_SCRIM_KEY),
            "clicking inside drawer must not bubble to scrim"
        );

        let (_, consumed) =
            rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
        let _ = rt.frame(1.0 / 60.0);
        assert!(consumed, "Escape must be consumed by drawer");
        assert!(!rt.state().open, "Escape must dismiss drawer");
        assert_eq!(rt.state().dismissed, vec![DRAWER_SCRIM_KEY]);
    }
}

struct CommandPaletteHostState {
    palette: CommandPaletteState,
    dismissed: Vec<u64>,
}

struct CommandPaletteHostApp;

impl Application for CommandPaletteHostApp {
    type State = CommandPaletteHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let cmds = vec![
            Command::new(1, "Open File", "File"),
            Command::new(2, "Toggle Theme", "Appearance"),
        ];
        CommandPaletteHostState {
            palette: CommandPaletteState::new(cmds),
            dismissed: Vec::new(),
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
                if node == PALETTE_KEY {
                    state.palette.close();
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            HOST_BTN_KEY,
            ButtonDesc::new(Rect::new(20.0, 20.0, 120.0, 32.0), "Trigger"),
        );
        ui.command_palette(
            PALETTE_KEY,
            CommandPaletteDesc::new(Rect::ZERO),
            &state.palette,
        );
    }
}

#[test]
fn command_palette_host_manages_focus_trap_escape_shortcut_close_and_surface_chrome() {
    let mut rt = AppRuntime::new(CommandPaletteHostApp, Vec2::new(1024.0, 720.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);

    rt.focus_node(Some(HOST_BTN_KEY));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(HOST_BTN_KEY)));

    rt.state_mut().palette.open();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let expected_cp_focus = FocusId::new(command_palette_input_key(PALETTE_KEY));
    assert_eq!(
        rt.focus().focused(),
        Some(expected_cp_focus),
        "opening CommandPalette must focus its input/body node"
    );
    assert_eq!(
        rt.focus().active_modal_scope(),
        Some(ScopeId::from_raw(PALETTE_KEY)),
        "CommandPalette must install FocusTrapLevel::Modal"
    );
    assert!(
        !collect_backdrops(&rt.scene().backdrops, 1.0).is_empty(),
        "CommandPalette must emit backdrop via SurfaceChrome::overlay in Acrylic style"
    );

    rt.key(AppKey::Tab, true, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert_ne!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "Tab inside CommandPalette must stay trapped inside modal scope"
    );

    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    let _ = rt.frame(1.0 / 60.0);
    assert!(collect_backdrops(&rt.scene().backdrops, 1.0).is_empty());

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(1.0 / 60.0);
    assert!(consumed);
    assert!(!rt.state().palette.open);
    assert_eq!(rt.state().dismissed, vec![PALETTE_KEY]);
    assert_eq!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "Escape dismissing CommandPalette must restore focus to previous host control"
    );

    rt.state_mut().palette.open();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.focus().focused(), Some(expected_cp_focus));

    rt.state_mut().palette.close();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.overlays().stack().contains(PALETTE_KEY));
    assert_eq!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "programmatic/shortcut close of CommandPalette must restore focus"
    );
}

struct TourHostState {
    tour: TourState,
    dismissed: Vec<u64>,
}

struct TourHostApp;

impl Application for TourHostApp {
    type State = TourHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TourHostState {
            tour: TourState {
                active: false,
                step: 0,
            },
            dismissed: Vec::new(),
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
                if node == TOUR_KEY {
                    state.tour.active = false;
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let target = Rect::new(120.0, 100.0, 140.0, 36.0);
        ui.button(HOST_BTN_KEY, ButtonDesc::new(target, "Target Control"));
        let desc = TourDesc::new(Rect::ZERO, target, "Step 1: Try this button");
        let _ = ui.tour(TOUR_KEY, desc, &state.tour);
    }
}

#[test]
fn tour_host_integrates_overlay_manager_focus_escape_and_surface_style() {
    let mut rt = AppRuntime::new(TourHostApp, Vec2::new(960.0, 640.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);

    rt.focus_node(Some(HOST_BTN_KEY));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(HOST_BTN_KEY)));

    rt.state_mut().tour.active = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let expected_next_btn = FocusId::new(tour_next_node(tour_widget_key(TOUR_KEY)));
    assert!(rt.overlays().stack().contains(TOUR_KEY));
    assert_eq!(
        rt.focus().active_modal_scope(),
        Some(ScopeId::from_raw(TOUR_KEY))
    );
    assert_eq!(
        rt.focus().focused(),
        Some(expected_next_btn),
        "opening Tour must focus its Next action button"
    );
    assert!(
        !collect_backdrops(&rt.scene().backdrops, 1.0).is_empty(),
        "Tour bubble must emit backdrop via SurfaceChrome::overlay in Acrylic style"
    );

    for style in [SurfaceStyle::Solid, SurfaceStyle::Flat] {
        rt.context_mut().set_surface_style(style);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            collect_backdrops(&rt.scene().backdrops, 1.0).is_empty(),
            "Tour bubble must disable backdrop blur in {style:?}"
        );
    }

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(1.0 / 60.0);
    assert!(consumed);
    assert!(!rt.state().tour.active);
    assert_eq!(rt.state().dismissed, vec![TOUR_KEY]);
    assert_eq!(
        rt.focus().focused(),
        Some(FocusId::new(HOST_BTN_KEY)),
        "Escape dismissing Tour must restore focus to previous host button"
    );

    let docked_left = StandardModal::new(DRAWER_SCRIM_KEY, ModalSizePreset::Sm)
        .docked_left(12.0)
        .content_padding_preset(OverlayPaddingPreset::Compact);
    assert_eq!(
        docked_left.placement,
        ModalPlacement::DockedLeft { margin: 12.0 }
    );
    assert_eq!(docked_left.resolved_content_padding(), Edges::all(4.0));
}

const MANAGED_DRAWER_KEY: u64 = 0xD173_4090;
const MANAGED_DRAWER_CHILD_KEY: u64 = 0xD173_4091;

struct ManagedDrawerState {
    open: bool,
    side: unbound_widgets::DrawerSide,
}

struct ManagedDrawerApp;

impl Application for ManagedDrawerApp {
    type State = ManagedDrawerState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ManagedDrawerState {
            open: false,
            side: unbound_widgets::DrawerSide::Right,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.drawer(
            MANAGED_DRAWER_KEY,
            state.side,
            280.0,
            state.open,
            |drawer| {
                drawer.button(MANAGED_DRAWER_CHILD_KEY, ButtonDesc::label("Drawer Item"));
            },
        );
    }
}

#[test]
fn managed_drawer_auto_steps_and_respects_motion_policy_reduced_and_speed_scale() {
    let mut rt = AppRuntime::new(ManagedDrawerApp, Vec2::new(960.0, 640.0));
    rt.frame(0.0);
    assert_eq!(rt.drawer_openness(MANAGED_DRAWER_KEY), Some(0.0));
    assert!(!rt.has_active_animations());

    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.has_active_animations());

    let mid_dirty = rt.tick(1.0 / 60.0);
    let _ = rt.frame(0.0);
    assert!(mid_dirty.contains(DirtyFlags::LAYOUT | DirtyFlags::PAINT));
    let normal_openness = rt.drawer_openness(MANAGED_DRAWER_KEY).unwrap();
    assert!(normal_openness > 0.0 && normal_openness < 1.0);

    for _ in 0..80 {
        let _ = rt.tick(1.0 / 60.0);
        let _ = rt.frame(0.0);
    }
    assert!((rt.drawer_openness(MANAGED_DRAWER_KEY).unwrap() - 1.0).abs() < 1e-4);
    assert_eq!(rt.tick(1.0 / 60.0), DirtyFlags::NONE);
    assert!(!rt.has_active_animations());

    let mut fast_rt = AppRuntime::new(ManagedDrawerApp, Vec2::new(960.0, 640.0));
    fast_rt.set_motion_policy(unbound_anim::MotionPolicy::new(false, 2.0));
    fast_rt.frame(0.0);
    fast_rt.state_mut().open = true;
    fast_rt.invalidate();
    fast_rt.frame(0.0);
    let _ = fast_rt.tick(1.0 / 60.0);
    let _ = fast_rt.frame(0.0);
    let fast_openness = fast_rt.drawer_openness(MANAGED_DRAWER_KEY).unwrap();
    assert!(
        fast_openness > normal_openness,
        "2.0x speed_scale should open drawer faster: fast={fast_openness} vs normal={normal_openness}"
    );

    rt.set_motion_policy(unbound_anim::MotionPolicy::reduced());
    rt.state_mut().open = false;
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(rt.drawer_openness(MANAGED_DRAWER_KEY), Some(0.0));
    assert!(!rt.has_active_animations());
    assert_eq!(rt.tick(1.0 / 60.0), DirtyFlags::NONE);
}

const STEP1_TARGET_KEY: u64 = 0x9101;
const STEP2_TARGET_KEY: u64 = 0x9102;
const ANCHORED_TOUR_KEY: u64 = 0x9110;

struct AnchoredTourHostState {
    tour: TourState,
    registry: unbound_app::prelude::TargetAnchorRegistry,
    step1_rect: Rect,
    step2_rect: Rect,
    register_anchors: bool,
    step1_clicks: usize,
    step2_clicks: usize,
    dismissed: Vec<u64>,
}

impl AnchoredTourHostState {
    fn current_desc(&self) -> TourDesc {
        let viewport = Rect::new(0.0, 0.0, 960.0, 640.0);
        let (target_id, title) = if self.tour.step == 0 {
            ("tour.step1", "Step 1: Click primary target")
        } else {
            ("tour.step2", "Step 2: Click secondary target")
        };
        let mut desc = TourDesc::from_anchor(viewport, target_id, title);
        desc.step = self.tour.step + 1;
        desc.total_steps = 2;
        desc.with_resolved_target(&self.registry)
    }
}

struct AnchoredTourHostApp;

impl Application for AnchoredTourHostApp {
    type State = AnchoredTourHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AnchoredTourHostState {
            tour: TourState::default(),
            registry: unbound_app::prelude::TargetAnchorRegistry::new(),
            step1_rect: Rect::new(100.0, 120.0, 140.0, 36.0),
            step2_rect: Rect::new(420.0, 260.0, 160.0, 36.0),
            register_anchors: true,
            step1_clicks: 0,
            step2_clicks: 0,
            dismissed: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, pos, .. } => {
                if node == STEP1_TARGET_KEY {
                    state.step1_clicks += 1;
                } else if node == STEP2_TARGET_KEY {
                    state.step2_clicks += 1;
                }
                let desc = state.current_desc();
                let _ = unbound_app::handle_tour_click(
                    ANCHORED_TOUR_KEY,
                    node,
                    pos,
                    &desc,
                    &mut state.tour,
                );
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::OverlayDismissed { node } => {
                state.dismissed.push(node);
                if node == ANCHORED_TOUR_KEY {
                    state.tour.skip();
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let s1 = state.step1_rect;
        ui.add_with_layout(
            STEP1_TARGET_KEY,
            unbound_abi::RawNodeDesc::container().absolute().bounds(
                s1.origin.x,
                s1.origin.y,
                s1.width(),
                s1.height(),
            ),
            ButtonDesc::new(s1, "Step 1 Action"),
        );
        let s2 = state.step2_rect;
        ui.add_with_layout(
            STEP2_TARGET_KEY,
            unbound_abi::RawNodeDesc::container().absolute().bounds(
                s2.origin.x,
                s2.origin.y,
                s2.width(),
                s2.height(),
            ),
            ButtonDesc::new(s2, "Step 2 Action"),
        );
        let mut desc = state.current_desc();
        desc.target = Rect::ZERO;
        let _ = ui.tour_with_anchors(ANCHORED_TOUR_KEY, desc, &state.registry, &state.tour);
    }
}

impl AnchoredTourHostState {
    fn sync_anchors(&mut self) {
        self.registry.begin_frame();
        if self.register_anchors {
            let _ = self.registry.register("tour.step1", self.step1_rect);
            let _ = self.registry.register("tour.step2", self.step2_rect);
        }
    }
}

#[test]
fn anchored_tour_passthrough_advances_degrades_and_restores_focus() {
    let mut rt = AppRuntime::new(AnchoredTourHostApp, Vec2::new(960.0, 640.0));
    rt.state_mut().sync_anchors();
    let _ = rt.frame(1.0 / 60.0);

    rt.focus_node(Some(STEP1_TARGET_KEY));
    let _ = rt.frame(1.0 / 60.0);
    rt.state_mut().tour.start();
    rt.state_mut().sync_anchors();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.overlays().stack().contains(ANCHORED_TOUR_KEY));

    let moved_step1 = Rect::new(220.0, 180.0, 140.0, 36.0);
    rt.state_mut().step1_rect = moved_step1;
    rt.state_mut().sync_anchors();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    let step1_center = Vec2::new(
        moved_step1.origin.x + moved_step1.width() * 0.5,
        moved_step1.origin.y + moved_step1.height() * 0.5,
    );
    rt.pointer_move(step1_center);
    rt.pointer_down(step1_center, unbound_input::PointerButton::Left);
    rt.pointer_up(step1_center, unbound_input::PointerButton::Left);
    rt.state_mut().sync_anchors();
    let _ = rt.frame(1.0 / 60.0);

    assert_eq!(rt.state().step1_clicks, 1);
    assert!(rt.state().tour.active);
    assert_eq!(rt.state().tour.step, 1);

    let step2_rect = rt.state().step2_rect;
    let step2_center = Vec2::new(
        step2_rect.origin.x + step2_rect.width() * 0.5,
        step2_rect.origin.y + step2_rect.height() * 0.5,
    );
    rt.pointer_move(step2_center);
    rt.pointer_down(step2_center, unbound_input::PointerButton::Left);
    rt.pointer_up(step2_center, unbound_input::PointerButton::Left);
    rt.state_mut().sync_anchors();
    let _ = rt.frame(1.0 / 60.0);

    assert_eq!(rt.state().step2_clicks, 1);
    assert!(!rt.state().tour.active);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(STEP2_TARGET_KEY)));

    rt.state_mut().register_anchors = false;
    rt.state_mut().tour.start();
    rt.state_mut().sync_anchors();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.overlays().stack().contains(ANCHORED_TOUR_KEY));

    let skip_id = unbound_app::prelude::tour_skip_node(tour_widget_key(ANCHORED_TOUR_KEY));
    let desc = rt.state().current_desc();
    let mut state_clone = rt.state().tour.clone();
    let action = unbound_app::handle_tour_click(
        ANCHORED_TOUR_KEY,
        skip_id,
        Vec2::ZERO,
        &desc,
        &mut state_clone,
    );
    assert_eq!(action, Some(unbound_app::prelude::TourAction::Skip));
    assert!(!state_clone.active);

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    rt.state_mut().sync_anchors();
    let _ = rt.frame(1.0 / 60.0);
    assert!(consumed);
    assert!(!rt.state().tour.active);
    assert_eq!(rt.focus().focused(), Some(FocusId::new(STEP2_TARGET_KEY)));
}
