use accesskit::Role;
use unbound_gpu::data::PrimType;
use unbound_input::{KeyChord, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::scroll::{
    SCROLLBAR_EDGE_INSET, SCROLLBAR_HOLD, SCROLLBAR_IDLE_OPACITY, SCROLLBAR_THUMB_IDLE_WIDTH,
    SCROLLBAR_THUMB_WIDTH, SCROLLBAR_TRACK_CAPSULE_OPACITY, SCROLLBAR_WIDTH, ScrollBarVisibility,
    ScrollbarAxis, scrollbar_thumb_node, scrollbar_track_node,
};
use unbound_widgets::{
    ControlState, FluentIcon, IconSource, NAVIGATION_VIEW_BACK_BUTTON_ID,
    NAVIGATION_VIEW_COMPACT_PANE_LENGTH, NAVIGATION_VIEW_OPEN_PANE_LENGTH,
    NAVIGATION_VIEW_OVERFLOW_BUTTON_ID, NAVIGATION_VIEW_PANE_PADDING,
    NAVIGATION_VIEW_PANE_TOGGLE_ID, NAVIGATION_VIEW_SEARCH_BUTTON_ID, NAVIGATION_VIEW_SETTINGS_ID,
    NavigationViewBackButtonVisible, NavigationViewDesc, NavigationViewDisplayMode,
    NavigationViewEvent, NavigationViewItem, NavigationViewMenuItem, NavigationViewPaneDisplayMode,
    NavigationViewState, PointerPhase, TextCtx, UiWidget, WidgetInputEvent, emit_navigation_view,
};

fn sample_desc(rect: Rect, mode: NavigationViewPaneDisplayMode) -> NavigationViewDesc {
    let menu = vec![
        NavigationViewMenuItem::header("Workspace"),
        NavigationViewMenuItem::item(
            NavigationViewItem::new(1, "Home").with_icon(FluentIcon::Grid),
        ),
        NavigationViewMenuItem::item(
            NavigationViewItem::new(2, "Collections")
                .with_icon(FluentIcon::Layers)
                .selects_on_invoked(false)
                .with_children(vec![
                    NavigationViewMenuItem::item(
                        NavigationViewItem::new(21, "Notes").with_icon(FluentIcon::Code),
                    ),
                    NavigationViewMenuItem::item(
                        NavigationViewItem::new(22, "Mail")
                            .with_icon(FluentIcon::Bolt)
                            .with_info_badge("3"),
                    ),
                ]),
        ),
        NavigationViewMenuItem::separator(),
        NavigationViewMenuItem::item(
            NavigationViewItem::new(3, "Analytics").with_icon(FluentIcon::Chart),
        ),
    ];

    NavigationViewDesc::new(rect, menu)
        .pane_display_mode(mode)
        .footer_menu_items(vec![NavigationViewMenuItem::item(
            NavigationViewItem::new(90, "Account").with_icon(FluentIcon::Sliders),
        )])
        .selected_item(Some(1))
        .header("Home")
}

#[test]
fn constant_primitive_count_across_all_24_control_states() {
    let desc = sample_desc(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        NavigationViewPaneDisplayMode::Left,
    );
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let baseline = emit_navigation_view(7, &desc, ControlState::default(), &state, &mut ctx)
        .output
        .primitives
        .len();

    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    let control = ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    };
                    let out = emit_navigation_view(7, &desc, control, &state, &mut ctx);
                    assert_eq!(
                        out.output.primitives.len(),
                        baseline,
                        "primitive count drifted for state {control:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn auto_mode_switches_breakpoints_and_emits_display_mode_changed() {
    let desc = sample_desc(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        NavigationViewPaneDisplayMode::Auto,
    );
    let mut state = NavigationViewState::from_desc(&desc);
    assert_eq!(state.display_mode, NavigationViewDisplayMode::Expanded);
    assert!(state.is_pane_open);

    state.sync_viewport(&desc, 800.0);
    assert_eq!(state.display_mode, NavigationViewDisplayMode::Compact);
    assert!(!state.is_pane_open);
    assert!(
        state
            .drain_events()
            .contains(&NavigationViewEvent::DisplayModeChanged {
                display_mode: NavigationViewDisplayMode::Compact,
            })
    );

    state.sync_viewport(&desc, 500.0);
    assert_eq!(state.display_mode, NavigationViewDisplayMode::Minimal);
    assert!(!state.is_pane_open);
    assert!(
        state
            .drain_events()
            .contains(&NavigationViewEvent::DisplayModeChanged {
                display_mode: NavigationViewDisplayMode::Minimal,
            })
    );
}

#[test]
fn compact_and_minimal_overlays_emit_backdrop_and_light_dismiss() {
    let desc = sample_desc(
        Rect::new(0.0, 0.0, 800.0, 600.0),
        NavigationViewPaneDisplayMode::LeftCompact,
    )
    .is_pane_open(false)
    .is_back_enabled(true);
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    let closed = emit_navigation_view(11, &desc, ControlState::default(), &state, &mut ctx);
    assert!(closed.backdrop.is_none());
    assert_eq!(
        closed.layout.pane_rect.width(),
        NAVIGATION_VIEW_COMPACT_PANE_LENGTH
    );

    state.toggle_pane(&desc);
    assert!(state.is_pane_open);
    let open = emit_navigation_view(11, &desc, ControlState::default(), &state, &mut ctx);
    assert!(open.backdrop.is_some());
    assert!(open.layout.overlay_rect.is_some());
    assert_eq!(
        open.layout.overlay_rect.unwrap().width(),
        NAVIGATION_VIEW_OPEN_PANE_LENGTH
    );

    let dismissed = state.handle_pointer_down(&desc, &open.layout, Vec2::new(600.0, 300.0), 1_000);
    assert!(dismissed);
    assert!(!state.is_pane_open);
    assert!(
        state
            .drain_events()
            .contains(&NavigationViewEvent::PaneClosing)
    );

    state.set_pane_open(true, &desc);
    state.drain_events();
    assert!(state.request_back(&desc));
    assert!(!state.is_pane_open);
    let events = state.drain_events();
    assert!(events.contains(&NavigationViewEvent::PaneClosing));
    assert!(!events.contains(&NavigationViewEvent::BackRequested));

    assert!(state.request_back(&desc));
    assert!(
        state
            .drain_events()
            .contains(&NavigationViewEvent::BackRequested)
    );
}

#[test]
fn top_mode_overflows_on_narrow_viewport_and_opens_popup() {
    let desc = sample_desc(
        Rect::new(0.0, 0.0, 260.0, 400.0),
        NavigationViewPaneDisplayMode::Top,
    );
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);

    let layout = desc.compute_layout(&state);
    assert!(layout.is_top);
    assert!(layout.overflow_button_rect.is_some());

    assert!(state.invoke_item(&desc, NAVIGATION_VIEW_OVERFLOW_BUTTON_ID));
    assert!(state.overflow_menu_open);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let emitted = emit_navigation_view(12, &desc, ControlState::default(), &state, &mut ctx);
    assert!(emitted.layout.overflow_popup_rect.is_some());
    assert!(!emitted.layout.overflow_rows.is_empty());
    assert!(
        emitted
            .output
            .overlays
            .iter()
            .any(|o| o.surface_chrome.is_some() && o.backdrop.is_none()),
        "top overflow menu must emit SurfaceChrome::overlay without standalone BackdropRequest"
    );
}

#[test]
fn hierarchical_ancestor_selection_fallback_and_compact_flyout() {
    let desc = sample_desc(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        NavigationViewPaneDisplayMode::Left,
    );
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);

    assert!(state.invoke_item(&desc, 2));
    assert!(state.is_item_expanded(2));
    assert_eq!(state.selected_item_id, Some(1));
    assert!(
        state
            .drain_events()
            .contains(&NavigationViewEvent::Expanding { item_id: 2 })
    );

    assert!(state.invoke_item(&desc, 22));
    assert_eq!(state.selected_item_id, Some(22));
    assert_eq!(state.effective_selected_id(&desc), Some(22));

    assert!(state.invoke_item(&desc, 2));
    assert!(!state.is_item_expanded(2));
    assert_eq!(state.effective_selected_id(&desc), Some(2));

    assert!(state.invoke_item(&desc, 2));
    assert_eq!(state.effective_selected_id(&desc), Some(22));

    let compact = sample_desc(
        Rect::new(0.0, 0.0, 800.0, 600.0),
        NavigationViewPaneDisplayMode::LeftCompact,
    )
    .is_pane_open(false);
    let mut cstate = NavigationViewState::from_desc(&compact);
    cstate.set_animations_enabled(false, &compact);
    assert!(cstate.invoke_item(&compact, 2));
    assert_eq!(cstate.open_flyout_parent_id, Some(2));
    let clayout = compact.compute_layout(&cstate);
    assert!(clayout.flyout_rect.is_some());
    assert_eq!(clayout.flyout_rows.len(), 2);
}

#[test]
fn independent_scroll_search_expand_title_bar_sync_and_keyboard() {
    let desc = sample_desc(
        Rect::new(0.0, 0.0, 800.0, 600.0),
        NavigationViewPaneDisplayMode::LeftCompact,
    )
    .is_pane_open(false)
    .with_auto_suggest_box("Search pages")
    .is_back_button_visible(NavigationViewBackButtonVisible::Visible);
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);

    assert!(state.invoke_item(&desc, NAVIGATION_VIEW_SEARCH_BUTTON_ID));
    assert!(state.is_pane_open);
    assert!(state.search_focused);

    let top_desc = sample_desc(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        NavigationViewPaneDisplayMode::Top,
    );
    assert!(
        !state
            .title_bar_sync(&top_desc)
            .is_pane_toggle_button_visible
    );
    assert!(state.title_bar_sync(&desc).is_pane_toggle_button_visible);

    let left_desc = sample_desc(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        NavigationViewPaneDisplayMode::Left,
    );
    let mut kstate = NavigationViewState::from_desc(&left_desc);
    kstate.set_animations_enabled(false, &left_desc);
    let layout = left_desc.compute_layout(&kstate);
    assert!(kstate.handle_key_down(
        &left_desc,
        &layout,
        KeyChord::new(KeyName::Named("ArrowDown"))
    ));
    assert_eq!(kstate.focused_item_id, Some(2));

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let emitted = emit_navigation_view(99, &left_desc, ControlState::default(), &kstate, &mut ctx);
    assert_eq!(emitted.output.a11y.as_ref().unwrap().role, Role::Navigation);
    assert!(
        emitted
            .output
            .sub_a11y
            .iter()
            .any(|(_, n)| n.role == Role::TreeItem && n.label == "Collections")
    );
    assert!(
        emitted
            .output
            .sub_a11y
            .iter()
            .any(|(_, n)| n.role == Role::Tab && n.label == "Settings")
    );
    const { assert!(NAVIGATION_VIEW_SETTINGS_ID != NAVIGATION_VIEW_BACK_BUTTON_ID) };
    const { assert!(NAVIGATION_VIEW_PANE_TOGGLE_ID != NAVIGATION_VIEW_SETTINGS_ID) };
}

#[test]
fn spring_motion_ticks_and_snaps_deterministically() {
    let desc = sample_desc(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        NavigationViewPaneDisplayMode::Left,
    );
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(true, &desc);
    state.set_pane_open(false, &desc);
    assert!(state.tick(0.016, &desc));
    assert!(state.pane_width_spring.value < NAVIGATION_VIEW_OPEN_PANE_LENGTH);
    state.snap_animations(&desc);
    assert_eq!(
        state.pane_width_spring.value,
        NAVIGATION_VIEW_COMPACT_PANE_LENGTH
    );
}

#[test]
fn pane_collapse_and_expand_animation_keeps_icons_anchored_and_fades_text_monotonically() {
    let rect = Rect::new(20.0, 10.0, 1200.0, 720.0);
    let desc = sample_desc(rect, NavigationViewPaneDisplayMode::Left)
        .with_auto_suggest_box("Search")
        .pane_title("Menu");
    let expected_icon_x = rect.origin.x + NAVIGATION_VIEW_PANE_PADDING + 12.0;

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    let sample_frame = |state: &NavigationViewState, ctx: &mut TextCtx<'_>| {
        let emitted = emit_navigation_view(51, &desc, ControlState::default(), state, ctx);
        let pane_right = emitted.layout.pane_rect.max().x;
        let home_row = emitted
            .layout
            .rows
            .iter()
            .find(|r| r.item_id() == Some(1))
            .expect("Home row must exist");

        let grid_cmd = emitted
            .output
            .icons
            .iter()
            .find(|cmd| {
                cmd.source == IconSource::fluent(FluentIcon::Grid)
                    && cmd.rect.origin.y >= home_row.rect.origin.y
                    && cmd.rect.origin.y <= home_row.rect.max().y
            })
            .expect("Home FluentIcon::Grid command must be emitted");
        let primary_icon_x = grid_cmd.rect.origin.x;

        let search_icon_x = emitted.layout.search_rect.and_then(|sr| {
            emitted
                .output
                .icons
                .iter()
                .find(|cmd| {
                    cmd.source == IconSource::fluent(FluentIcon::Search)
                        && cmd.rect.origin.y >= sr.origin.y
                        && cmd.rect.origin.y <= sr.max().y
                })
                .map(|cmd| cmd.rect.origin.x)
        });

        let text_glyphs: Vec<(f32, f32)> = emitted
            .output
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.local_pos[0] >= expected_icon_x + 28.0
                    && p.local_pos[0] < pane_right + 1.0
                    && p.local_pos[1] >= home_row.rect.origin.y
                    && p.local_pos[1] <= home_row.rect.max().y
            })
            .map(|p| (p.opacity(), p.local_pos[0] + p.size[0]))
            .collect();

        (
            emitted.layout.pane_expand_progress,
            pane_right,
            primary_icon_x,
            search_icon_x,
            text_glyphs,
        )
    };

    let compact = NAVIGATION_VIEW_COMPACT_PANE_LENGTH;
    let open = NAVIGATION_VIEW_OPEN_PANE_LENGTH;

    let mut collapsing = NavigationViewState::from_desc(&desc);
    collapsing.set_animations_enabled(true, &desc);
    collapsing.set_pane_open(false, &desc);
    let (t0, _, icon_x_0, _, glyphs_0) = sample_frame(&collapsing, &mut ctx);
    assert!((t0 - 1.0).abs() < 1e-4);
    assert!((icon_x_0 - expected_icon_x).abs() < 1e-3);
    assert!(
        !glyphs_0.is_empty(),
        "frame 0 after collapse click must not hard-hide labels"
    );

    let mut collapse_opacities = Vec::new();
    for t in [0.75_f32, 0.5, 0.25] {
        collapsing.pane_width_spring.value = compact + (open - compact) * t;
        let (progress, pane_right, icon_x, search_x, glyphs) = sample_frame(&collapsing, &mut ctx);
        assert!((progress - t).abs() < 1e-4);
        assert!(
            (icon_x - expected_icon_x).abs() < 1e-3,
            "primary icon drifted horizontally at collapse t={t}: got {icon_x}, expected {expected_icon_x}"
        );
        let search_x = search_x.expect("search icon must remain anchored during transition");
        assert!(
            (search_x - expected_icon_x).abs() < 1e-3,
            "search icon drifted horizontally at collapse t={t}: got {search_x}, expected {expected_icon_x}"
        );
        assert!(
            !glyphs.is_empty(),
            "labels must still fade smoothly at t={t}"
        );
        for &(op, right_x) in &glyphs {
            assert!(
                (op - t).abs() < 0.02,
                "label opacity at t={t} expected ~{t}, got {op}"
            );
            assert!(
                right_x <= pane_right + 0.5,
                "label glyph right edge {right_x} overflowed pane right {pane_right} at t={t}"
            );
        }
        collapse_opacities.push(glyphs[0].0);
    }
    assert!(
        collapse_opacities[0] > collapse_opacities[1]
            && collapse_opacities[1] > collapse_opacities[2],
        "collapse text opacity must decrease monotonically: {collapse_opacities:?}"
    );

    collapsing.pane_width_spring.value = compact;
    let (t_end, _, icon_x_end, search_x_end, glyphs_end) = sample_frame(&collapsing, &mut ctx);
    assert!(t_end <= 0.01);
    assert!((icon_x_end - expected_icon_x).abs() < 1e-3);
    assert!((search_x_end.expect("compact search icon") - expected_icon_x).abs() < 1e-3);
    assert!(
        glyphs_end.is_empty(),
        "labels must not be drawn when t <= 0.01"
    );

    let mut expanding = NavigationViewState::from_desc(&desc);
    expanding.set_animations_enabled(false, &desc);
    expanding.set_pane_open(false, &desc);
    expanding.set_animations_enabled(true, &desc);
    expanding.set_pane_open(true, &desc);

    let mut expand_opacities = Vec::new();
    for t in [0.25_f32, 0.5, 0.75] {
        expanding.pane_width_spring.value = compact + (open - compact) * t;
        let (progress, pane_right, icon_x, search_x, glyphs) = sample_frame(&expanding, &mut ctx);
        assert!((progress - t).abs() < 1e-4);
        assert!(
            (icon_x - expected_icon_x).abs() < 1e-3,
            "primary icon drifted horizontally at expand t={t}: got {icon_x}, expected {expected_icon_x}"
        );
        let search_x = search_x.expect("search icon must remain anchored during expand");
        assert!(
            (search_x - expected_icon_x).abs() < 1e-3,
            "search icon drifted horizontally at expand t={t}: got {search_x}, expected {expected_icon_x}"
        );
        assert!(!glyphs.is_empty(), "labels must fade in at expand t={t}");
        for &(op, right_x) in &glyphs {
            assert!((op - t).abs() < 0.02);
            assert!(right_x <= pane_right + 0.5);
        }
        expand_opacities.push(glyphs[0].0);
    }
    assert!(
        expand_opacities[0] < expand_opacities[1] && expand_opacities[1] < expand_opacities[2],
        "expand text opacity must increase monotonically: {expand_opacities:?}"
    );
}

#[test]
fn left_pane_overflow_scrollbar_supports_auto_hide_hover_track_page_and_thumb_drag() {
    let rect = Rect::new(0.0, 0.0, 900.0, 260.0);
    let owner_node = 77_u64;
    let thumb_node = scrollbar_thumb_node(owner_node, ScrollbarAxis::Vertical);
    let track_node = scrollbar_track_node(owner_node, ScrollbarAxis::Vertical);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    let short_desc = sample_desc(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        NavigationViewPaneDisplayMode::Left,
    );
    let mut short_state = NavigationViewState::from_desc(&short_desc);
    short_state.set_animations_enabled(false, &short_desc);
    let short_out = emit_navigation_view(
        owner_node,
        &short_desc,
        ControlState::default(),
        &short_state,
        &mut ctx,
    );
    assert!(
        !short_out
            .output
            .sub_hits
            .iter()
            .any(|h| h.node == thumb_node || h.node == track_node),
        "non-overflowing Left pane must not emit scrollbar hits"
    );

    let many_items: Vec<NavigationViewMenuItem> = (1..=12_u64)
        .map(|i| {
            NavigationViewMenuItem::item(
                NavigationViewItem::new(i, format!("Section {i}")).with_icon(FluentIcon::Grid),
            )
        })
        .collect();
    let overflow_desc = NavigationViewDesc::new(rect, many_items)
        .pane_display_mode(NavigationViewPaneDisplayMode::Left)
        .open_pane_length(220.0)
        .selected_item(Some(1));
    let mut state = NavigationViewState::from_desc(&overflow_desc);
    state.set_animations_enabled(false, &overflow_desc);

    let idle = emit_navigation_view(
        owner_node,
        &overflow_desc,
        ControlState::default(),
        &state,
        &mut ctx,
    );
    assert!(
        idle.layout.menu_content_height > idle.layout.menu_viewport_rect.height(),
        "test fixture must overflow the menu viewport"
    );
    let thumb_hit = idle
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == thumb_node)
        .cloned()
        .expect("overflowing Left pane must emit vertical scrollbar thumb hit");
    let track_hit = idle
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == track_node)
        .cloned()
        .expect("overflowing Left pane must emit vertical scrollbar track hit");

    let idle_len = idle.output.primitives.len();
    let idle_track_prim = &idle.output.primitives[idle_len - 2];
    let idle_thumb_prim = &idle.output.primitives[idle_len - 1];
    assert_eq!(idle_track_prim.opacity(), 0.0);
    assert!((idle_thumb_prim.size[0] - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01);
    assert!((idle_thumb_prim.opacity() - SCROLLBAR_IDLE_OPACITY).abs() < 0.02);

    assert!(state.handle_pointer_move(
        &overflow_desc,
        &idle.layout,
        track_hit.bounds.center(),
        1_060
    ));
    assert!(state.scrollbar_hovered);
    let hovered = emit_navigation_view(
        owner_node,
        &overflow_desc,
        ControlState::default(),
        &state,
        &mut ctx,
    );
    assert_eq!(
        hovered.output.primitives.len(),
        idle_len,
        "hovering scrollbar must keep primitive count constant"
    );
    let hov_track_prim = &hovered.output.primitives[idle_len - 2];
    let hov_thumb_prim = &hovered.output.primitives[idle_len - 1];
    assert!((hov_track_prim.size[0] - SCROLLBAR_WIDTH).abs() < 0.01);
    assert!((hov_track_prim.opacity() - SCROLLBAR_TRACK_CAPSULE_OPACITY).abs() < 0.02);
    assert!((hov_thumb_prim.size[0] - SCROLLBAR_THUMB_WIDTH).abs() < 0.01);
    assert!(hov_thumb_prim.opacity() > 0.99);

    let below_thumb = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.max().y - 4.0);
    assert!(
        overflow_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: below_thumb,
                    click_count: 1,
                    shift: false,
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert!((state.scroll_offset - state.scroll_max).abs() < 0.5);

    let above_thumb = Vec2::new(track_hit.bounds.center().x, track_hit.bounds.origin.y + 2.0);
    assert!(
        overflow_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: above_thumb,
                    click_count: 1,
                    shift: false,
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert_eq!(state.scroll_offset, 0.0);

    assert!(
        overflow_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: thumb_hit.bounds.center(),
                    click_count: 1,
                    shift: false,
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert!(state.scrollbar_drag.is_some());
    assert!(
        overflow_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDrag {
                    pos: Vec2::new(
                        thumb_hit.bounds.center().x,
                        track_hit.bounds.max().y + 500.0
                    ),
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert!((state.scroll_offset - state.scroll_max).abs() < 0.5);
    assert!(
        overflow_desc
            .reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerUp {
                    button: unbound_input::PointerButton::Left,
                    pos: thumb_hit.bounds.center(),
                },
                &unbound_widgets::WidgetReduceCtx::default()
            )
            .is_consumed()
    );
    assert!(state.scrollbar_drag.is_none());

    let hidden_desc = overflow_desc
        .clone()
        .scrollbar_visibility(ScrollBarVisibility::Hidden);
    let hidden_out = emit_navigation_view(
        owner_node,
        &hidden_desc,
        ControlState::default(),
        &state,
        &mut ctx,
    );
    assert!(
        !hidden_out
            .output
            .sub_hits
            .iter()
            .any(|h| h.node == thumb_node || h.node == track_node)
    );

    let top_overflow = overflow_desc.pane_display_mode(NavigationViewPaneDisplayMode::Top);
    let mut top_state = NavigationViewState::from_desc(&top_overflow);
    top_state.set_animations_enabled(false, &top_overflow);
    let top_out = emit_navigation_view(
        owner_node,
        &top_overflow,
        ControlState::default(),
        &top_state,
        &mut ctx,
    );
    assert!(top_out.layout.overflow_button_rect.is_some());
    assert!(
        !top_out
            .output
            .sub_hits
            .iter()
            .any(|h| h.node == thumb_node || h.node == track_node)
    );
}

#[test]
fn left_pane_scrollbar_aligns_to_pane_outer_right_edge_and_hides_when_compact_idle() {
    let rect = Rect::new(0.0, 0.0, 900.0, 260.0);
    let owner_node = 88_u64;
    let thumb_node = scrollbar_thumb_node(owner_node, ScrollbarAxis::Vertical);
    let track_node = scrollbar_track_node(owner_node, ScrollbarAxis::Vertical);

    let many_items: Vec<NavigationViewMenuItem> = (1..=12_u64)
        .map(|i| {
            NavigationViewMenuItem::item(
                NavigationViewItem::new(i, format!("Item {i}")).with_icon(FluentIcon::Grid),
            )
        })
        .collect();
    let desc = NavigationViewDesc::new(rect, many_items)
        .pane_display_mode(NavigationViewPaneDisplayMode::Left)
        .open_pane_length(220.0)
        .selected_item(Some(1));

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);
    let expanded_out =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    let active_pane = expanded_out
        .layout
        .overlay_rect
        .unwrap_or(expanded_out.layout.pane_rect);
    let track_hit = expanded_out
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == track_node)
        .cloned()
        .expect("expanded overflowing Left pane must emit track hit");
    assert!(
        (track_hit.bounds.max().x - active_pane.max().x).abs() < 1e-3,
        "scrollbar track right edge {} must align to active_pane.max().x ({})",
        track_hit.bounds.max().x,
        active_pane.max().x
    );
    let exp_len = expanded_out.output.primitives.len();
    let idle_thumb_prim = &expanded_out.output.primitives[exp_len - 1];
    let expected_idle_x =
        track_hit.bounds.max().x - SCROLLBAR_EDGE_INSET - SCROLLBAR_THUMB_IDLE_WIDTH;
    assert!(
        (idle_thumb_prim.local_pos[0] - expected_idle_x).abs() < 1e-3,
        "idle 2px thumb x {} must hug outer right edge {expected_idle_x}",
        idle_thumb_prim.local_pos[0]
    );

    state.set_animations_enabled(true, &desc);
    state.pane_width_spring.value = 134.0;
    let mid_out =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    assert!(mid_out.layout.pane_expand_progress > 0.01);
    let mid_track = mid_out
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == track_node)
        .expect("mid-transition pane must still emit scrollbar track hit");
    assert!((mid_track.bounds.max().x - mid_out.layout.pane_rect.max().x).abs() < 1e-3);

    state.set_animations_enabled(false, &desc);
    state.set_pane_open(false, &desc);
    let compact_idle =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    assert!(compact_idle.layout.pane_expand_progress <= 0.01);
    assert!(
        compact_idle.layout.menu_content_height > compact_idle.layout.menu_viewport_rect.height(),
        "compact pane fixture must still overflow vertically"
    );
    assert!(
        !compact_idle
            .output
            .sub_hits
            .iter()
            .any(|h| h.node == thumb_node || h.node == track_node),
        "compact collapsed pane must hide scrollbar when idle and unhovered"
    );

    let pane_center = compact_idle.layout.pane_rect.center();
    assert!(state.handle_pointer_move(&desc, &compact_idle.layout, pane_center, 1_060));
    assert!(state.pane_hovered);
    let compact_pane_hov =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    let compact_track = compact_pane_hov
        .output
        .sub_hits
        .iter()
        .find(|h| h.node == track_node)
        .cloned()
        .expect("hovering compact pane must reveal scrollbar track hit");
    assert!(
        (compact_track.bounds.max().x - compact_pane_hov.layout.pane_rect.max().x).abs() < 1e-3
    );

    assert!(state.handle_pointer_move(
        &desc,
        &compact_pane_hov.layout,
        compact_track.bounds.center(),
        1_060
    ));
    assert!(state.scrollbar_hovered);
    let compact_bar_hov =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    let bar_hov_len = compact_bar_hov.output.primitives.len();
    assert!(
        (compact_bar_hov.output.primitives[bar_hov_len - 1].size[0] - SCROLLBAR_THUMB_WIDTH).abs()
            < 0.01
    );

    assert!(state.handle_pointer_move(
        &desc,
        &compact_bar_hov.layout,
        Vec2::new(600.0, 120.0),
        1_060
    ));
    assert!(!state.pane_hovered);
    assert!(!state.scrollbar_hovered);
    let compact_left =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    assert!(
        !compact_left
            .output
            .sub_hits
            .iter()
            .any(|h| h.node == thumb_node || h.node == track_node)
    );

    state.scroll_max = (compact_left.layout.menu_content_height
        - compact_left.layout.menu_viewport_rect.height())
    .max(0.0);
    assert!(state.scroll_by(48.0));
    let compact_scrolled =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    assert!(
        compact_scrolled
            .output
            .sub_hits
            .iter()
            .any(|h| h.node == track_node),
        "recent wheel scroll must reveal scrollbar in compact collapsed mode"
    );

    state.set_animations_enabled(true, &desc);
    let _ = state.tick(SCROLLBAR_HOLD + 0.1, &desc);
    let compact_expired =
        emit_navigation_view(owner_node, &desc, ControlState::default(), &state, &mut ctx);
    assert!(
        !compact_expired
            .output
            .sub_hits
            .iter()
            .any(|h| h.node == thumb_node || h.node == track_node),
        "compact scrollbar must hide again after recent scroll hold expires"
    );
}

#[test]
fn navigation_view_emits_landmark_roving_focus_tree_and_coexists_with_selected_accent_bar() {
    use unbound_input::{FocusId, RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode};
    use unbound_theme::Token;
    use unbound_widgets::{FocusVisualMargin, SceneCollector, navigation_view_row_node};

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let owner_node = 7000;
    let rect = Rect::new(0.0, 0.0, 900.0, 520.0);
    let desc = sample_desc(rect, NavigationViewPaneDisplayMode::Left);
    let mut state = NavigationViewState::from_desc(&desc);
    state.selected_item_id = Some(1);
    state.focused_item_id = Some(2);

    let kb_ctrl = ControlState {
        focused: true,
        focus_visible: true,
        ..ControlState::default()
    };
    let kb_out = emit_navigation_view(owner_node, &desc, kb_ctrl, &state, &mut ctx);
    let fv = kb_out
        .output
        .focus_visual
        .expect("keyboard-focused NavigationView must emit declarative FocusVisualSpec");
    assert_eq!(fv.margin, FocusVisualMargin::Standard);
    assert!(
        kb_out
            .output
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())),
        "selected Accent indicator bar must remain independent from keyboard focus visual"
    );

    let mut collector = SceneCollector::new(1);
    collector.push(owner_node, kb_out.output);
    let tree = collector.focus_tree();
    let scope = tree
        .scope(ScopeId::from_raw(owner_node))
        .expect("NavigationView must emit landmark FocusScope");
    assert!(
        scope.is_landmark,
        "NavigationView FocusScope must be a landmark"
    );
    assert_eq!(scope.navigation, TabNavigationMode::Once);
    assert_eq!(
        scope.roving,
        Some(RovingPolicy::linear(RovingOrientation::Vertical, true))
    );
    assert!(
        tree.node(FocusId::new(navigation_view_row_node(owner_node, 1)))
            .is_some(),
        "NavigationView must emit FocusNode for item 1"
    );
    assert!(
        tree.node(FocusId::new(navigation_view_row_node(owner_node, 2)))
            .is_some(),
        "NavigationView must emit FocusNode for item 2"
    );

    let ptr_ctrl = ControlState {
        focused: true,
        focus_visible: false,
        ..ControlState::default()
    };
    let ptr_out = emit_navigation_view(owner_node, &desc, ptr_ctrl, &state, &mut ctx);
    assert!(
        ptr_out.output.focus_visual.is_none(),
        "pointer-only focus on NavigationView must not emit keyboard focus visual"
    );
}

#[test]
fn reorder_defaults_persist_key_escape_hatches_and_zero_static_intrusion() {
    use unbound_widgets::navigation_view::{
        DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY, NavigationViewReorderPersistence,
    };

    let rect = Rect::new(0.0, 0.0, 1200.0, 720.0);
    let desc_default = sample_desc(rect, NavigationViewPaneDisplayMode::Left);

    assert!(desc_default.allow_reorder);
    assert_eq!(
        desc_default.reorder_persist_key().map(|k| k.as_str()),
        Some(DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY)
    );
    assert_eq!(
        desc_default
            .footer_reorder_persist_key()
            .map(|k| k.as_str().to_owned()),
        Some(format!(
            "{DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY}/footer"
        ))
    );

    let prefixed = desc_default.clone().with_reorder_persist_prefix("settings");
    assert_eq!(
        prefixed.reorder_persist_key().map(|k| k.as_str()),
        Some("settings/nav/main/layout")
    );
    let custom = desc_default.clone().with_reorder_persist_key("app/nav");
    assert_eq!(
        custom.reorder_persist_key().map(|k| k.as_str()),
        Some("app/nav")
    );
    let session_only = desc_default
        .clone()
        .with_reorder_persistence(NavigationViewReorderPersistence::Session);
    assert_eq!(session_only.reorder_persist_key(), None);
    let ephemeral = desc_default
        .clone()
        .with_reorder_persistence(NavigationViewReorderPersistence::Ephemeral);
    assert_eq!(ephemeral.reorder_persist_key(), None);

    let desc_disabled = desc_default.clone().with_allow_reorder(false);
    let mut state_on = NavigationViewState::from_desc(&desc_default);
    state_on.set_animations_enabled(false, &desc_default);
    let mut state_off = NavigationViewState::from_desc(&desc_disabled);
    state_off.set_animations_enabled(false, &desc_disabled);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let out_on = emit_navigation_view(
        10,
        &desc_default,
        ControlState::default(),
        &state_on,
        &mut ctx,
    );
    let out_off = emit_navigation_view(
        10,
        &desc_disabled,
        ControlState::default(),
        &state_off,
        &mut ctx,
    );
    assert_eq!(
        out_on.output.primitives.len(),
        out_off.output.primitives.len(),
        "default allow_reorder=true must add zero extra static primitives"
    );
}

#[test]
fn reorder_click_vs_4dp_drag_arbitration_and_esc_abort() {
    use unbound_widgets::reorder::DragPhase;

    let menu = vec![
        NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home").with_id("home")),
        NavigationViewMenuItem::item(NavigationViewItem::new(2, "Files").with_id("files")),
        NavigationViewMenuItem::item(NavigationViewItem::new(3, "Logs").with_id("logs")),
    ];
    let desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1200.0, 720.0), menu)
        .pane_display_mode(NavigationViewPaneDisplayMode::Left)
        .selected_item(Some(1));
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);
    let _ = state.drain_events();
    let layout = desc.compute_layout(&state);

    let row1 = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(1))
        .expect("row1")
        .rect;
    let row2 = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(2))
        .expect("row2")
        .rect;
    let row3 = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(3))
        .expect("row3")
        .rect;

    assert!(state.handle_pointer_down(&desc, &layout, row2.center(), 1_000));
    assert_eq!(state.drag_session.phase(), DragPhase::Pending);
    assert!(
        state.drain_events().is_empty(),
        "pointer_down with allow_reorder=true must defer activation"
    );
    let tiny_move = Vec2::new(row2.center().x + 2.0, row2.center().y + 1.5);
    assert!(!state.handle_pointer_drag(&desc, &layout, tiny_move, 1_060));
    assert_eq!(state.drag_session.phase(), DragPhase::Pending);
    assert!(state.handle_pointer_up_with_desc(&desc, &layout, tiny_move, 1_200));
    assert_eq!(state.selected_item_id, Some(2));
    let click_events = state.drain_events();
    assert!(
        click_events
            .iter()
            .any(|ev| matches!(ev, NavigationViewEvent::ItemInvoked { item_id: 2, .. }))
    );
    assert!(!state.is_reorder_dirty());
    assert_eq!(state.reorder_revision(), 0);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let idle_prims = emit_navigation_view(20, &desc, ControlState::default(), &state, &mut ctx)
        .output
        .primitives
        .len();

    assert!(state.handle_pointer_down(&desc, &layout, row1.center(), 1_000));
    let drop_after_row3 = Vec2::new(row3.center().x, row3.max().y - 2.0);
    assert!(state.handle_pointer_drag(&desc, &layout, drop_after_row3, 1_060));
    assert_eq!(state.drag_session.phase(), DragPhase::Dragging);
    assert_eq!(
        state.selected_item_id,
        Some(2),
        "entering drag Preview must not trigger premature page switch"
    );
    let preview_prims = emit_navigation_view(20, &desc, ControlState::default(), &state, &mut ctx)
        .output
        .primitives
        .len();
    assert!(
        preview_prims > idle_prims,
        "drag Preview must emit insertion line and ghost preview primitives"
    );

    assert!(state.handle_key_down(&desc, &layout, KeyChord::named("Escape")));
    assert_eq!(state.drag_session.phase(), DragPhase::Idle);
    assert!(!state.is_reorder_dirty());
    assert_eq!(state.reorder_revision(), 0);

    assert!(state.handle_pointer_down(&desc, &layout, row1.center(), 1_000));
    assert!(state.handle_pointer_drag(&desc, &layout, drop_after_row3, 1_060));
    assert!(state.handle_pointer_up_with_desc(&desc, &layout, drop_after_row3, 1_200));
    assert!(state.is_reorder_dirty());
    assert_eq!(state.reorder_revision(), 1);
    let next_layout = desc.compute_layout(&state);
    let order: Vec<u64> = next_layout
        .rows
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::Item { .. }
            )
        })
        .filter_map(|r| r.item_id())
        .collect();
    assert_eq!(order, vec![2, 3, 1]);
}

#[test]
fn reorder_multimode_boundaries_left_compact_top_footer_and_locked_settings() {
    use unbound_widgets::reorder::DragPhase;

    let make_desc = |mode: NavigationViewPaneDisplayMode| {
        NavigationViewDesc::new(
            Rect::new(0.0, 0.0, 1200.0, 720.0),
            vec![
                NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home").with_id("home")),
                NavigationViewMenuItem::item(NavigationViewItem::new(2, "Files").with_id("files")),
                NavigationViewMenuItem::item(NavigationViewItem::new(3, "Logs").with_id("logs")),
            ],
        )
        .pane_display_mode(mode)
        .footer_menu_items(vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(90, "Account").with_id("acct")),
            NavigationViewMenuItem::item(NavigationViewItem::new(91, "Help").with_id("help")),
        ])
        .is_settings_visible(true)
        .selected_item(Some(1))
    };

    let desc_left = make_desc(NavigationViewPaneDisplayMode::Left);
    let mut state = NavigationViewState::from_desc(&desc_left);
    state.set_animations_enabled(false, &desc_left);
    let layout = desc_left.compute_layout(&state);

    let settings_rect = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(NAVIGATION_VIEW_SETTINGS_ID))
        .expect("settings row")
        .rect;
    assert!(state.handle_pointer_down(&desc_left, &layout, settings_rect.center(), 1_000));
    assert_eq!(
        state.drag_session.phase(),
        DragPhase::Idle,
        "built-in Settings item must be locked and never enter drag"
    );
    assert_eq!(state.selected_item_id, Some(NAVIGATION_VIEW_SETTINGS_ID));

    let f90 = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(90))
        .expect("f90")
        .rect;
    let f91 = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(91))
        .expect("f91")
        .rect;
    assert!(state.handle_pointer_down(&desc_left, &layout, f90.center(), 1_000));
    let f91_bottom = Vec2::new(f91.center().x, f91.max().y - 2.0);
    assert!(state.handle_pointer_drag(&desc_left, &layout, f91_bottom, 1_060));
    assert!(state.handle_pointer_up_with_desc(&desc_left, &layout, f91_bottom, 1_200));
    let after_footer = desc_left.compute_layout(&state);
    let footer_ids: Vec<u64> = after_footer
        .rows
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::FooterItem { .. }
            )
        })
        .filter_map(|r| r.item_id())
        .collect();
    assert_eq!(footer_ids, vec![91, 90]);

    let _ = state.take_reorder_dirty();
    let rev_before = state.reorder_revision();
    let r1 = after_footer
        .rows
        .iter()
        .find(|r| r.item_id() == Some(1))
        .expect("r1")
        .rect;
    assert!(state.handle_pointer_down(&desc_left, &after_footer, r1.center(), 1_000));
    let _ = state.handle_pointer_drag(&desc_left, &after_footer, f91.center(), 1_060);
    assert!(state.handle_pointer_up_with_desc(&desc_left, &after_footer, f91.center(), 1_200));
    assert!(!state.is_reorder_dirty());
    assert_eq!(state.reorder_revision(), rev_before);

    let group_id = state
        .create_user_group(&desc_left, Some("Favorites"), None)
        .expect("group id");
    let _ = state.commit_inline_rename(&desc_left);
    let layout_grp = desc_left.compute_layout(&state);
    let grp_rect = layout_grp
        .rows
        .iter()
        .find(|r| r.reorder_key.as_deref() == Some(group_id.as_str()))
        .expect("user group row")
        .rect;
    let r2 = layout_grp
        .rows
        .iter()
        .find(|r| r.item_id() == Some(2))
        .expect("r2")
        .rect;
    assert!(state.handle_pointer_down(&desc_left, &layout_grp, r2.center(), 1_000));
    assert!(state.handle_pointer_drag(&desc_left, &layout_grp, grp_rect.center(), 1_060));
    assert!(state.handle_pointer_up_with_desc(&desc_left, &layout_grp, grp_rect.center(), 1_200));
    let overlay = state.export_reorder_overlay(&desc_left).expect("overlay");
    let has_child = overlay.nodes.iter().any(|n| {
        matches!(
            n,
            unbound_widgets::reorder::ReorderNode::UserGroup { id, children, .. }
            if id == &group_id && children.iter().any(|c| matches!(c, unbound_widgets::reorder::ReorderNode::ItemRef(cid) if cid == "files"))
        )
    });
    assert!(
        has_child,
        "dropping onto middle 50% of user group must place item inside group"
    );

    let desc_top = make_desc(NavigationViewPaneDisplayMode::Top);
    let mut state_top = NavigationViewState::from_desc(&desc_top);
    state_top.set_animations_enabled(false, &desc_top);
    let layout_top = desc_top.compute_layout(&state_top);
    let t1 = layout_top
        .rows
        .iter()
        .find(|r| r.item_id() == Some(1))
        .expect("t1")
        .rect;
    let t3 = layout_top
        .rows
        .iter()
        .find(|r| r.item_id() == Some(3))
        .expect("t3")
        .rect;
    assert!(state_top.handle_pointer_down(&desc_top, &layout_top, t1.center(), 1_000));
    let t3_right = Vec2::new(t3.max().x - 2.0, t3.center().y);
    assert!(state_top.handle_pointer_drag(&desc_top, &layout_top, t3_right, 1_060));
    assert!(state_top.handle_pointer_up_with_desc(&desc_top, &layout_top, t3_right, 1_200));
    let top_after = desc_top.compute_layout(&state_top);
    let top_order: Vec<u64> = top_after
        .rows
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::Item { .. }
            )
        })
        .filter_map(|r| r.item_id())
        .collect();
    assert_eq!(top_order, vec![2, 3, 1]);

    let desc_compact = make_desc(NavigationViewPaneDisplayMode::LeftCompact);
    let mut state_compact = NavigationViewState::from_desc(&desc_compact);
    state_compact.set_animations_enabled(false, &desc_compact);
    let layout_compact = desc_compact.compute_layout(&state_compact);
    let c1 = layout_compact
        .rows
        .iter()
        .find(|r| r.item_id() == Some(1))
        .expect("c1")
        .rect;
    let c3 = layout_compact
        .rows
        .iter()
        .find(|r| r.item_id() == Some(3))
        .expect("c3")
        .rect;
    assert!(state_compact.handle_pointer_down(&desc_compact, &layout_compact, c1.center(), 1_000));
    let c3_bottom = Vec2::new(c3.center().x, c3.max().y - 2.0);
    assert!(state_compact.handle_pointer_drag(&desc_compact, &layout_compact, c3_bottom, 1_060));
    assert!(state_compact.handle_pointer_up_with_desc(
        &desc_compact,
        &layout_compact,
        c3_bottom,
        1_200
    ));
    let compact_after = desc_compact.compute_layout(&state_compact);
    let compact_order: Vec<u64> = compact_after
        .rows
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::Item { .. }
            )
        })
        .filter_map(|r| r.item_id())
        .collect();
    assert_eq!(compact_order, vec![2, 3, 1]);
}

#[test]
fn reorder_context_menu_inline_rename_ungroup_separator_and_reset() {
    use unbound_widgets::reorder::{ReorderMenuAction, ReorderMenuLabels};
    use unbound_widgets::text_input::TextInputEvent;

    let custom_labels = ReorderMenuLabels {
        move_into_new_group: "Move into Custom Group".to_owned(),
        ..ReorderMenuLabels::default()
    };
    let desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home").with_id("home")),
            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Files").with_id("files")),
        ],
    )
    .pane_display_mode(NavigationViewPaneDisplayMode::Left)
    .with_reorder_menu_labels(custom_labels);
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);
    let layout = desc.compute_layout(&state);

    let r1 = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(1))
        .expect("r1")
        .rect;
    assert!(state.handle_context_menu(&desc, &layout, r1.center()));
    let menu = state.context_menu.as_ref().expect("context menu open");
    assert!(
        menu.entries
            .iter()
            .any(|e| e.action == ReorderMenuAction::MoveIntoNewGroup
                && e.label == "Move into Custom Group")
    );

    assert!(state.execute_reorder_menu_action(
        &desc,
        ReorderMenuAction::MoveIntoNewGroup,
        Some("home")
    ));
    assert!(state.context_menu.is_none());
    let rename_group_id = state
        .inline_rename
        .as_ref()
        .expect("inline rename must start after creating group")
        .group_id
        .clone();
    let _ = state.reduce_inline_rename_text(TextInputEvent::Insert("Pinned".to_owned()));
    assert!(state.handle_key_down(&desc, &layout, KeyChord::named("Enter")));
    assert!(state.inline_rename.is_none());
    assert!(state.is_reorder_dirty());

    let sep_id = state
        .insert_user_separator_adjacent(&desc, "files", false)
        .expect("adjacent separator id");
    let layout_with_sep = desc.compute_layout(&state);
    assert!(
        layout_with_sep
            .rows
            .iter()
            .any(|r| r.is_user_separator && r.reorder_key.as_deref() == Some(sep_id.as_str()))
    );
    assert!(state.delete_user_separator(&desc, &sep_id));

    let group2 = state
        .create_user_group(&desc, Some("Temp"), None)
        .expect("group2");
    let _ = state.commit_inline_rename(&desc);
    assert!(state.ungroup_user_group(&desc, &group2));
    assert!(state.ungroup_user_group(&desc, &rename_group_id));
    let layout_after_ungroup = desc.compute_layout(&state);
    let ids: Vec<u64> = layout_after_ungroup
        .rows
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::Item { .. }
            )
        })
        .filter_map(|r| r.item_id())
        .collect();
    assert_eq!(ids, vec![1, 2]);

    let _ = state.take_reorder_dirty();
    assert!(state.reset_reorder_to_default(&desc));
    assert!(state.is_reorder_dirty());
    assert!(state.export_reorder_overlay(&desc).is_none());
}

#[test]
fn reorder_keyboard_commands_focus_context_and_reconciliation() {
    use unbound_input::commands::builtin_contexts;
    use unbound_input::{CommandId, FocusId, builtin_commands};
    use unbound_widgets::navigation_view::navigation_view_row_node;

    let owner = 500;
    let desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 1200.0, 720.0),
        vec![
            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home").with_id("home")),
            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Files").with_id("files")),
            NavigationViewMenuItem::item(NavigationViewItem::new(3, "Logs").with_id("logs")),
        ],
    )
    .pane_display_mode(NavigationViewPaneDisplayMode::Left)
    .is_settings_visible(true)
    .selected_item(Some(1));
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let out = emit_navigation_view(owner, &desc, ControlState::default(), &state, &mut ctx);
    let mut collector = unbound_widgets::SceneCollector::new(1);
    collector.push(owner, out.output);
    let tree = collector.focus_tree();
    let node1 = tree
        .node(FocusId::new(navigation_view_row_node(owner, 1)))
        .expect("node 1");
    assert_eq!(
        node1.shortcut_context,
        Some(builtin_contexts::REORDERABLE_ITEM)
    );
    let settings_node = tree
        .node(FocusId::new(navigation_view_row_node(
            owner,
            NAVIGATION_VIEW_SETTINGS_ID,
        )))
        .expect("settings node");
    assert_eq!(settings_node.shortcut_context, Some(builtin_contexts::LIST));

    state.focused_item_id = Some(1);
    let layout = desc.compute_layout(&state);
    assert!(state.handle_reorder_command(
        &desc,
        &layout,
        &CommandId::new(builtin_commands::REORDER_MOVE_DOWN)
    ));
    assert_eq!(state.focused_item_id, Some(1));
    assert!(state.is_reorder_dirty());
    let l1 = desc.compute_layout(&state);
    assert_eq!(
        l1.rows
            .iter()
            .filter(|r| matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::Item { .. }
            ))
            .filter_map(|r| r.item_id())
            .collect::<Vec<_>>(),
        vec![2, 1, 3]
    );

    assert!(state.handle_reorder_command(
        &desc,
        &l1,
        &CommandId::new(builtin_commands::REORDER_MOVE_BOTTOM)
    ));
    assert_eq!(state.focused_item_id, Some(1));
    let l2 = desc.compute_layout(&state);
    assert_eq!(
        l2.rows
            .iter()
            .filter(|r| matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::Item { .. }
            ))
            .filter_map(|r| r.item_id())
            .collect::<Vec<_>>(),
        vec![2, 3, 1]
    );

    assert!(state.handle_reorder_command(
        &desc,
        &l2,
        &CommandId::new(builtin_commands::REORDER_MOVE_TOP)
    ));
    assert_eq!(state.focused_item_id, Some(1));
    let l3 = desc.compute_layout(&state);
    assert_eq!(
        l3.rows
            .iter()
            .filter(|r| matches!(
                r.kind,
                unbound_widgets::navigation_view::NavigationViewRowKind::Item { .. }
            ))
            .filter_map(|r| r.item_id())
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
}

#[test]
fn reorder_edge_auto_scroll_and_lossless_hydrate_export() {
    use unbound_widgets::reorder::{ReorderLayoutOverlay, ReorderNode, UserGroupKind};

    let items: Vec<_> = (1..=30)
        .map(|i| {
            NavigationViewMenuItem::item(
                NavigationViewItem::new(i, format!("Item {i}")).with_id(format!("item-{i}")),
            )
        })
        .collect();
    let desc = NavigationViewDesc::new(Rect::new(0.0, 0.0, 1000.0, 360.0), items)
        .pane_display_mode(NavigationViewPaneDisplayMode::Left);
    let mut state = NavigationViewState::from_desc(&desc);
    state.set_animations_enabled(false, &desc);
    let layout = desc.compute_layout(&state);
    assert!(layout.menu_content_height > layout.menu_viewport_rect.size.y + 100.0);

    let r1 = layout
        .rows
        .iter()
        .find(|r| r.item_id() == Some(1))
        .expect("r1")
        .rect;
    assert!(state.handle_pointer_down(&desc, &layout, r1.center(), 1_000));
    let bottom_hotspot = Vec2::new(
        layout.menu_viewport_rect.center().x,
        layout.menu_viewport_rect.max().y - 6.0,
    );
    assert!(state.handle_pointer_drag(&desc, &layout, bottom_hotspot, 1_060));
    assert!(state.tick(0.2, &desc));
    assert!(
        state.scroll_offset > 0.0,
        "dragging in bottom 24dp edge hotspot must advance scroll_offset"
    );
    let _ = state.handle_key_down(&desc, &layout, KeyChord::named("Escape"));

    let mut raw = ReorderLayoutOverlay::new();
    raw.nodes
        .push(ReorderNode::ItemRef("uninstalled-plugin".to_owned()));
    raw.nodes.push(ReorderNode::UserGroup {
        id: "g1".to_owned(),
        title: "Level 1".to_owned(),
        kind: UserGroupKind::Collapsible,
        collapsed: false,
        children: vec![ReorderNode::UserGroup {
            id: "g2".to_owned(),
            title: "Level 2".to_owned(),
            kind: UserGroupKind::Collapsible,
            collapsed: false,
            children: vec![ReorderNode::UserGroup {
                id: "g3".to_owned(),
                title: "Illegal Level 3".to_owned(),
                kind: UserGroupKind::Collapsible,
                collapsed: false,
                children: vec![ReorderNode::ItemRef("item-5".to_owned())],
            }],
        }],
    });

    state.hydrate_reorder_overlay(&desc, &raw);
    assert!(!state.is_reorder_dirty());
    assert_eq!(state.reorder_revision(), 0);
    let exported = state
        .export_reorder_overlay(&desc)
        .expect("exported overlay");
    assert!(
        exported
            .nodes
            .iter()
            .any(|n| matches!(n, ReorderNode::ItemRef(id) if id == "uninstalled-plugin")),
        "orphan item ref from uninstalled plugin must be preserved losslessly"
    );
}
