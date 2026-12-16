//! Integration tests for adaptive Fluent 2 notice geometry, multi-action wrapping,
//! single-primary-CTA restraint, button glyph isolation, and independent sub-control states.

use unbound_gpu::data::{GpuPrimitiveInstance, PrimType};
use unbound_input::PointerButton;
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_text::{GlyphCache, GlyphQuad, TextEngine};
use unbound_theme::Token;
use unbound_widgets::{
    ControlState, NOTICE_COMPACT_PILL_MAX_WIDTH, NOTICE_COMPACT_PILL_MIN_WIDTH, NOTICE_RADIUS,
    NOTICE_STANDARD_CARD_WIDTH, NOTICE_SYSTEM_BANNER_DEFAULT_WIDTH, NOTICE_SYSTEM_BANNER_MAX_WIDTH,
    NOTICE_SYSTEM_BANNER_MIN_WIDTH, NoticeAction, NoticeActionEmphasis, NoticeControlStates,
    NoticeCustomSlot, NoticeEntry, NoticeGlyphSet, NoticeHitTarget, NoticeRenderOptions,
    NoticeStackLayout, NoticeVariant, PointerPhase, Severity, TOAST_COLLAPSED_MAX_HEIGHT,
    TOAST_EXPANDED_MAX_HEIGHT, TextCtx, ToastControlStates, ToastEntry, UiWidget, WidgetInputEvent,
    WidgetReduceCtx, emit_notice, is_notice_expandable, layout_notice_card,
    measure_notice_height_with, measure_notice_width, notice_max_height,
    render_toast_with_button_glyphs,
};

fn make_text_ctx() -> (TextEngine, GlyphCache) {
    (TextEngine::new(), GlyphCache::new())
}

fn hovered_state() -> ControlState {
    ControlState {
        phase: PointerPhase::Hovered,
        ..ControlState::default()
    }
}

fn pressed_state() -> ControlState {
    ControlState {
        phase: PointerPhase::Pressed,
        ..ControlState::default()
    }
}

fn glyph_at(rect: Rect) -> GlyphQuad {
    GlyphQuad {
        rect,
        uv: [0.0; 4],
        layer: 0,
        color: false,
        msdf: false,
        phase: 0,
    }
}

fn count_glyph_primitives(primitives: &[GpuPrimitiveInstance]) -> usize {
    primitives
        .iter()
        .filter(|p| {
            matches!(
                GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags).0,
                PrimType::Glyph
            )
        })
        .count()
}

#[test]
fn compact_pill_clamps_width_uses_8dp_overlay_chrome_and_no_999_pill_radius() {
    let short = NoticeEntry::compact_pill(1, "Saved");
    assert!(
        !short.copyable,
        "CompactPill must default to copyable = false"
    );

    let short_w = measure_notice_width(&short, 1280.0);
    assert!(
        (NOTICE_COMPACT_PILL_MIN_WIDTH..=NOTICE_COMPACT_PILL_MAX_WIDTH).contains(&short_w),
        "short pill width {short_w} out of [160, 520]"
    );

    let long = NoticeEntry::compact_pill(
        2,
        "This is an intentionally very long compact pill notification title that must clamp at 520dp maximum width",
    );
    let long_w = measure_notice_width(&long, 1280.0);
    assert!(
        (long_w - NOTICE_COMPACT_PILL_MAX_WIDTH).abs() < 0.01,
        "long pill width {long_w} should clamp to 520.0"
    );

    // Narrow viewport clamping: avail_w = 220 - 32 = 188 -> [160, 188].
    let narrow_w = measure_notice_width(&long, 220.0);
    assert!(
        (160.0 - 0.01..=188.0 + 0.01).contains(&narrow_w),
        "narrow viewport pill width {narrow_w} should clamp to [160, 188]"
    );

    // Ultra-narrow viewport: avail_w = 140 - 32 = 108 -> [108, 108].
    let tiny_w = measure_notice_width(&short, 140.0);
    assert!(
        (tiny_w - 108.0).abs() < 0.01,
        "ultra-narrow pill width {tiny_w} should clamp to avail_w 108.0"
    );

    // CustomContentSlot widens and expands height when taller than compact row.
    let slotted = NoticeEntry::compact_pill(3, "Rate export")
        .with_custom_slot(NoticeCustomSlot::new("star-rating").with_min_size(140.0, 48.0));
    let slot_w = measure_notice_width(&slotted, 1280.0);
    let slot_h = measure_notice_height_with(&slotted, slot_w, 720.0, false, |t, s| {
        unbound_widgets::estimate_notice_text_width(t, s)
    });
    assert!(slot_h > 44.0, "tall custom slot must expand pill height");

    // Verify SurfaceChrome::overlay with 8.0dp radius and ZERO 999.0 radii.
    let card_rect = Rect::new(100.0, 100.0, short_w, 44.0);
    let emitted = emit_notice(
        10,
        &short,
        card_rect,
        &NoticeGlyphSet::default(),
        ControlState::default(),
        NoticeRenderOptions::default(),
    );
    let overlay = emitted
        .output
        .overlays
        .first()
        .expect("emit_notice must emit an OverlaySurface");
    let chrome = overlay
        .surface_chrome
        .expect("emit_notice must use SurfaceChrome::overlay");
    assert_eq!(chrome.corner_radii, [NOTICE_RADIUS; 4]);
    for prim in &overlay.primitives {
        assert!(
            prim.radii().iter().all(|&r| r < 900.0),
            "notice must never emit 999.0 pill radius: {:?}",
            prim.radii()
        );
    }
}

#[test]
fn standard_and_system_banner_preserve_zero_overlap_content_rect_across_viewports() {
    let viewports = [240.0_f32, 320.0, 360.0, 480.0, 520.0, 640.0, 1280.0];

    for variant in [NoticeVariant::StandardCard, NoticeVariant::SystemBannerCard] {
        let entry = NoticeEntry::new(
            42,
            "Build pipeline warning",
            "Artifact verification encountered mismatched checksums on two targets.",
        )
        .with_variant(variant)
        .with_severity(Severity::Warning)
        .with_details("Full diagnostic log trace")
        .with_action(NoticeAction::primary("retry", "Retry build"))
        .with_action(NoticeAction::new("logs", "Open logs"));

        for &vp_w in &viewports {
            let card_w = measure_notice_width(&entry, vp_w);
            let avail_w = (vp_w - 32.0).max(0.0);
            match variant {
                NoticeVariant::StandardCard => {
                    assert!(
                        (card_w - NOTICE_STANDARD_CARD_WIDTH.min(avail_w)).abs() < 0.01,
                        "StandardCard width mismatch at vp={vp_w}"
                    );
                }
                NoticeVariant::SystemBannerCard => {
                    let expected = NOTICE_SYSTEM_BANNER_DEFAULT_WIDTH.clamp(
                        NOTICE_SYSTEM_BANNER_MIN_WIDTH.min(avail_w),
                        NOTICE_SYSTEM_BANNER_MAX_WIDTH.min(avail_w),
                    );
                    assert!(
                        (card_w - expected).abs() < 0.01,
                        "SystemBannerCard width mismatch at vp={vp_w}"
                    );
                }
                NoticeVariant::CompactPill => unreachable!(),
            }

            let card_rect = Rect::new(16.0, 16.0, card_w, 140.0);
            let layout = layout_notice_card(&entry, card_rect, false);

            let details_r = layout.details_rect.expect("details_rect must exist");
            let copy_r = layout.copy_rect.expect("copy_rect must exist");
            let close_r = layout.close_rect.expect("close_rect must exist");

            assert!(
                layout.content_rect.max().x <= details_r.origin.x + 0.01,
                "content_rect ({}) overlapped details_rect ({}) at vp={vp_w}",
                layout.content_rect.max().x,
                details_r.origin.x
            );
            assert!(
                layout.content_rect.max().x <= copy_r.origin.x + 0.01,
                "content_rect overlapped copy_rect at vp={vp_w}"
            );
            assert!(
                layout.content_rect.max().x <= close_r.origin.x + 0.01,
                "content_rect overlapped close_rect at vp={vp_w}"
            );
        }
    }

    // Verify legacy ToastEntry::content_rect also respects details_rect across viewports.
    let toast = ToastEntry::new(99, "Upload failed", Severity::Error)
        .with_message("Connection reset by peer.")
        .copyable(true)
        .with_action("Retry")
        .with_details("Details");
    for &vp_w in &viewports {
        let rect = Rect::new(0.0, 0.0, vp_w, 84.0);
        let content = toast.content_rect(rect);
        let details = toast.details_rect(rect).expect("toast details_rect");
        assert!(
            content.max().x <= details.origin.x + 0.01,
            "ToastEntry content_rect ({}) overlapped details_rect ({}) at w={vp_w}",
            content.max().x,
            details.origin.x
        );
    }
}

#[test]
fn is_expandable_tracks_actual_measured_card_width_not_hardcoded_360() {
    // Craft a body that wraps to > 4 lines at 240dp width, but <= 4 lines at 600dp width.
    let body = "Diagnostic output: module alpha finished validation in 140ms while module beta reported a recoverable retry warning on channel four.";
    let notice = NoticeEntry::system_banner(7, "Diagnostics", body);
    assert!(
        is_notice_expandable(&notice, 240.0),
        "body should be expandable at narrow 240dp card width"
    );
    assert!(
        !is_notice_expandable(&notice, 600.0),
        "body should fit within 4 lines at wide 600dp card width"
    );

    let toast = ToastEntry::new(8, "Diagnostics", Severity::Warning).with_message(body);
    assert!(
        toast.is_expandable_for_width(240.0),
        "ToastEntry should be expandable at 240dp width"
    );
    assert!(
        !toast.is_expandable_for_width(600.0),
        "ToastEntry should not be expandable at 600dp width"
    );

    // Height caps respect TOAST_COLLAPSED_MAX_HEIGHT, TOAST_EXPANDED_MAX_HEIGHT, and 40% viewport.
    assert!((notice_max_height(false, 900.0) - TOAST_COLLAPSED_MAX_HEIGHT).abs() < 0.01);
    assert!((notice_max_height(true, 900.0) - TOAST_EXPANDED_MAX_HEIGHT).abs() < 0.01);
    assert!((notice_max_height(true, 500.0) - 200.0).abs() < 0.01);
}

#[test]
fn multi_action_wrapping_and_single_primary_cta_restraint() {
    // Two long actions on a 320dp card must wrap onto a second row.
    let entry = NoticeEntry::standard_card(
        11,
        "Update ready",
        "Restart now to apply the downloaded update.",
    )
    .with_action(NoticeAction::primary(
        "restart",
        "Restart and apply update now",
    ))
    .with_action(NoticeAction::new("later", "Remind me tomorrow afternoon"));

    let card_rect = Rect::new(0.0, 0.0, 320.0, 160.0);
    let layout = layout_notice_card(&entry, card_rect, false);
    assert!(layout.actions_wrapped_to_bottom);
    assert_eq!(layout.actions.len(), 2);
    assert_eq!(layout.actions[0].row, 0);
    assert_eq!(
        layout.actions[1].row, 1,
        "second wide action must wrap to row 1"
    );
    assert!(
        layout.actions[1].rect.origin.y >= layout.actions[0].rect.max().y,
        "wrapped action row must sit below row 0"
    );
    assert_eq!(layout.actions[0].emphasis, NoticeActionEmphasis::Primary);
    assert_eq!(layout.actions[1].emphasis, NoticeActionEmphasis::Standard);

    // Single Primary CTA emits exactly one Token::PRIMARY fill primitive.
    let emitted_single = emit_notice(
        100,
        &entry,
        card_rect,
        &NoticeGlyphSet::default(),
        ControlState::default(),
        NoticeRenderOptions::default(),
    );
    let primary_fills = emitted_single.output.overlays[0]
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()) && p.size[0] > 8.0)
        .count();
    assert_eq!(
        primary_fills, 1,
        "single Primary CTA must emit Token::PRIMARY"
    );

    // Two actions both marked Primary must demote all to Token::CONTROL_FILL (zero Token::PRIMARY).
    let mut peer_entry = NoticeEntry::standard_card(12, "Choose option", "Pick an action.");
    peer_entry.actions = vec![
        NoticeAction::primary("a", "Accept"),
        NoticeAction::primary("b", "Keep Both"),
    ];
    let emitted_peers = emit_notice(
        101,
        &peer_entry,
        card_rect,
        &NoticeGlyphSet::default(),
        ControlState::default(),
        NoticeRenderOptions::default(),
    );
    let peer_primary_fills = emitted_peers.output.overlays[0]
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()) && p.size[0] > 8.0)
        .count();
    assert_eq!(
        peer_primary_fills, 0,
        "two Primary actions must both demote to neutral Token::CONTROL_FILL"
    );
    let control_fills = emitted_peers.output.overlays[0]
        .primitives
        .iter()
        .filter(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_FILL.raw()))
        .count();
    assert_eq!(
        control_fills, 2,
        "demoted peer actions must render with Token::CONTROL_FILL"
    );
}

#[test]
fn button_glyphs_are_isolated_outside_body_clip_and_sub_buttons_keep_independent_states() {
    let entry = NoticeEntry::standard_card(
        20,
        "Sync conflict",
        "Line 1 of conflict report.\nLine 2 of conflict report.\nLine 3 of conflict report.\nLine 4 of conflict report.\nLine 5 of conflict report.\nLine 6 of conflict report.",
    )
    .with_details("Full diff")
    .with_action(NoticeAction::primary("resolve", "Resolve"))
    .with_action(NoticeAction::new("ignore", "Ignore"));

    let card_rect = Rect::new(20.0, 20.0, 360.0, 168.0);
    let layout = layout_notice_card(&entry, card_rect, false);
    assert!(layout.expandable);
    let action0_rect = layout.actions[0].rect;
    let expand_rect = layout.expand_rect.expect("expand_rect must exist");
    let details_rect = layout.details_rect.expect("details_rect must exist");

    // Place button glyphs explicitly OUTSIDE `body_rect` (below `body_rect.max().y`).
    let mut glyph_set = NoticeGlyphSet::default();
    glyph_set.content_glyphs.push(glyph_at(Rect::new(
        layout.title_rect.origin.x,
        layout.title_rect.origin.y,
        40.0,
        14.0,
    )));
    glyph_set.primary_button_glyphs.push(glyph_at(Rect::new(
        action0_rect.origin.x + 8.0,
        action0_rect.origin.y + 8.0,
        40.0,
        14.0,
    )));
    glyph_set.button_glyphs.push(glyph_at(Rect::new(
        expand_rect.origin.x + 4.0,
        expand_rect.origin.y + 4.0,
        36.0,
        14.0,
    )));
    glyph_set.button_glyphs.push(glyph_at(Rect::new(
        details_rect.origin.x + 4.0,
        details_rect.origin.y + 4.0,
        36.0,
        14.0,
    )));

    // Hover ONLY action 1; card and action 0 must remain unaffected.
    let controls = NoticeControlStates::card_only(hovered_state()).with_action(1, hovered_state());
    let emitted = emit_notice(
        200,
        &entry,
        card_rect,
        &glyph_set,
        controls,
        NoticeRenderOptions {
            expanded: true,
            body_scroll_y: 32.0,
            ..Default::default()
        },
    );
    let overlay = &emitted.output.overlays[0];
    assert_eq!(
        count_glyph_primitives(&overlay.primitives),
        4,
        "all 3 button glyphs + title glyph must survive body clip even when scrolled"
    );

    // Verify independent action hover: action 1 has CONTROL_HOVER, action 0 stays PRIMARY.
    assert!(
        overlay
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())),
        "action 0 must remain idle Token::PRIMARY when only action 1 is hovered"
    );
    assert!(
        overlay
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_HOVER.raw())),
        "action 1 must render Token::CONTROL_HOVER when hovered"
    );

    // Verify UiWidget for NoticeEntry shapes button glyphs and tracks independent hover/press in reduce().
    let (mut engine, mut cache) = make_text_ctx();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let mut widget_state = entry.initial_state();
    let reduce_ctx = WidgetReduceCtx::default();

    // Hover action 0 via PointerMove.
    let _ = entry.reduce(
        &mut widget_state,
        card_rect,
        &WidgetInputEvent::PointerMove {
            pos: action0_rect.center(),
        },
        &reduce_ctx,
    );
    assert_eq!(
        widget_state.hovered_target,
        Some(NoticeHitTarget::Action(0))
    );
    let derived = widget_state.control_states(hovered_state(), entry.actions.len());
    assert_eq!(derived.action_state(0).phase, PointerPhase::Hovered);
    assert_eq!(derived.action_state(1).phase, PointerPhase::Idle);
    assert_eq!(derived.close.phase, PointerPhase::Idle);

    // Press action 1 via PointerDown.
    let action1_rect = layout.actions[1].rect;
    let outcome = entry.reduce(
        &mut widget_state,
        card_rect,
        &WidgetInputEvent::PointerDown {
            pos: action1_rect.center(),
            button: PointerButton::Left,
            click_count: 1,
            shift: false,
        },
        &reduce_ctx,
    );
    assert!(outcome.consumed);
    assert_eq!(widget_state.pending_action_id.as_deref(), Some("ignore"));
    let derived_pressed = widget_state.control_states(hovered_state(), entry.actions.len());
    assert_eq!(derived_pressed.action_state(1).phase, PointerPhase::Pressed);
    assert_eq!(derived_pressed.action_state(0).phase, PointerPhase::Idle);

    let widget_out = entry.emit_laid_out(
        201,
        card_rect,
        hovered_state(),
        &widget_state,
        &mut text_ctx,
    );
    assert!(
        count_glyph_primitives(&widget_out.overlays[0].primitives) > 0,
        "UiWidget for NoticeEntry must emit shaped content and button glyphs"
    );
}

#[test]
fn toast_widget_shapes_button_glyphs_outside_body_clip_and_respects_control_states() {
    let toast = ToastEntry::new(30, "Export complete", Severity::Success)
        .with_message("Saved to workspace.")
        .with_action("Open")
        .with_details("Details")
        .with_control_states(
            ToastControlStates::card_only(hovered_state()).with_action(pressed_state()),
        );
    let rect = Rect::new(0.0, 0.0, 360.0, 84.0);

    // Direct render_toast_with_button_glyphs keeps button glyphs outside body_view.
    let action_r = toast.action_rect(rect).expect("action_rect");
    let direct = render_toast_with_button_glyphs(
        300,
        &toast,
        rect,
        &[],
        &[glyph_at(Rect::new(
            action_r.origin.x + 4.0,
            action_r.origin.y + 8.0,
            32.0,
            14.0,
        ))],
        toast.control_states.expect("control_states"),
    );
    assert_eq!(
        count_glyph_primitives(&direct.output.overlays[0].primitives),
        1
    );

    // UiWidget for ToastEntry shapes action + details button glyphs and applies control_states.
    let (mut engine, mut cache) = make_text_ctx();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let state = toast.initial_state();
    let out = toast.emit_laid_out(301, rect, hovered_state(), &state, &mut text_ctx);
    let overlay = &out.overlays[0];
    assert!(
        overlay
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY_PRESSED.raw())),
        "ToastEntry must preserve independent pressed action state"
    );
    assert!(
        count_glyph_primitives(&overlay.primitives) >= 2,
        "UiWidget for ToastEntry must emit shaped button glyphs alongside text"
    );
}

#[test]
fn multi_anchor_stack_layout_supports_top_center_bottom_center_and_corners() {
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let sizes = [Vec2::new(240.0, 44.0), Vec2::new(320.0, 44.0)];

    let bottom_center = NoticeStackLayout::new(viewport, RectAnchor::BottomCenter);
    let bc_slots = bottom_center.slots_for_sizes(&sizes);
    assert_eq!(bc_slots.len(), 2);
    assert!(((bc_slots[0].center().x) - 640.0).abs() < 0.5);
    assert!(((bc_slots[1].center().x) - 640.0).abs() < 0.5);
    assert!(bc_slots[1].max().y < bc_slots[0].origin.y);

    let top_center = NoticeStackLayout::new(viewport, RectAnchor::TopCenter);
    let tc_slots = top_center.slots_for_sizes(&sizes);
    assert!(((tc_slots[0].center().x) - 640.0).abs() < 0.5);
    assert!(tc_slots[1].origin.y > tc_slots[0].max().y);

    let summary = bottom_center.summary_rect(&bc_slots, 240.0);
    assert!(summary.max().y < bc_slots[1].origin.y);
    let bounds = bottom_center.stack_bounds(&bc_slots).expect("stack_bounds");
    assert!(bounds.width() >= 320.0 - 0.1);
}
