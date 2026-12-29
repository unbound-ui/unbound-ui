use unbound_app::{
    AppEvent, AppRuntime, Application, COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT,
    COMPACT_TOOLBAR_BUTTON_SIZE, COMPACT_TOOLBAR_DIVIDER_HEIGHT, COMPACT_TOOLBAR_HEIGHT,
    CompactToolbarButtonDesc, EventOutcome, FloatingSurfaceDesc, FlyoutDesc, FlyoutSizing,
    OverlayElevationTier,
};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_theme::{AcrylicPreset, SurfaceOverride, SurfaceStyle, ThemeKind, Token};
use unbound_widgets::address_bar::{AddressBarDesc, AddressBarState, emit_address_bar};
use unbound_widgets::alert_dialog::{AlertDialogDesc, emit_alert_dialog};
use unbound_widgets::combobox::{ComboItem, ComboboxDesc, ComboboxState, emit_combobox_popup};
use unbound_widgets::context_menu::ContextMenuService;
use unbound_widgets::hover_card::{HoverCardDesc, emit_hover_card};
use unbound_widgets::input_dropdown::{
    InputDropdownDesc, InputDropdownItem, InputDropdownState, emit_input_dropdown,
};
use unbound_widgets::menu::{MenuDesc, MenuItem, MenuState, emit_menu};
use unbound_widgets::modal::{ModalDesc, emit_modal};
use unbound_widgets::overlay::{
    AnchoredFlyoutFrame, AnchoredFlyoutStyle, OverlayPaddingPreset, Placement,
};
use unbound_widgets::popover::{PopoverDesc, emit_popover};
use unbound_widgets::scale_osd::{ScaleOsdDesc, emit_scale_osd};
use unbound_widgets::{ButtonDesc, ButtonVariant, ControlState, SceneCollector, SurfaceContext};

const ANCHOR_KEY: u64 = 2001;
const POPOVER_KEY: u64 = 2002;
const POPOVER_BODY_KEY: u64 = 2003;
const LOCKED_POPOVER_KEY: u64 = 2004;
const LOCKED_POPOVER_BODY_KEY: u64 = 2005;

struct OverlaySurfaceApp {
    show_locked_popover: bool,
}

impl Application for OverlaySurfaceApp {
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

    fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
        let anchor_rect = Rect::new(32.0, 32.0, 96.0, 32.0);
        view.button(ANCHOR_KEY, ButtonDesc::new(anchor_rect, "Anchor"));
        view.flyout_simple(
            POPOVER_KEY,
            FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                .with_sizing(FlyoutSizing::fixed(200.0, 110.0))
                .with_motion(unbound_widgets::OverlayMotionKind::None),
            |pop| {
                pop.spacer(POPOVER_BODY_KEY);
            },
        );
        if self.show_locked_popover {
            view.flyout_simple(
                LOCKED_POPOVER_KEY,
                FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                    .with_sizing(FlyoutSizing::fixed(180.0, 90.0))
                    .with_motion(unbound_widgets::OverlayMotionKind::None)
                    .with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid)),
                |pop| {
                    pop.spacer(LOCKED_POPOVER_BODY_KEY);
                },
            );
        }
    }
}

fn node_primitives(
    rt: &AppRuntime<OverlaySurfaceApp>,
    key: u64,
) -> Vec<unbound_gpu::data::GpuPrimitiveInstance> {
    let expected_w = if key == LOCKED_POPOVER_KEY {
        180.0
    } else {
        200.0
    };
    rt.scene()
        .primitives
        .iter()
        .copied()
        .filter(|p| (p.size[0] - expected_w).abs() < 0.5)
        .collect()
}

fn collect_overlay_with_context(
    kind: &str,
    ctx: SurfaceContext,
    override_opt: Option<SurfaceOverride>,
) -> SceneCollector {
    let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let anchor = Rect::new(80.0, 80.0, 120.0, 32.0);
    let mut collector = SceneCollector::new(0);
    collector.set_surface_context(ctx);

    match kind {
        "menu" => {
            let mut desc = MenuDesc::context_menu(
                Rect::new(40.0, 40.0, 200.0, 80.0),
                vec![MenuItem::action("Open")],
            );
            desc.surface_override = override_opt;
            let (out, _) = emit_menu(301, 1, &desc, &MenuState::new(), ControlState::default());
            collector.push(301, out);
        }
        "context_menu" => {
            let mut svc = ContextMenuService::new();
            svc.set_surface_override(override_opt);
            svc.open(
                Vec2::new(60.0, 60.0),
                1,
                None,
                vec![MenuItem::action("Rename")],
            );
            let desc = svc
                .current_desc(180.0, 320.0, vp)
                .expect("open context menu desc");
            let (out, _) = emit_menu(302, 1, &desc, &MenuState::new(), ControlState::default());
            collector.push(302, out);
        }
        "popover" => {
            let mut desc = PopoverDesc::new(anchor, vp, Vec2::new(200.0, 120.0));
            desc.surface_override = override_opt;
            let pop = emit_popover(303, 1, &desc, ControlState::default());
            collector.push(303, pop.output);
        }
        "combobox" => {
            let mut desc = ComboboxDesc::new(anchor, vec![ComboItem::new("a", "Alpha")]);
            desc.surface_override = override_opt;
            let state = ComboboxState::new(&desc);
            let out = emit_combobox_popup(
                &desc,
                &state,
                Rect::new(80.0, 116.0, 180.0, 120.0),
                None,
                &mut [],
            );
            collector.push(304, out);
        }
        "input_dropdown" => {
            let mut desc = InputDropdownDesc::new(anchor, vp)
                .with_items(vec![InputDropdownItem::new("1", "Recent")]);
            desc.surface_override = override_opt;
            let mut state = InputDropdownState {
                open: true,
                ..InputDropdownState::default()
            };
            let out = emit_input_dropdown(305, &desc, &mut state);
            collector.push(305, out);
        }
        "hover_card" => {
            let mut desc = HoverCardDesc::new(anchor, vp, Vec2::new(220.0, 100.0));
            desc.surface_override = override_opt;
            let (out, _) = emit_hover_card(306, 1, &desc, &[], ControlState::default());
            collector.push(306, out);
        }
        "address_bar" => {
            let mut desc = AddressBarDesc::new(
                Rect::new(40.0, 24.0, 420.0, 32.0),
                vec!["Home".to_owned(), "Projects".to_owned()],
            )
            .with_history_paths(vec![
                "/Home/Projects".to_owned(),
                "/Home/Archive".to_owned(),
            ]);
            desc.viewport = Some(vp);
            desc.surface_override = override_opt;
            let mut state = AddressBarState::new();
            assert!(state.open_history_dropdown(&desc));
            let out = emit_address_bar(307, &desc, &state, ControlState::default(), &[]);
            collector.push(307, out);
        }
        "scale_osd" => {
            let mut desc = ScaleOsdDesc::new(vp, 1.5);
            desc.visible = true;
            desc.opacity = 1.0;
            desc.surface_override = override_opt;
            let out = emit_scale_osd(308, &desc, ControlState::default(), &[]);
            collector.push(308, out);
        }
        "alert_dialog" => {
            let mut desc =
                AlertDialogDesc::new(Rect::new(400.0, 220.0, 380.0, 180.0), "Delete item");
            desc.surface_override = override_opt;
            let out = emit_alert_dialog(309, vp, &desc, &[], ControlState::default());
            collector.push(309, out.output);
        }
        "modal" => {
            let mut desc = ModalDesc::new(Rect::new(360.0, 180.0, 440.0, 260.0));
            desc.surface_override = override_opt;
            let out = emit_modal(
                310,
                vp,
                &desc,
                unbound_input::ScopeId::from_raw(310),
                ControlState::default(),
            );
            collector.push(310, out.output);
        }
        "anchored_flyout" => {
            let mut style =
                AnchoredFlyoutStyle::default().with_elevation(OverlayElevationTier::Flyout);
            style.surface_override = override_opt;
            let frame = AnchoredFlyoutFrame::place(
                anchor,
                Vec2::new(240.0, 140.0),
                vp,
                Placement::BottomStart,
                style,
            );
            let mut wrap = unbound_widgets::WidgetOutput::default();
            wrap.overlays.push(frame.build_popover_surface(311));
            collector.push(311, wrap);
        }
        other => panic!("unknown overlay kind: {other}"),
    }

    collector
}

const ALL_OVERLAY_KINDS: [&str; 11] = [
    "menu",
    "context_menu",
    "popover",
    "combobox",
    "input_dropdown",
    "hover_card",
    "address_bar",
    "scale_osd",
    "alert_dialog",
    "modal",
    "anchored_flyout",
];

#[test]
fn runtime_popover_follows_four_surface_styles_and_degrades_gracefully() {
    let mut rt = AppRuntime::new(
        OverlaySurfaceApp {
            show_locked_popover: false,
        },
        Vec2::new(800.0, 600.0),
    );

    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.frame(0.016);
    assert_eq!(rt.scene().backdrops.len(), 1);
    assert_eq!(rt.scene().backdrops[0].preset, AcrylicPreset::Transient);
    let acrylic_prims = node_primitives(&rt, POPOVER_KEY);
    assert!(acrylic_prims.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw()) && p.opacity() < 0.5
    }));
    assert!(acrylic_prims.iter().any(|p| p.shadow_blur > 0));

    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    let solid_prims = node_primitives(&rt, POPOVER_KEY);
    assert!(solid_prims.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
            && (p.opacity() - 1.0).abs() < 0.01
    }));
    assert!(solid_prims.iter().any(|p| p.shadow_blur > 0));

    rt.context_mut()
        .set_surface_style(SurfaceStyle::Translucent);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    let translucent_prims = node_primitives(&rt, POPOVER_KEY);
    assert!(translucent_prims.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
            && p.opacity() > 0.70
            && p.opacity() < 0.95
    }));

    rt.context_mut().set_surface_style(SurfaceStyle::Flat);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    let flat_prims = node_primitives(&rt, POPOVER_KEY);
    assert!(flat_prims.iter().all(|p| p.shadow_blur == 0));
    assert!(
        flat_prims
            .iter()
            .any(|p| p.border_token_or_tex == u32::from(Token::CARD_BORDER.raw()))
    );

    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.context_mut().set_transparency_enabled(false);
    rt.frame(0.016);
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    assert!(rt.scene().backdrops.is_empty());
    assert!(node_primitives(&rt, POPOVER_KEY).iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
            && (p.opacity() - 1.0).abs() < 0.01
    }));

    rt.context_mut().set_transparency_enabled(true);
    rt.frame(0.016);
    assert_eq!(rt.scene().backdrops.len(), 1);

    rt.set_theme(ThemeKind::HighContrast);
    rt.frame(0.016);
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    assert!(rt.scene().backdrops.is_empty());
}

#[test]
fn runtime_popover_surface_override_isolates_from_global_style() {
    let mut rt = AppRuntime::new(
        OverlaySurfaceApp {
            show_locked_popover: true,
        },
        Vec2::new(800.0, 600.0),
    );

    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.frame(0.016);
    assert_eq!(rt.scene().backdrops.len(), 1);
    assert!(node_primitives(&rt, LOCKED_POPOVER_KEY).iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
            && (p.opacity() - 1.0).abs() < 0.01
    }));

    rt.context_mut().set_surface_style(SurfaceStyle::Flat);
    rt.frame(0.016);
    let locked_flat = node_primitives(&rt, LOCKED_POPOVER_KEY);
    assert!(locked_flat.iter().any(|p| p.shadow_blur > 0));
    assert!(
        locked_flat
            .iter()
            .any(|p| p.border_token_or_tex == u32::from(Token::FLYOUT_STROKE.raw()))
    );
}

#[test]
fn runtime_surface_context_drives_all_eleven_overlay_primitives() {
    let mut rt = AppRuntime::new(
        OverlaySurfaceApp {
            show_locked_popover: false,
        },
        Vec2::new(1280.0, 720.0),
    );

    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.context_mut().set_transparency_enabled(true);
    let acrylic_ctx = rt.context().surface_context();
    for kind in ALL_OVERLAY_KINDS {
        let c = collect_overlay_with_context(kind, acrylic_ctx, None);
        if matches!(kind, "modal" | "alert_dialog") {
            assert!(
                c.backdrops.is_empty(),
                "{kind}: Dialog role must emit 0 BackdropRequests under Acrylic"
            );
            assert!(c.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                    && (p.opacity() - 1.0).abs() < 0.02
            }));
        } else {
            assert_eq!(
                c.backdrops.len(),
                1,
                "{kind}: Acrylic must emit 1 BackdropRequest"
            );
            assert_eq!(c.backdrops[0].preset, AcrylicPreset::Transient);
        }
    }

    for style in [
        SurfaceStyle::Solid,
        SurfaceStyle::Translucent,
        SurfaceStyle::Flat,
    ] {
        rt.context_mut().set_surface_style(style);
        let ctx = rt.context().surface_context();
        for kind in ALL_OVERLAY_KINDS {
            let c = collect_overlay_with_context(kind, ctx, None);
            assert!(
                c.backdrops.is_empty(),
                "{kind}: {style:?} must emit 0 BackdropRequests"
            );
            if style == SurfaceStyle::Flat {
                assert!(
                    c.primitives.iter().all(|p| p.shadow_blur == 0),
                    "{kind}: Flat must suppress shadow primitives"
                );
            }
        }
    }

    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.context_mut().set_transparency_enabled(false);
    let no_trans_ctx = rt.context().surface_context();
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    for kind in ALL_OVERLAY_KINDS {
        let c = collect_overlay_with_context(kind, no_trans_ctx, None);
        assert!(
            c.backdrops.is_empty(),
            "{kind}: transparency off must drop blur"
        );
    }

    rt.context_mut().set_transparency_enabled(true);
    rt.set_theme(ThemeKind::HighContrast);
    let hc_ctx = rt.context().surface_context();
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    for kind in ALL_OVERLAY_KINDS {
        let c = collect_overlay_with_context(kind, hc_ctx, None);
        assert!(
            c.backdrops.is_empty(),
            "{kind}: HighContrast must drop blur"
        );
    }

    for kind in ALL_OVERLAY_KINDS {
        let c = collect_overlay_with_context(
            kind,
            acrylic_ctx,
            Some(SurfaceOverride::Style(SurfaceStyle::Translucent)),
        );
        assert!(c.backdrops.is_empty());
        if matches!(kind, "modal" | "alert_dialog") {
            assert!(c.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                    && (p.opacity() - 1.0).abs() < 0.02
            }));
        } else {
            assert!(c.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                    && p.opacity() > 0.5
                    && p.opacity() < 1.0
            }));
        }

        let c_hc = collect_overlay_with_context(
            kind,
            hc_ctx,
            Some(SurfaceOverride::Style(SurfaceStyle::Acrylic)),
        );
        assert!(c_hc.backdrops.is_empty());
        assert!(c_hc.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                && (p.opacity() - 1.0).abs() < 0.02
        }));
    }
}

#[test]
fn compact_toolbar_floating_surface_preset_emits_36dp_island_with_ghost_buttons_divider_and_accent_bar()
 {
    const TOOLBAR_KEY: u64 = 0x2003_0001;
    const BTN_ACTIVE_KEY: u64 = 0x2003_0002;
    const DIVIDER_KEY: u64 = 0x2003_0003;
    const BTN_IDLE_KEY: u64 = 0x2003_0004;

    struct CompactToolbarApp;
    impl Application for CompactToolbarApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
            let desc = FloatingSurfaceDesc::compact_toolbar(Vec2::new(40.0, 40.0));
            assert_eq!(desc.padding, OverlayPaddingPreset::Compact);
            assert_eq!(desc.radius(), 8.0);
            assert_eq!(desc.elevation(), OverlayElevationTier::Island);
            assert_eq!(desc.elevation_shadow(), 20.0);

            let _ = view.floating_surface(TOOLBAR_KEY, desc, |bar| {
                bar.compact_toolbar_button(
                    BTN_ACTIVE_KEY,
                    CompactToolbarButtonDesc::new(FluentIcon::Edit, "Edit").active(true),
                );
                bar.compact_toolbar_divider(DIVIDER_KEY);
                bar.compact_toolbar_button(
                    BTN_IDLE_KEY,
                    CompactToolbarButtonDesc::new(FluentIcon::Delete, "Delete"),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(CompactToolbarApp, Vec2::new(800.0, 600.0));
    rt.frame(0.016);

    let bar_span = rt
        .scene()
        .node_spans
        .get(&TOOLBAR_KEY)
        .copied()
        .expect("compact toolbar must emit surface span");
    let bar_prims = &rt.scene().primitives[bar_span.0 as usize..bar_span.1 as usize];
    let bg = bar_prims
        .iter()
        .find(|p| (p.size[1] - COMPACT_TOOLBAR_HEIGHT).abs() < 0.5)
        .expect("compact toolbar background must be 36dp tall");
    assert!((bg.radii()[0] - 8.0).abs() < 0.1);
    assert!((bg.shadow_blur() - 20.0).abs() < 0.1);

    let active_span = rt
        .scene()
        .node_spans
        .get(&BTN_ACTIVE_KEY)
        .copied()
        .expect("active compact toolbar button span");
    let active_prims = &rt.scene().primitives[active_span.0 as usize..active_span.1 as usize];
    assert!(
        active_prims.iter().any(|p| {
            (p.size[0] - COMPACT_TOOLBAR_BUTTON_SIZE).abs() < 0.5
                && (p.size[1] - COMPACT_TOOLBAR_BUTTON_SIZE).abs() < 0.5
                && p.fill_token_or_uv == u32::from(Token::TAB_ACTIVE_FILL_ADAPTIVE.raw())
        }),
        "active compact toolbar button must use TabActiveStyle::AdaptiveMonochrome fill token"
    );
    assert!(
        !active_prims.iter().any(|p| {
            (p.size[1] - COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT).abs() < 0.1
                && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                && p.opacity() > 0.01
        }),
        "active compact toolbar button must not draw hardcoded 2px bottom Token::PRIMARY bar"
    );

    let div_rect = rt
        .widget_rect(DIVIDER_KEY)
        .expect("compact toolbar divider layout rect");
    assert!((div_rect.width() - 1.0).abs() < 0.1);
    assert!((div_rect.height() - COMPACT_TOOLBAR_DIVIDER_HEIGHT).abs() < 0.5);
    assert!(
        rt.scene().primitives.iter().any(|p| {
            (p.local_pos[0] - div_rect.origin.x).abs() < 0.5
                && (p.local_pos[1] - div_rect.origin.y).abs() < 0.5
                && (p.size[0] - 1.0).abs() < 0.1
                && (p.size[1] - COMPACT_TOOLBAR_DIVIDER_HEIGHT).abs() < 0.5
                && p.fill_token_or_uv == u32::from(Token::DIVIDER.raw())
        }),
        "expected 1x{COMPACT_TOOLBAR_DIVIDER_HEIGHT} Token::DIVIDER primitive at {div_rect:?}"
    );

    let idle_span = rt
        .scene()
        .node_spans
        .get(&BTN_IDLE_KEY)
        .copied()
        .expect("idle compact toolbar button span");
    let idle_prims = &rt.scene().primitives[idle_span.0 as usize..idle_span.1 as usize];
    assert!(
        idle_prims.iter().any(|p| {
            (p.size[0] - COMPACT_TOOLBAR_BUTTON_SIZE).abs() < 0.5
                && (p.size[1] - COMPACT_TOOLBAR_BUTTON_SIZE).abs() < 0.5
                && p.fill_token_or_uv == u32::from(Token::NONE.raw())
        }),
        "idle compact toolbar button must use Token::NONE ghost background"
    );
    assert!(
        idle_prims
            .iter()
            .filter(|p| (p.size[1] - COMPACT_TOOLBAR_ACTIVE_INDICATOR_HEIGHT).abs() < 0.1)
            .all(|p| p.opacity() < 0.01),
        "idle compact toolbar button must hide bottom Accent indicator"
    );
}

#[test]
fn floating_surface_and_compact_toolbar_button_consume_app_context_resolved_theme() {
    use std::sync::Arc;
    use unbound_theme::{
        AccessibilityContext, CornerContext, FloatingSpacingPreset, FloatingTintPreset,
        TabActiveStyle, ThemeFile, ThemeMeta, ThemeResolveContext, ThemeSet, resolve_theme_file,
    };

    const BAR_KEY: u64 = 0x2002_9901;
    const BTN_KEY: u64 = 0x2002_9902;

    struct ResolvedFloatingApp;
    impl Application for ResolvedFloatingApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
            let desc = FloatingSurfaceDesc::compact_toolbar(Vec2::new(40.0, 40.0));
            let _ = view.floating_surface(BAR_KEY, desc, |bar| {
                bar.compact_toolbar_button(
                    BTN_KEY,
                    CompactToolbarButtonDesc::new(FluentIcon::Edit, "Edit").active(true),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(ResolvedFloatingApp, Vec2::new(800.0, 600.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.context_mut().set_transparency_enabled(true);

    let mut file = ThemeFile::new(ThemeMeta::default());
    file.intents.tint_preset = Some(FloatingTintPreset::Obsidian);
    file.intents.spacing_preset = Some(FloatingSpacingPreset::Compact);
    file.intents.tab_active_style = Some(TabActiveStyle::TranslucentAccentBorder);
    let (mut resolved, _) = resolve_theme_file(
        &file,
        &ThemeSet::default_set(),
        ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        ),
    );
    resolved.surface.blur_radius = 19.0;
    resolved.surface.border_width = 2.0;
    let expected_radius = resolved.metrics.bar_outer_radius;
    rt.context_mut().set_resolved_theme(Arc::new(resolved));

    rt.frame(0.016);

    assert_eq!(rt.scene().backdrops.len(), 1);
    assert!((rt.scene().backdrops[0].blur - 19.0).abs() < 0.05);

    let bar_span = rt
        .scene()
        .node_spans
        .get(&BAR_KEY)
        .copied()
        .expect("floating surface span");
    let bar_prims = &rt.scene().primitives[bar_span.0 as usize..bar_span.1 as usize];
    let bg = bar_prims
        .iter()
        .find(|p| p.fill_token_or_uv == u32::from(Token::FLOATING_GLASS_TINT.raw()))
        .expect("floating surface must resolve to FLOATING_GLASS_TINT");
    assert!((bg.radii()[0] - expected_radius).abs() < 0.1);
    assert!((bg.border_width() - 2.0).abs() < 0.05);

    let btn_span = rt
        .scene()
        .node_spans
        .get(&BTN_KEY)
        .copied()
        .expect("compact toolbar button span");
    let btn_prims = &rt.scene().primitives[btn_span.0 as usize..btn_span.1 as usize];
    assert!(btn_prims.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::TAB_ACTIVE_FILL_ACCENT_SOFT.raw())
            && p.border_token_or_tex == u32::from(Token::TAB_ACTIVE_BORDER_ACCENT_SOFT.raw())
    }));
}

#[test]
fn flyout_header_close_button_uses_transparent_ghost_background_without_solid_patch() {
    const FLYOUT_KEY: u64 = 0x2003_0101;
    const CLOSE_BTN_KEY: u64 = 0x2003_0102;
    const BODY_TEXT_KEY: u64 = 0x2003_0103;

    struct FlyoutCloseApp;
    impl Application for FlyoutCloseApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
            view.flyout(
                FLYOUT_KEY,
                FlyoutDesc::floating(Vec2::new(60.0, 60.0), 260.0)
                    .with_motion(unbound_widgets::OverlayMotionKind::None),
                |slots| {
                    slots.header_with_close("Properties", CLOSE_BTN_KEY);
                    slots.body(|body| {
                        body.text_primary(BODY_TEXT_KEY, "Content", 13.0, 400);
                    });
                },
            );
        }
    }

    let mut rt = AppRuntime::new(FlyoutCloseApp, Vec2::new(800.0, 600.0));
    rt.frame(0.016);

    let close_span = rt
        .scene()
        .node_spans
        .get(&CLOSE_BTN_KEY)
        .copied()
        .expect("flyout close button must emit primitive span");
    let close_prims = &rt.scene().primitives[close_span.0 as usize..close_span.1 as usize];
    assert!(
        close_prims
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::NONE.raw())),
        "flyout close button idle background must be Token::NONE"
    );
    assert!(
        close_prims
            .iter()
            .all(|p| p.fill_token_or_uv != u32::from(Token::OVERLAY_BG.raw())),
        "flyout close button must not emit Token::OVERLAY_BG solid patch"
    );
}

#[test]
fn overlay_free_subtree_demotes_extra_primary_cta_to_secondary_in_flyout_and_floating_surface() {
    const OUTSIDE_PRIMARY_1: u64 = 0x2003_0201;
    const OUTSIDE_PRIMARY_2: u64 = 0x2003_0202;
    const FLYOUT_KEY: u64 = 0x2003_0210;
    const FLYOUT_PRIMARY_1: u64 = 0x2003_0211;
    const FLYOUT_PRIMARY_2: u64 = 0x2003_0212;
    const ISLAND_KEY: u64 = 0x2003_0220;
    const ISLAND_PRIMARY_1: u64 = 0x2003_0221;
    const ISLAND_PRIMARY_2: u64 = 0x2003_0222;

    struct PrimaryCtaScopeApp;
    impl Application for PrimaryCtaScopeApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
            view.button(
                OUTSIDE_PRIMARY_1,
                ButtonDesc::label("Flow Primary 1").variant(ButtonVariant::Primary),
            );
            view.button(
                OUTSIDE_PRIMARY_2,
                ButtonDesc::label("Flow Primary 2").variant(ButtonVariant::Primary),
            );

            view.flyout_simple(
                FLYOUT_KEY,
                FlyoutDesc::floating(Vec2::new(40.0, 120.0), 260.0)
                    .with_motion(unbound_widgets::OverlayMotionKind::None),
                |pop| {
                    pop.button(
                        FLYOUT_PRIMARY_1,
                        ButtonDesc::label("Apply").variant(ButtonVariant::Primary),
                    );
                    pop.button(
                        FLYOUT_PRIMARY_2,
                        ButtonDesc::label("Apply All").variant(ButtonVariant::Primary),
                    );
                },
            );

            let _ = view.floating_surface(
                ISLAND_KEY,
                FloatingSurfaceDesc::row(Vec2::new(360.0, 120.0))
                    .with_motion(unbound_widgets::OverlayMotionKind::None),
                |island| {
                    island.button(
                        ISLAND_PRIMARY_1,
                        ButtonDesc::label("Run").variant(ButtonVariant::Primary),
                    );
                    island.button(
                        ISLAND_PRIMARY_2,
                        ButtonDesc::label("Run All").variant(ButtonVariant::Primary),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(PrimaryCtaScopeApp, Vec2::new(960.0, 640.0));
    rt.frame(0.016);

    let has_fill = |key: u64, token: Token| -> bool {
        let span = rt
            .scene()
            .node_spans
            .get(&key)
            .copied()
            .unwrap_or_else(|| panic!("missing span for key {key:#x}"));
        rt.scene().primitives[span.0 as usize..span.1 as usize]
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(token.raw()))
    };

    assert!(has_fill(OUTSIDE_PRIMARY_1, Token::PRIMARY));
    assert!(has_fill(OUTSIDE_PRIMARY_2, Token::PRIMARY));

    assert!(has_fill(FLYOUT_PRIMARY_1, Token::PRIMARY));
    assert!(!has_fill(FLYOUT_PRIMARY_2, Token::PRIMARY));
    assert!(has_fill(FLYOUT_PRIMARY_2, Token::CONTROL_FILL));

    assert!(has_fill(ISLAND_PRIMARY_1, Token::PRIMARY));
    assert!(!has_fill(ISLAND_PRIMARY_2, Token::PRIMARY));
    assert!(has_fill(ISLAND_PRIMARY_2, Token::CONTROL_FILL));
}

#[test]
fn flyout_and_floating_surface_lock_8dp_radius_and_derive_five_tier_elevation_shadows() {
    let default_flyout = FlyoutDesc::floating(Vec2::new(20.0, 20.0), 220.0);
    assert_eq!(default_flyout.radius(), 8.0);
    assert_eq!(default_flyout.elevation(), OverlayElevationTier::Flyout);
    assert_eq!(default_flyout.elevation_shadow(), 24.0);

    for (tier, expected_shadow) in [
        (OverlayElevationTier::Tooltip, 8.0),
        (OverlayElevationTier::Menu, 18.0),
        (OverlayElevationTier::Island, 20.0),
        (OverlayElevationTier::Flyout, 24.0),
        (OverlayElevationTier::Modal, 40.0),
    ] {
        let d = FlyoutDesc::floating(Vec2::new(20.0, 20.0), 220.0).with_elevation(tier);
        assert_eq!(d.radius(), 8.0);
        assert_eq!(d.elevation(), tier);
        assert_eq!(d.elevation_shadow(), expected_shadow);
    }

    let island_row = FloatingSurfaceDesc::row(Vec2::new(10.0, 10.0));
    let island_col = FloatingSurfaceDesc::column(Vec2::new(10.0, 10.0));
    let island_bar = FloatingSurfaceDesc::compact_toolbar(Vec2::new(10.0, 10.0));
    for d in [island_row, island_col, island_bar] {
        assert_eq!(d.radius(), 8.0);
        assert_eq!(d.elevation(), OverlayElevationTier::Island);
        assert_eq!(d.elevation_shadow(), 20.0);
    }
}

#[test]
fn floating_surface_pill_preset_locks_half_height_radius_and_renders_overlay_chrome() {
    struct PillApp;
    impl Application for PillApp {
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
        fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
            let desc = FloatingSurfaceDesc::pill(Vec2::new(24.0, 24.0), 32.0);
            assert_eq!(desc.radius(), 16.0);
            let _ = view.floating_surface(0x9001, desc, |bar| {
                bar.text_wrapped(0x9002, "Status", 12.0, 500);
            });
        }
    }

    let mut rt = AppRuntime::new(PillApp, Vec2::new(640.0, 480.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let node = rt
        .world()
        .find_key(0x9001)
        .expect("pill FloatingSurface must mount");
    let desc = &rt.world().get(node).expect("node").desc;
    assert_eq!(desc.radius, [16.0; 4]);
    let expected_packed = unbound_math::f16::pack_radii([16.0; 4]);
    let has_pill_primitive = rt
        .scene()
        .primitives
        .iter()
        .any(|p| p.corner_radii == expected_packed);
    assert!(
        has_pill_primitive,
        "SurfaceChrome::overlay must render with pill radius 16.0"
    );
}

#[test]
fn flyout_window_overlay_applies_opacity_to_container_chrome_and_children() {
    struct FadedFlyoutApp;
    impl Application for FadedFlyoutApp {
        type State = f32;
        fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {
            0.45
        }
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut unbound_app::AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }
        fn view(&mut self, state: &Self::State, view: &mut unbound_app::ViewBuilder) {
            let desc = FlyoutDesc::floating(Vec2::new(40.0, 40.0), 220.0)
                .with_kind(unbound_widgets::OverlayKind::WindowOverlay)
                .with_opacity(*state);
            view.flyout_simple(0x9101, desc, |body| {
                body.text_wrapped(0x9102, "Overlay", 13.0, 500);
            });
        }
    }

    let mut rt = AppRuntime::new(FadedFlyoutApp, Vec2::new(640.0, 480.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let node = rt
        .world()
        .find_key(0x9101)
        .expect("faded WindowOverlay flyout must mount");
    let node_opacity = rt.world().get(node).expect("node").desc.opacity;
    assert!(
        (node_opacity - 0.45).abs() < 0.02,
        "flyout container opacity ({node_opacity}) must track desc.opacity (0.45)"
    );
    let has_faded_surface = rt
        .scene()
        .primitives
        .iter()
        .any(|p| (p.opacity() - 0.45).abs() < 0.05);
    assert!(
        has_faded_surface,
        "SurfaceChrome::overlay and child primitives must reflect opacity 0.45"
    );
}
