//! Win11 Settings automated geometry, luminance, and interaction conformance gate tests.
//!
//! Guards Phase 1 measured geometry constants, Light/Dark control luminance trajectories,
//! ToggleSwitch zero right-edge clipping across all states, and SettingsExpander header
//! hover/micro-expansion/animation continuity invariants.

use unbound_icons::FluentIcon;
use unbound_math::{Color, Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::typography::geometry as geo;
use unbound_theme::win11::{
    Win11AccentPalette, accent_ramp, accent_ramp_from_color, accent_ramp_from_palette, dark, light,
};
use unbound_theme::{
    AccentBrand, SurfaceRecipe, SurfaceRole, SurfaceStyle, ThemeKind, ThemeSet, Token,
};
use unbound_widgets::settings_expander::{
    SETTINGS_EXPANDER_ANIM_DURATION_S, SettingsExpanderDesc, SettingsExpanderItem,
    SettingsExpanderState, emit_settings_expander,
};
use unbound_widgets::surface_chrome::SurfaceChrome;
use unbound_widgets::switch::{SWITCH_SAFE_BOUNDS, SwitchDesc, SwitchTokens, emit_switch};
use unbound_widgets::{ControlState, PointerPhase, SurfaceContext, TextCtx};

fn with_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    f(&mut text_ctx)
}

fn composite_over(fg: Color, bg: Color) -> Color {
    let a = fg.a;
    Color::new(
        fg.r * a + bg.r * (1.0 - a),
        fg.g * a + bg.g * (1.0 - a),
        fg.b * a + bg.b * (1.0 - a),
        1.0,
    )
}

#[test]
fn phase1_measured_settings_geometry_constants_are_locked() {
    assert_eq!(geo::SETTINGS_CARD_STACK_GAP, 3.0);
    assert_eq!(geo::SETTINGS_CARD_VISUAL_GAP, 5.0);
    assert_eq!(geo::SETTINGS_SECTION_GAP, 32.0);
    assert_eq!(geo::SETTINGS_SECTION_HEADER_GAP, 8.0);
    assert_eq!(geo::SETTINGS_CARD_MIN_HEIGHT, 69.0);
    assert_eq!(geo::SETTINGS_CARD_TOGGLE_MIN_HEIGHT, 70.0);
    assert_eq!(unbound_theme::CornerRole::Card.base_radius(), 4.0);
    assert_eq!(geo::SETTINGS_EXPANDER_HEADER_HEIGHT, 68.0);
    assert_eq!(geo::SETTINGS_EXPANDER_DIVIDER_THICKNESS, 1.0);
    assert_eq!(geo::SETTINGS_EXPANDER_ITEM_HEIGHT, 50.0);
    assert_eq!(geo::SETTINGS_ROW_TEXT_INSET, 59.0);
    assert_eq!(geo::SETTINGS_ICONLESS_TEXT_INSET, 17.0);
    assert_eq!(geo::SETTINGS_TRAILING_INSET, 17.0);
    assert_eq!(geo::SETTINGS_TRAILING_EXPANDER_INSET, 45.0);
    assert_eq!(
        geo::SETTINGS_TRAILING_EXPANDER_INSET - geo::SETTINGS_TRAILING_INSET,
        28.0
    );
}

#[test]
fn light_and_dark_neutral_and_accent_control_luminance_trajectories_match_spec() {
    let light = light();
    let dark = dark();

    // 1. Light mode: neutral card & neutral controls (ComboBox/Button) darken monotonically:
    //    Rest > Hover > Pressed.
    let l_canvas = light.color(Token::SURFACE);
    let l_card_rest = composite_over(light.color(Token::CARD_BG), l_canvas);
    let l_card_hover = composite_over(light.color(Token::CARD_BG_HOVER), l_canvas);
    let l_card_pressed = composite_over(light.color(Token::CARD_BG_PRESSED), l_canvas);
    assert!(
        l_card_rest.luminance() > l_card_hover.luminance()
            && l_card_hover.luminance() > l_card_pressed.luminance(),
        "light neutral card must darken monotonically: rest={}, hover={}, pressed={}",
        l_card_rest.luminance(),
        l_card_hover.luminance(),
        l_card_pressed.luminance()
    );
    for bg in [l_canvas, l_card_rest] {
        let rest = composite_over(light.color(Token::CONTROL_FILL), bg);
        let hover = composite_over(light.color(Token::CONTROL_HOVER), bg);
        let pressed = composite_over(light.color(Token::CONTROL_PRESSED), bg);
        assert!(
            rest.luminance() > hover.luminance() && hover.luminance() > pressed.luminance(),
            "light neutral control must darken monotonically: rest={}, hover={}, pressed={}",
            rest.luminance(),
            hover.luminance(),
            pressed.luminance()
        );
    }

    // Light AccentButton reverses direction: Rest < Hover < Pressed.
    let l_pri = light.color(Token::PRIMARY);
    let l_pri_h = light.color(Token::PRIMARY_HOVER);
    let l_pri_p = light.color(Token::PRIMARY_PRESSED);
    assert!(
        l_pri.luminance() < l_pri_h.luminance() && l_pri_h.luminance() < l_pri_p.luminance(),
        "light AccentButton must brighten monotonically"
    );

    // 2. Dark mode: neutral card & neutral controls brighten on Hover and drop below Rest on Pressed.
    let d_canvas = dark.color(Token::SURFACE);
    let d_card_rest = composite_over(dark.color(Token::CARD_BG), d_canvas);
    let d_card_hover = composite_over(dark.color(Token::CARD_BG_HOVER), d_canvas);
    let d_card_pressed = composite_over(dark.color(Token::CARD_BG_PRESSED), d_canvas);
    assert!(
        d_card_hover.luminance() > d_card_rest.luminance()
            && d_card_pressed.luminance() < d_card_rest.luminance(),
        "dark neutral card must brighten on hover and darken below rest on pressed: rest={}, hover={}, pressed={}",
        d_card_rest.luminance(),
        d_card_hover.luminance(),
        d_card_pressed.luminance()
    );
    for bg in [d_canvas, d_card_rest] {
        let rest = composite_over(dark.color(Token::CONTROL_FILL), bg);
        let hover = composite_over(dark.color(Token::CONTROL_HOVER), bg);
        let pressed = composite_over(dark.color(Token::CONTROL_PRESSED), bg);
        assert!(
            hover.luminance() > rest.luminance() && pressed.luminance() < rest.luminance(),
            "dark neutral control must brighten on hover and darken below rest on pressed: rest={}, hover={}, pressed={}",
            rest.luminance(),
            hover.luminance(),
            pressed.luminance()
        );
    }

    // Dark AccentButton reverses direction: Rest > Hover > Pressed.
    let d_pri = dark.color(Token::PRIMARY);
    let d_pri_h = dark.color(Token::PRIMARY_HOVER);
    let d_pri_p = dark.color(Token::PRIMARY_PRESSED);
    assert!(
        d_pri.luminance() > d_pri_h.luminance() && d_pri_h.luminance() > d_pri_p.luminance(),
        "dark AccentButton must darken monotonically"
    );

    // Brand ramps and custom accent color ramps obey the same Light/Dark polarity.
    for brand in AccentBrand::ALL {
        let (lp, lh, lpr, _, _) = accent_ramp(brand, false);
        assert!(lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance());
        let (dp, dh, dpr, _, _) = accent_ramp(brand, true);
        assert!(dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance());
    }
    let sample = Color::from_srgb8(0x00, 0x78, 0xD4, 255);
    let (lp, lh, lpr, _, _) = accent_ramp_from_color(sample, false);
    assert!(lp.luminance() < lh.luminance() && lh.luminance() < lpr.luminance());
    let (dp, dh, dpr, _, _) = accent_ramp_from_color(sample, true);
    assert!(dp.luminance() > dh.luminance() && dh.luminance() > dpr.luminance());

    // 系统 AccentPalette 路径同样遵循双主题亮度方向铁律（浅色逐级变亮、深色逐级变暗）。
    let sys_pal = Win11AccentPalette {
        light3: Color::from_srgb8(0x99, 0xEB, 0xFF, 255),
        light2: Color::from_srgb8(0x4C, 0xC2, 0xFF, 255),
        light1: Color::from_srgb8(0x00, 0x91, 0xF8, 255),
        base: Color::from_srgb8(0x00, 0x78, 0xD4, 255),
        dark1: Color::from_srgb8(0x00, 0x67, 0xC0, 255),
        dark2: Color::from_srgb8(0x00, 0x3E, 0x92, 255),
        dark3: Color::from_srgb8(0x00, 0x1A, 0x68, 255),
    };
    let (sp_l, sh_l, spr_l, _, _) = accent_ramp_from_palette(sys_pal, false);
    assert!(
        sp_l.luminance() < sh_l.luminance() && sh_l.luminance() < spr_l.luminance(),
        "light system AccentPalette must brighten monotonically: rest={}, hover={}, pressed={}",
        sp_l.luminance(),
        sh_l.luminance(),
        spr_l.luminance()
    );
    let (sp_d, sh_d, spr_d, _, _) = accent_ramp_from_palette(sys_pal, true);
    assert!(
        sp_d.luminance() > sh_d.luminance() && sh_d.luminance() > spr_d.luminance(),
        "dark system AccentPalette must darken monotonically: rest={}, hover={}, pressed={}",
        sp_d.luminance(),
        sh_d.luminance(),
        spr_d.luminance()
    );

    // 3. Subtle / NavigationView 交互表面方向铁律：
    //    浅色 Hover 微暗、Pressed 略回亮于 Hover 且仍低于画布；
    //    深色 Hover 提亮、Pressed 略回落于 Hover 且仍高于画布。
    let l_subtle_h = composite_over(light.color(Token::HOVER), l_canvas);
    let l_subtle_p = composite_over(light.color(Token::PRESSED), l_canvas);
    assert!(
        l_subtle_h.luminance() < l_canvas.luminance()
            && l_subtle_p.luminance() > l_subtle_h.luminance()
            && l_subtle_p.luminance() < l_canvas.luminance(),
        "light subtle hover/pressed must darken then slightly rebound: canvas={}, hover={}, pressed={}",
        l_canvas.luminance(),
        l_subtle_h.luminance(),
        l_subtle_p.luminance()
    );
    let d_subtle_h = composite_over(dark.color(Token::HOVER), d_canvas);
    let d_subtle_p = composite_over(dark.color(Token::PRESSED), d_canvas);
    assert!(
        d_subtle_h.luminance() > d_canvas.luminance()
            && d_subtle_p.luminance() < d_subtle_h.luminance()
            && d_subtle_p.luminance() > d_canvas.luminance(),
        "dark subtle hover/pressed must brighten then slightly settle: canvas={}, hover={}, pressed={}",
        d_canvas.luminance(),
        d_subtle_h.luminance(),
        d_subtle_p.luminance()
    );
}

#[test]
fn toggle_switch_geometry_and_zero_right_edge_clipping_across_all_states() {
    assert!(
        SWITCH_SAFE_BOUNDS.0 >= 42.0 && SWITCH_SAFE_BOUNDS.1 >= 22.0,
        "switch safe paint bounds must be at least 42x22px, got {:?}",
        SWITCH_SAFE_BOUNDS
    );

    let bounds = Rect::new(0.0, 0.0, SWITCH_SAFE_BOUNDS.0, SWITCH_SAFE_BOUNDS.1);
    for on in [false, true] {
        let desc = SwitchDesc::new(bounds, "").with_on(on);
        for (phase, expected_w, expected_h) in [
            (PointerPhase::Idle, 12.0, 12.0),
            (PointerPhase::Hovered, 14.0, 14.0),
            (PointerPhase::Pressed, 17.0, 14.0),
        ] {
            let state = ControlState {
                phase,
                ..ControlState::default()
            };
            let output = emit_switch(1, &desc, state, &[], SwitchTokens::standard());
            let track = &output.primitives[0];
            let knob = &output.primitives[1];

            // Track remains strictly 40x20px across all 6 combinations.
            assert_eq!(track.size[0], 40.0);
            assert_eq!(track.size[1], 20.0);
            // Knob morphs strictly 12x12 -> 14x14 -> 17x14px.
            assert_eq!(knob.size[0], expected_w);
            assert_eq!(knob.size[1], expected_h);

            // Track and knob stay strictly inside bounds with >= 1px right-edge AA margin.
            assert!(
                track.local_pos[0] >= bounds.origin.x
                    && track.local_pos[0] + track.size[0] <= bounds.max().x - 1.0 + 0.001,
                "track must preserve right-edge AA margin (on={on}, phase={phase:?}): track={:?}, bounds={:?}",
                (track.local_pos, track.size),
                bounds
            );
            assert!(
                knob.local_pos[0] >= track.local_pos[0]
                    && knob.local_pos[0] + knob.size[0] <= track.local_pos[0] + track.size[0],
                "knob must stay inside track (on={on}, phase={phase:?})"
            );
        }
    }
}

#[test]
fn settings_expander_header_hover_zero_size_delta_borders_stable_shape_and_smooth_animation() {
    let rect = Rect::new(0.0, 0.0, 640.0, 260.0);
    let desc = SettingsExpanderDesc::new(rect, "Network Proxy")
        .with_description("Configure manual or automatic proxy settings")
        .with_icon(FluentIcon::Globe)
        .with_items(vec![
            SettingsExpanderItem::new("Automatic detect").with_action_label("On"),
            SettingsExpanderItem::new("Manual setup").with_action_label("Edit"),
        ]);

    // 1. Header hover physical size delta is strictly 0x0px and border tokens light up / deepen.
    let state_collapsed = SettingsExpanderState::new(false);
    let idle = with_text_ctx(|ctx| {
        emit_settings_expander(1, &desc, &state_collapsed, ControlState::default(), ctx)
    });
    let hovered = with_text_ctx(|ctx| {
        emit_settings_expander(
            1,
            &desc,
            &state_collapsed,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            ctx,
        )
    });
    let pressed = with_text_ctx(|ctx| {
        emit_settings_expander(
            1,
            &desc,
            &state_collapsed,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            ctx,
        )
    });

    let idle_bg = idle.surfaces[0]
        .resolve(SurfaceContext::default().with_supports_backdrop(true))
        .primitives[0];
    let hovered_bg = hovered.surfaces[0]
        .resolve(SurfaceContext::default().with_supports_backdrop(true))
        .primitives[0];
    let pressed_bg = pressed.surfaces[0]
        .resolve(SurfaceContext::default().with_supports_backdrop(true))
        .primitives[0];

    assert_eq!(
        idle_bg.local_pos, hovered_bg.local_pos,
        "header origin must not shift on hover"
    );
    assert_eq!(
        idle_bg.size, hovered_bg.size,
        "header physical size delta on hover must be strictly 0x0px"
    );
    assert_eq!(
        idle_bg.size, pressed_bg.size,
        "header physical size delta on press must be strictly 0x0px"
    );
    assert_eq!(
        idle_bg.border_token_or_tex,
        u32::from(Token::CARD_BORDER.raw())
    );
    assert_eq!(
        hovered_bg.border_token_or_tex,
        u32::from(Token::CARD_BORDER_HOVER.raw())
    );
    assert_eq!(
        pressed_bg.border_token_or_tex,
        u32::from(Token::CARD_BORDER_HOVER.raw())
    );
    let top_highlight = hovered
        .primitives
        .iter()
        .find(|p| p.fill_token_or_uv == u32::from(Token::CARD_BORDER_HOVER_TOP.raw()))
        .expect("hovered header must retain CARD_BORDER_HOVER_TOP placeholder for stable_shape");
    assert_eq!(
        top_highlight.z_and_opacity & 0xFFFF,
        0,
        "CARD_BORDER_HOVER_TOP placeholder must keep opacity == 0.0 (no visible 1px top highlight)"
    );
    assert!(
        hovered
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::CARD_BORDER_HOVER_BOTTOM.raw())),
        "hovered header must emit CARD_BORDER_HOVER_BOTTOM rim bevel"
    );

    // 2. 24-state stable_shape invariant: primitive count stays constant across
    //    3 phases x 2 focused x 2 disabled x 2 selected.
    let mut expected_count = None;
    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    let ctrl = ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    };
                    let out = with_text_ctx(|ctx| {
                        emit_settings_expander(1, &desc, &state_collapsed, ctrl, ctx)
                    });
                    match expected_count {
                        None => expected_count = Some(out.primitives.len()),
                        Some(n) => assert_eq!(
                            out.primitives.len(),
                            n,
                            "primitive count must remain constant across 24 states (phase={phase:?}, focused={focused}, disabled={disabled}, selected={selected})"
                        ),
                    }
                }
            }
        }
    }

    // 3. Expand & collapse animation intermediate frames are continuous, monotonic, and jump-free.
    let mut anim = SettingsExpanderState::new(false);
    anim.expand();
    let step_dt = SETTINGS_EXPANDER_ANIM_DURATION_S / 6.0;
    let mut prev_progress = 0.0_f32;
    let mut prev_height = desc
        .clone()
        .with_expand_progress(anim.progress)
        .total_height();
    for _ in 0..6 {
        anim.tick(step_dt);
        let h = desc
            .clone()
            .with_expand_progress(anim.progress)
            .total_height();
        assert!(
            anim.progress >= prev_progress && anim.progress <= 1.0,
            "expand progress must advance monotonically without overshoot"
        );
        assert!(
            h >= prev_height,
            "expand layout height must grow continuously without jumps"
        );
        prev_progress = anim.progress;
        prev_height = h;
    }
    anim.tick(0.5);
    assert_eq!(anim.progress, 1.0);
    let expanded_height = desc
        .clone()
        .with_expand_progress(anim.progress)
        .total_height();
    assert!(expanded_height > geo::SETTINGS_EXPANDER_HEADER_HEIGHT);

    // Collapse back monotonically to collapsed header height.
    anim.collapse();
    let mut prev_progress = 1.0_f32;
    let mut prev_height = expanded_height;
    for _ in 0..6 {
        anim.tick(step_dt);
        let h = desc
            .clone()
            .with_expand_progress(anim.progress)
            .total_height();
        assert!(
            anim.progress <= prev_progress && anim.progress >= 0.0,
            "collapse progress must decrease monotonically without undershoot"
        );
        assert!(
            h <= prev_height,
            "collapse layout height must shrink continuously without jumps"
        );
        prev_progress = anim.progress;
        prev_height = h;
    }
    anim.tick(0.5);
    assert_eq!(anim.progress, 0.0);
    assert_eq!(
        desc.clone()
            .with_expand_progress(anim.progress)
            .total_height(),
        geo::SETTINGS_EXPANDER_HEADER_HEIGHT
    );
}

#[test]
fn settings_icon_slot_hero_and_list_sizes_are_preserved() {
    let hero_sz = Vec2::splat(geo::SETTINGS_UPDATE_HERO_ICON_SIZE);
    assert_eq!(hero_sz, Vec2::new(96.0, 96.0));
    assert_eq!(geo::SETTINGS_LIST_ITEM_ICON_SIZE, 24.0);
    assert_eq!(geo::SETTINGS_LIST_ITEM_TEXT_INSET, 57.0);
}

#[test]
fn settings_icon_slot_status_badge_inner_glyph_and_animated_refresh_spin_contract() {
    use unbound_icons::{
        AnimatedIconPreset, AnimatedIconSource, FluentIcon, IconAtlas, IconSource,
    };
    use unbound_math::color::Color;
    use unbound_widgets::{
        ControlState, IconEmitContext, SettingsIconSlot, SettingsIconSlotWidget, UiWidget,
        WidgetIcon,
    };

    let hero_rect = Rect::new(0.0, 0.0, 96.0, 96.0);

    // 1. status_ok / status_warning / status_error 均应发射 33.6px 徽章底圆与 z+2 居中内嵌字形。
    let cases = [
        (
            SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
            FluentIcon::Check,
            Color::WHITE,
        ),
        (
            SettingsIconSlot::status_warning(WidgetIcon::fluent(FluentIcon::Sync)),
            FluentIcon::Warning,
            Color::from_srgb8(0x1A, 0x1A, 0x1A, 0xFF),
        ),
        (
            SettingsIconSlot::status_error(WidgetIcon::fluent(FluentIcon::Sync)),
            FluentIcon::Close,
            Color::WHITE,
        ),
    ];
    with_text_ctx(|text| {
        for (slot, expected_glyph, expected_ink) in cases {
            let widget = SettingsIconSlotWidget::new(slot).with_slot_size(Vec2::new(96.0, 96.0));
            let mut out = widget.emit_laid_out(
                100,
                hero_rect,
                ControlState::default(),
                &Default::default(),
                text,
            );
            assert_eq!(
                out.icons.len(),
                2,
                "StatusBadge must emit base + inner glyph"
            );
            let badge_prim = out
                .primitives
                .iter()
                .find(|p| (p.size[0] - 33.6).abs() < 0.1 && (p.size[1] - 33.6).abs() < 0.1)
                .expect("96px Hero StatusBadge must emit ~33.6px circle primitive");
            assert!(badge_prim.corner_radii.iter().all(|&r| r != 0));
            let glyph_cmd = &out.icons[1];
            assert!(matches!(
                glyph_cmd.source,
                IconSource::Fluent { icon, .. } if icon == expected_glyph
            ));
            assert_eq!(glyph_cmd.direct_color, Some(expected_ink));
            assert_eq!(glyph_cmd.options.z, out.icons[0].options.z + 2);
            assert_eq!(glyph_cmd.options.size, Some(18.0));

            let mut atlas = IconAtlas::new();
            let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);
            icon_ctx.resolve_widget_output(
                &mut out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            assert!(out.icons.is_empty());
        }

        // 2. Animated(RefreshSpin) 发射动态矢量图标指令且可无抖动解析为曲线图元。
        let spin_slot = SettingsIconSlot::animated(AnimatedIconSource::new(
            AnimatedIconPreset::RefreshSpin,
            0.25,
        ));
        let spin_widget =
            SettingsIconSlotWidget::new(spin_slot).with_slot_size(Vec2::new(96.0, 96.0));
        let mut spin_out = spin_widget.emit_laid_out(
            101,
            hero_rect,
            ControlState::default(),
            &Default::default(),
            text,
        );
        assert_eq!(spin_out.icons.len(), 1);
        assert!(matches!(spin_out.icons[0].source, IconSource::Animated(_)));
        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);
        icon_ctx.resolve_widget_output(
            &mut spin_out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        assert!(
            !spin_out.primitives.is_empty(),
            "RefreshSpin must resolve into vector primitives"
        );
    });
}

fn linear_to_srgb8_f32(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    s * 255.0
}

#[test]
fn four_quadrant_opaque_and_transparent_mica_rgb_tolerance_and_card_zero_attenuation() {
    let opaque_srgb = |fg: Color, bg: Color| linear_to_srgb8_f32(composite_over(fg, bg).r);
    let mica_srgb =
        |fg: Color, bg_srgb: f32| linear_to_srgb8_f32(fg.r) * fg.a + bg_srgb * (1.0 - fg.a);

    let base_set = ThemeSet::default_set();
    let mica_set = base_set.with_transparent_mica_calibration(true);

    // 高对比度调色板不受透明 Mica 校准影响，SURFACE_SUNKEN 保持不透明结构底板语义。
    assert_eq!(
        mica_set.palette(ThemeKind::HighContrast),
        base_set.palette(ThemeKind::HighContrast)
    );
    assert_eq!(
        base_set
            .palette(ThemeKind::Light)
            .color(Token::SURFACE_SUNKEN)
            .a,
        1.0
    );
    assert_eq!(
        base_set
            .palette(ThemeKind::Dark)
            .color(Token::SURFACE_SUNKEN)
            .a,
        1.0
    );

    // 1. Light x {Opaque, Transparent Mica} 合成 RGB 容差（卡片 <= +-1.5，其余核心令牌 <= +-2.0）。
    let light_op = base_set.palette(ThemeKind::Light);
    let light_mc = mica_set.palette(ThemeKind::Light);
    let light_bg = light_op.color(Token::SURFACE);
    for (tok, target, tol) in [
        (Token::CARD_BG, 251.0_f32, 1.5_f32),
        (Token::CARD_BG_HOVER, 246.0, 1.5),
        (Token::CARD_BG_PRESSED, 245.0, 1.5),
        (Token::EXPANDER_CONTENT_BG, 249.0, 1.5),
        (Token::CONTROL_FILL, 251.0, 2.0),
        (Token::CONTROL_HOVER, 246.0, 2.0),
        (Token::CONTROL_PRESSED, 244.0, 2.0),
        (Token::HOVER, 234.4, 2.0),
        (Token::PRESSED, 237.4, 2.0),
        (Token::NAV_HOVER, 235.4, 2.0),
        (Token::NAV_SELECTED, 234.4, 2.0),
        (Token::CARD_BORDER, 228.7, 2.0),
        (Token::CARD_BORDER_HOVER, 228.7, 2.0),
        (Token::DIVIDER, 225.8, 2.0),
    ] {
        let op_v = opaque_srgb(light_op.color(tok), light_bg);
        let mc_v = mica_srgb(light_mc.color(tok), 243.0);
        assert!(
            (op_v - target).abs() <= tol,
            "light opaque {tok:?} expected {target} +/- {tol}, got {op_v:.2}"
        );
        assert!(
            (mc_v - target).abs() <= tol,
            "light transparent mica {tok:?} expected {target} +/- {tol}, got {mc_v:.2}"
        );
        assert!(
            (op_v - mc_v).abs() <= 2.0,
            "light opaque vs mica drift for {tok:?}: op={op_v:.2}, mica={mc_v:.2}"
        );
    }

    // 2. Dark x {Opaque, Transparent Mica} 合成 RGB 容差（卡片 <= +-1.5，其余核心令牌 <= +-2.0）。
    let dark_op = base_set.palette(ThemeKind::Dark);
    let dark_mc = mica_set.palette(ThemeKind::Dark);
    let dark_bg = dark_op.color(Token::SURFACE);
    for (tok, target, tol) in [
        (Token::CARD_BG, 43.0_f32, 1.5_f32),
        (Token::CARD_BG_HOVER, 50.0, 1.5),
        (Token::CARD_BG_PRESSED, 39.0, 1.5),
        (Token::EXPANDER_CONTENT_BG, 39.0, 1.5),
        (Token::CONTROL_FILL, 48.5, 2.0),
        (Token::CONTROL_HOVER, 54.6, 2.0),
        (Token::CONTROL_PRESSED, 30.0, 2.0),
        (Token::HOVER, 45.0, 2.0),
        (Token::PRESSED, 41.0, 2.0),
        (Token::NAV_HOVER, 45.0, 2.0),
        (Token::NAV_SELECTED, 45.0, 2.0),
        (Token::CARD_BORDER_HOVER, 48.0, 2.0),
        (Token::CONTROL_STROKE, 52.5, 2.0),
        (Token::DIVIDER, 44.5, 2.0),
    ] {
        let op_v = opaque_srgb(dark_op.color(tok), dark_bg);
        let mc_v = mica_srgb(dark_mc.color(tok), 32.0);
        assert!(
            (op_v - target).abs() <= tol,
            "dark opaque {tok:?} expected {target} +/- {tol}, got {op_v:.2}"
        );
        assert!(
            (mc_v - target).abs() <= tol,
            "dark transparent mica {tok:?} expected {target} +/- {tol}, got {mc_v:.2}"
        );
        assert!(
            (op_v - mc_v).abs() <= 2.0,
            "dark opaque vs mica drift for {tok:?}: op={op_v:.2}, mica={mc_v:.2}"
        );
    }

    // 深色（不透明 + 透明 Mica）下 NAV_HOVER 与 PRESSED 必须保持严格 8-bit 单调性（杜绝 u8 量化碰撞）。
    for base_u8 in [32u8, 37u8] {
        let bg = Color::from_srgb8(base_u8, base_u8, base_u8, 255);
        let op_hover = opaque_srgb(dark_op.color(Token::NAV_HOVER), bg);
        let op_pressed = opaque_srgb(dark_op.color(Token::PRESSED), bg);
        assert!(
            (op_hover.round() as u8) > (op_pressed.round() as u8)
                && (op_pressed.round() as u8) > base_u8,
            "dark opaque NAV_HOVER/PRESSED 8-bit monotonicity failed on base {base_u8}: hover={op_hover:.2}, pressed={op_pressed:.2}"
        );
        let mc_hover = mica_srgb(dark_mc.color(Token::NAV_HOVER), f32::from(base_u8));
        let mc_pressed = mica_srgb(dark_mc.color(Token::PRESSED), f32::from(base_u8));
        assert!(
            (mc_hover.round() as u8) > (mc_pressed.round() as u8)
                && (mc_pressed.round() as u8) > base_u8,
            "dark mica NAV_HOVER/PRESSED 8-bit monotonicity failed on base {base_u8}: hover={mc_hover:.2}, pressed={mc_pressed:.2}"
        );
    }

    // 3. SurfaceChrome::card 零二次透明衰减：全主题 x 全材质样式下 fill_opacity 与图元 opacity 恒为 1.0。
    let rect = Rect::new(0.0, 0.0, 320.0, 68.0);
    for theme in [ThemeKind::Light, ThemeKind::Dark] {
        for style in [
            SurfaceStyle::Solid,
            SurfaceStyle::Acrylic,
            SurfaceStyle::Translucent,
            SurfaceStyle::Flat,
        ] {
            let recipe = SurfaceRecipe::resolve(theme, style, SurfaceRole::Card, true);
            assert_eq!(
                recipe.fill_opacity, 1.0,
                "SurfaceRole::Card fill_opacity must be 1.0 for ({theme:?}, {style:?})"
            );
            let resolved = SurfaceChrome::card(rect, 100).resolve(SurfaceContext {
                theme,
                style,
                system_transparency_enabled: true,
                ..SurfaceContext::default()
            });
            assert_eq!(
                resolved.primitives[0].opacity(),
                1.0,
                "SurfaceChrome::card must not apply secondary opacity attenuation for ({theme:?}, {style:?})"
            );
        }
    }
}

#[test]
fn settings_expander_expanded_outer_border_locked_and_pressed_state_contract() {
    let rect = Rect::new(0.0, 0.0, 640.0, 260.0);
    let desc = SettingsExpanderDesc::new(rect, "Network Proxy")
        .with_description("Configure manual or automatic proxy settings")
        .with_icon(FluentIcon::Globe)
        .with_items(vec![
            SettingsExpanderItem::new("Automatic detect").with_action_label("On"),
            SettingsExpanderItem::new("Manual setup").with_action_label("Edit"),
        ]);

    let state_expanded = SettingsExpanderState::new(true);
    let idle = with_text_ctx(|ctx| {
        emit_settings_expander(1, &desc, &state_expanded, ControlState::default(), ctx)
    });
    let hovered = with_text_ctx(|ctx| {
        emit_settings_expander(
            1,
            &desc,
            &state_expanded,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            ctx,
        )
    });
    let pressed = with_text_ctx(|ctx| {
        emit_settings_expander(
            1,
            &desc,
            &state_expanded,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            ctx,
        )
    });

    // 1. 展开态外框描边在 Idle/Hovered/Pressed 下严格锁定 CARD_BORDER，且外框无填充。
    for (label, out) in [
        ("idle", &idle),
        ("hovered", &hovered),
        ("pressed", &pressed),
    ] {
        let outer = out.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0];
        assert_eq!(
            outer.fill_token_or_uv,
            u32::from(Token::NONE.raw()),
            "expanded outer frame must have no fill ({label})"
        );
        assert_eq!(
            outer.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw()),
            "expanded outer border must stay locked to CARD_BORDER ({label})"
        );
        // 展开体恒定消费 EXPANDER_CONTENT_BG，零闪烁变化。
        let body = out.surfaces[2]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0];
        assert_eq!(
            body.fill_token_or_uv,
            u32::from(Token::EXPANDER_CONTENT_BG.raw()),
            "expanded body must stay EXPANDER_CONTENT_BG ({label})"
        );
    }

    // 2. 展开态头卡在 Idle/Hovered/Pressed 下严格区分 CARD_BG / CARD_BG_HOVER / CARD_BG_PRESSED。
    let header_idle = idle.surfaces[1]
        .resolve(SurfaceContext::default().with_supports_backdrop(true))
        .primitives[0];
    let header_hover = hovered.surfaces[1]
        .resolve(SurfaceContext::default().with_supports_backdrop(true))
        .primitives[0];
    let header_pressed = pressed.surfaces[1]
        .resolve(SurfaceContext::default().with_supports_backdrop(true))
        .primitives[0];
    assert_eq!(
        header_idle.fill_token_or_uv,
        u32::from(Token::CARD_BG.raw())
    );
    assert_eq!(
        header_hover.fill_token_or_uv,
        u32::from(Token::CARD_BG_HOVER.raw())
    );
    assert_eq!(
        header_pressed.fill_token_or_uv,
        u32::from(Token::CARD_BG_PRESSED.raw())
    );

    // 3. 悬停顶/底边线保持 0 透明度占位，避免与外框 1px 描边同像素双叠变黑。
    assert_eq!(hovered.primitives[0].z_and_opacity & 0xFFFF, 0);
    assert_eq!(hovered.primitives[1].z_and_opacity & 0xFFFF, 0);

    // 4. 展开态 24 态 stable_shape 图元数恒定。
    let expected_len = idle.primitives.len();
    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    let ctrl = ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    };
                    let out = with_text_ctx(|ctx| {
                        emit_settings_expander(1, &desc, &state_expanded, ctrl, ctx)
                    });
                    assert_eq!(
                        out.primitives.len(),
                        expected_len,
                        "expanded expander primitive count must stay constant across 24 states"
                    );
                }
            }
        }
    }
}
