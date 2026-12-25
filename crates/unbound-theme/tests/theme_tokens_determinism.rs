//! 主题令牌与确定性样式级联无头测试套件。
//!
//! 覆盖四个核心维度：
//! 1. 亮/暗/高对比度主题切换往返逐比特一致性（含零重排、零实例重传不变量）；
//! 2. 四层级样式级联（`Base -> Theme -> Variant -> Override`）优先级、全排列插入顺序无关性与无损回退；
//! 3. 畸形与极端令牌输入（`NaN`、`±Inf`、极大值、负值、越界透明度、`-0.0`）零 panic 清洗；
//! 4. 双跑独立执行逐比特（bit-exact）确定性断言。

use std::collections::BTreeMap;

use unbound_anim::MotionPolicy;
use unbound_math::color::Color;
use unbound_theme::{
    AccentBrand, BackgroundSettings, CornerContext, CornerOverride, CornerPreset,
    CornerRadiusScale, CornerRole, CornerSettings, FontSettings, LUT_BYTES, MAX_FONT_SIZE_PX,
    MAX_RADIUS_PX, MAX_SPACING_PX, MAX_TOKENS, MIN_FONT_SIZE_PX, OutlineSettings, Palette,
    ProductPreset, StyleCascade, StyleLayer, StyleTokenLayer, ThemeKind, ThemeLut, ThemeSet,
    ThemeState, ThemeTransition, Token, ZoomLayers, interpolate_color_oklab,
    sanitize_font_size_token, sanitize_opacity_token, sanitize_radius_token,
    sanitize_spacing_token, sanitize_token_color, snap_ui_scale,
};

/// 构造包含四层级差异化令牌的测试级联配置。
fn sample_layers() -> [(StyleLayer, StyleTokenLayer); 4] {
    let base = StyleTokenLayer::new()
        .with_color(Token::PRIMARY, Color::from_srgb8(30, 90, 200, 255))
        .with_color(Token::SURFACE, Color::from_srgb8(245, 246, 248, 255))
        .with_color(Token::custom(0), Color::from_srgb8(10, 20, 30, 255))
        .with_opacity(0.95)
        .with_spacing(12.0)
        .with_corner_radius(4.0)
        .with_font_size(14.0);

    let theme = StyleTokenLayer::new()
        .with_color(Token::PRIMARY, Color::from_srgb8(0, 120, 212, 255))
        .with_color(Token::ACCENT, Color::from_srgb8(96, 205, 255, 255))
        .with_opacity(0.90)
        .with_spacing(16.0);

    let variant = StyleTokenLayer::new()
        .with_color(Token::PRIMARY, Color::from_srgb8(16, 124, 16, 255))
        .with_corner_radius(8.0)
        .with_font_size(16.0);

    let override_layer = StyleTokenLayer::new()
        .with_color(Token::custom(0), Color::from_srgb8(220, 40, 80, 255))
        .with_opacity(0.85);

    [
        (StyleLayer::Base, base),
        (StyleLayer::Theme, theme),
        (StyleLayer::Variant, variant),
        (StyleLayer::Override, override_layer),
    ]
}

#[test]
fn light_dark_high_contrast_roundtrip_is_bit_identical() {
    for preset in [
        ProductPreset::Win11,
        ProductPreset::Standard,
        ProductPreset::AssetManager,
        ProductPreset::RenderWorkbench,
    ] {
        for accent in [
            AccentBrand::Blue,
            AccentBrand::Emerald,
            AccentBrand::Crimson,
        ] {
            let set = ThemeSet::for_product(preset, accent);
            let mut state = ThemeState::new(set, ThemeKind::Light);
            let initial_light_bytes = state.lut().bytes().to_vec();
            assert_eq!(initial_light_bytes.len(), LUT_BYTES);
            assert_eq!(state.lut().color(Token::NONE), Color::TRANSPARENT);

            // Light -> Dark
            let to_dark = state.switch(ThemeKind::Dark);
            assert!(to_dark.changed);
            assert!(!to_dark.relayout_required);
            assert!(!to_dark.instance_reupload_required);
            assert_eq!(to_dark.bytes_uploaded as usize, LUT_BYTES);
            let dark_bytes = state.lut().bytes().to_vec();
            assert_ne!(initial_light_bytes, dark_bytes);

            // Dark -> HighContrast -> Dark -> Light
            let to_hc = state.switch(ThemeKind::HighContrast);
            assert!(to_hc.changed);
            assert!(!to_hc.relayout_required);
            assert!(!to_hc.instance_reupload_required);
            let hc_bytes = state.lut().bytes().to_vec();

            let back_dark = state.switch(ThemeKind::Dark);
            assert!(back_dark.changed);
            assert_eq!(state.lut().bytes(), dark_bytes.as_slice());

            let back_light = state.switch(ThemeKind::Light);
            assert!(back_light.changed);
            assert_eq!(state.lut().bytes(), initial_light_bytes.as_slice());

            // 重复切回当前主题为零上传无副作用
            let noop = state.switch(ThemeKind::Light);
            assert!(!noop.changed);
            assert_eq!(noop.bytes_uploaded, 0);
            assert_eq!(state.lut().bytes(), initial_light_bytes.as_slice());

            // 再次切到高对比度必须逐比特一致
            let again_hc = state.switch(ThemeKind::HighContrast);
            assert!(again_hc.changed);
            assert_eq!(state.lut().bytes(), hc_bytes.as_slice());
        }
    }
}

#[test]
fn theme_transition_roundtrip_converges_to_exact_target_lut() {
    let set = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
    let light_lut = ThemeLut::from_palette(set.palette(ThemeKind::Light));
    let dark_lut = ThemeLut::from_palette(set.palette(ThemeKind::Dark));

    let policy = MotionPolicy::normal();
    let mut transition = ThemeTransition::new(set.palette(ThemeKind::Light));
    assert_eq!(transition.lut().bytes(), light_lut.bytes());

    assert!(transition.begin(set.palette(ThemeKind::Dark), 0.0, 0.24));
    assert!(transition.advance_with_policy(0.12, policy));
    assert!(transition.is_active());
    assert!(!transition.advance_with_policy(0.30, policy));
    assert!(!transition.is_active());
    assert_eq!(transition.lut().bytes(), dark_lut.bytes());

    // 反向切回浅色并推进至完成，必须与初始浅色 LUT 逐比特一致
    assert!(transition.begin(set.palette(ThemeKind::Light), 1.0, 0.24));
    assert!(!transition.advance_with_policy(1.30, policy));
    assert!(!transition.is_active());
    assert_eq!(transition.lut().bytes(), light_lut.bytes());
}

#[test]
fn style_cascade_enforces_strict_precedence_and_lossless_rollback() {
    let set = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
    let base_palette = set.palette(ThemeKind::Dark);
    let [(_, base), (_, theme), (_, variant), (_, override_layer)] = sample_layers();

    let mut cascade = StyleCascade::new();
    cascade.set_layer(StyleLayer::Base, base);
    let r_base = cascade.resolve(base_palette);
    assert_eq!(
        r_base.palette.color(Token::PRIMARY),
        Color::from_srgb8(30, 90, 200, 255)
    );
    assert_eq!(r_base.opacity, 0.95);
    assert_eq!(r_base.spacing, 12.0);
    assert_eq!(r_base.corner_radius, 4.0);
    assert_eq!(r_base.font_size, 14.0);

    cascade.set_layer(StyleLayer::Theme, theme);
    let r_theme = cascade.resolve(base_palette);
    assert_eq!(
        r_theme.palette.color(Token::PRIMARY),
        Color::from_srgb8(0, 120, 212, 255)
    );
    assert_eq!(r_theme.opacity, 0.90);
    assert_eq!(r_theme.spacing, 16.0);
    assert_eq!(r_theme.corner_radius, 4.0);

    cascade.set_layer(StyleLayer::Variant, variant);
    let r_variant = cascade.resolve(base_palette);
    assert_eq!(
        r_variant.palette.color(Token::PRIMARY),
        Color::from_srgb8(16, 124, 16, 255)
    );
    assert_eq!(r_variant.corner_radius, 8.0);
    assert_eq!(r_variant.font_size, 16.0);
    assert_eq!(r_variant.opacity, 0.90);

    cascade.set_layer(StyleLayer::Override, override_layer);
    let r_override = cascade.resolve(base_palette);
    assert_eq!(
        r_override.palette.color(Token::custom(0)),
        Color::from_srgb8(220, 40, 80, 255)
    );
    assert_eq!(r_override.opacity, 0.85);
    // Override 未覆写的字段仍继承 Variant 与 Theme
    assert_eq!(
        r_override.palette.color(Token::PRIMARY),
        Color::from_srgb8(16, 124, 16, 255)
    );
    assert_eq!(r_override.spacing, 16.0);
    assert_eq!(r_override.corner_radius, 8.0);
    assert_eq!(r_override.font_size, 16.0);

    // 无损回退：逐层移除 Override -> Variant -> Theme 后必须精确还原下层快照
    assert!(cascade.clear_layer(StyleLayer::Override).is_some());
    assert_eq!(
        cascade.resolve(base_palette).fingerprint_bytes(),
        r_variant.fingerprint_bytes()
    );

    assert!(cascade.clear_layer(StyleLayer::Variant).is_some());
    assert_eq!(
        cascade.resolve(base_palette).fingerprint_bytes(),
        r_theme.fingerprint_bytes()
    );

    assert!(cascade.clear_layer(StyleLayer::Theme).is_some());
    assert_eq!(
        cascade.resolve(base_palette).fingerprint_bytes(),
        r_base.fingerprint_bytes()
    );
}

#[test]
fn style_cascade_is_independent_of_all_24_insertion_permutations() {
    let set = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Indigo);
    let base_palette = set.palette(ThemeKind::Light);
    let layers = sample_layers();

    // 生成 0..4 的全部 24 种排列
    let permutations: [[usize; 4]; 24] = [
        [0, 1, 2, 3],
        [0, 1, 3, 2],
        [0, 2, 1, 3],
        [0, 2, 3, 1],
        [0, 3, 1, 2],
        [0, 3, 2, 1],
        [1, 0, 2, 3],
        [1, 0, 3, 2],
        [1, 2, 0, 3],
        [1, 2, 3, 0],
        [1, 3, 0, 2],
        [1, 3, 2, 0],
        [2, 0, 1, 3],
        [2, 0, 3, 1],
        [2, 1, 0, 3],
        [2, 1, 3, 0],
        [2, 3, 0, 1],
        [2, 3, 1, 0],
        [3, 0, 1, 2],
        [3, 0, 2, 1],
        [3, 1, 0, 2],
        [3, 1, 2, 0],
        [3, 2, 0, 1],
        [3, 2, 1, 0],
    ];

    let mut reference: Option<Vec<u8>> = None;
    for perm in permutations {
        let mut cascade = StyleCascade::new();
        for idx in perm {
            let (layer, ref tokens) = layers[idx];
            cascade.set_layer(layer, tokens.clone());
        }
        let fingerprint = cascade.resolve(base_palette).fingerprint_bytes();
        match &reference {
            None => reference = Some(fingerprint),
            Some(expected) => assert_eq!(
                &fingerprint, expected,
                "insertion permutation {perm:?} diverged from canonical order"
            ),
        }
    }
}

#[test]
fn malformed_and_extreme_token_inputs_sanitize_without_panic() {
    // 1. 颜色与透明度通道清洗（含 NaN / ±Inf / 负值 / 极大值 / -0.0 / Token::NONE 防篡改）
    let dirty_colors = [
        Color::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN),
        Color::new(-1.5, -0.0, 1e30, 5.0),
        Color::new(f32::MAX, 0.5, -100.0, -0.25),
        Color::new(0.2, 0.4, 0.6, f32::INFINITY),
        Color::new(0.2, 0.4, 0.6, f32::NEG_INFINITY),
    ];
    for c in dirty_colors {
        let clean = sanitize_token_color(c);
        assert!(clean.r.is_finite() && (0.0..=65504.0).contains(&clean.r));
        assert!(clean.g.is_finite() && (0.0..=65504.0).contains(&clean.g));
        assert!(clean.b.is_finite() && (0.0..=65504.0).contains(&clean.b));
        assert!(clean.a.is_finite() && (0.0..=1.0).contains(&clean.a));
    }
    let neg_zero = sanitize_token_color(Color::new(-0.0, -0.0, -0.0, -0.0));
    assert_eq!(neg_zero.r.to_bits(), 0.0_f32.to_bits());
    assert_eq!(neg_zero.a.to_bits(), 0.0_f32.to_bits());

    let mut palette = Palette::new(
        ThemeKind::Dark,
        &[
            (Token::NONE, Color::WHITE),
            (
                Token::PRIMARY,
                Color::new(f32::NAN, -5.0, f32::INFINITY, 2.5),
            ),
            (Token::custom(7), Color::new(1e30, 0.25, -0.0, -3.0)),
        ],
    );
    palette.set_color(Token::NONE, Color::new(1.0, 0.0, 0.0, 1.0));
    palette.set_custom_color(
        8,
        Color::new(f32::NEG_INFINITY, 0.5, f32::NAN, f32::INFINITY),
    );

    assert_eq!(palette.color(Token::NONE), Color::TRANSPARENT);
    let lut = ThemeLut::from_palette(&palette);
    assert_eq!(lut.entries().len(), MAX_TOKENS);
    assert_eq!(lut.bytes().len(), LUT_BYTES);
    assert_eq!(lut.color(Token::NONE), Color::TRANSPARENT);
    for idx in 0..MAX_TOKENS {
        let decoded = lut.color(Token::new(idx as u16));
        assert!(decoded.r.is_finite() && decoded.r >= 0.0);
        assert!(decoded.g.is_finite() && decoded.g >= 0.0);
        assert!(decoded.b.is_finite() && decoded.b >= 0.0);
        assert!(decoded.a.is_finite() && (0.0..=1.0).contains(&decoded.a));
    }

    // 2. 标量令牌边界归一化与非有限值拦截
    assert_eq!(sanitize_opacity_token(f32::NAN), None);
    assert_eq!(sanitize_opacity_token(f32::INFINITY), None);
    assert_eq!(sanitize_opacity_token(-0.5), Some(0.0));
    assert_eq!(sanitize_opacity_token(2.0), Some(1.0));

    assert_eq!(sanitize_spacing_token(f32::NAN), None);
    assert_eq!(sanitize_spacing_token(-12.0), Some(0.0));
    assert_eq!(sanitize_spacing_token(1e30), Some(MAX_SPACING_PX));

    assert_eq!(sanitize_radius_token(f32::NEG_INFINITY), None);
    assert_eq!(sanitize_radius_token(-8.0), Some(0.0));
    assert_eq!(sanitize_radius_token(f32::MAX), Some(MAX_RADIUS_PX));

    assert_eq!(sanitize_font_size_token(f32::NAN), None);
    assert_eq!(sanitize_font_size_token(0.0), None);
    assert_eq!(sanitize_font_size_token(-14.0), None);
    assert_eq!(sanitize_font_size_token(0.1), Some(MIN_FONT_SIZE_PX));
    assert_eq!(sanitize_font_size_token(10_000.0), Some(MAX_FONT_SIZE_PX));

    // 3. 级联中高层注入畸形浮点时，非有限值安全回退下层，负值/超大值按边界钳制
    let set = ThemeSet::default_set();
    let base_palette = set.palette(ThemeKind::Light);
    let cascade = StyleCascade::new()
        .with_layer(
            StyleLayer::Base,
            StyleTokenLayer::new()
                .with_opacity(0.8)
                .with_spacing(10.0)
                .with_corner_radius(6.0)
                .with_font_size(14.0),
        )
        .with_layer(
            StyleLayer::Override,
            StyleTokenLayer::new()
                .with_color(Token::NONE, Color::WHITE)
                .with_color(Token::PRIMARY, Color::new(f32::NAN, -1.0, 0.5, 4.0))
                .with_opacity(f32::NAN)
                .with_spacing(-20.0)
                .with_corner_radius(f32::INFINITY)
                .with_font_size(-12.0),
        );
    let resolved = cascade.resolve(base_palette);
    assert_eq!(resolved.palette.color(Token::NONE), Color::TRANSPARENT);
    assert_eq!(
        resolved.palette.color(Token::PRIMARY),
        Color::new(0.0, 0.0, 0.5, 1.0)
    );
    assert_eq!(resolved.opacity, 0.8);
    assert_eq!(resolved.spacing, 0.0);
    assert_eq!(resolved.corner_radius, 6.0);
    assert_eq!(resolved.font_size, 14.0);

    // 4. 其余主题子系统（圆角/外框/字号缩放/背景透明度/缩放层/颜色插值）零 panic 清洗
    let corner_ctx = CornerContext::new(CornerSettings {
        preset: CornerPreset::Custom,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: f32::NAN,
    });
    let resolved_corner = corner_ctx.resolve_override(
        CornerRole::Card,
        CornerOverride::Custom {
            radii: [f32::NAN, f32::INFINITY, -10.0, 12.0],
            corner_n: Some(f32::NEG_INFINITY),
        },
    );
    assert_eq!(resolved_corner.radii, [0.0, 0.0, 0.0, 12.0]);
    assert!(resolved_corner.corner_n.is_finite());

    let outline = OutlineSettings {
        primary_width: f32::NAN,
        outset_gap: -99.0,
    }
    .metrics();
    assert!(outline.selection_outline_width.is_finite());
    assert!(outline.outset_gap.is_finite() && outline.outset_gap >= 0.0);

    let font = FontSettings {
        font_scale: f32::INFINITY,
        ..FontSettings::default()
    };
    assert_eq!(font.clamped_scale(), 1.0);

    let bg = BackgroundSettings {
        opacity: f32::NAN,
        scrim_strength: -2.0,
        blur_strength: 99.0,
        ..BackgroundSettings::default()
    };
    assert_eq!(bg.clamped_opacity(), 1.0);
    assert_eq!(bg.clamped_scrim_strength(), 0.0);
    assert_eq!(bg.clamped_blur_strength(), 1.0);

    let zoom = ZoomLayers::new(f32::NAN, -1.0, f32::INFINITY);
    assert_eq!(zoom.ui_scale(), 1.0);
    assert_eq!(zoom.canvas_scale(), 1.0);
    assert_eq!(snap_ui_scale(f32::NAN), 1.0);
    assert_eq!(snap_ui_scale(f32::NEG_INFINITY), 1.0);

    let interp = interpolate_color_oklab(
        Color::new(f32::NAN, -2.0, 0.5, 2.0),
        Color::new(0.2, f32::INFINITY, 0.8, -1.0),
        f32::NAN,
    );
    assert!(interp.r.is_finite() && interp.r >= 0.0);
    assert!(interp.g.is_finite() && interp.g >= 0.0);
    assert!(interp.b.is_finite() && interp.b >= 0.0);
    assert!(interp.a.is_finite() && (0.0..=1.0).contains(&interp.a));
}

#[test]
fn dual_run_theme_and_cascade_pipeline_is_bit_exact() {
    fn run_pipeline() -> BTreeMap<String, Vec<u8>> {
        let mut snapshots = BTreeMap::new();
        let layers = sample_layers();

        for preset in [ProductPreset::Win11, ProductPreset::Standard] {
            for accent in [AccentBrand::Blue, AccentBrand::Teal, AccentBrand::Amber] {
                let set = ThemeSet::for_product(preset, accent);
                let mut state = ThemeState::new(set, ThemeKind::Light);

                for kind in ThemeKind::ALL {
                    let _ = state.switch(kind);
                    let mut cascade = StyleCascade::new();
                    for (layer, tokens) in &layers {
                        cascade.set_layer(*layer, tokens.clone());
                    }
                    let resolved = cascade.resolve(state.active_palette());
                    let key = format!("{preset:?}:{accent:?}:{}", kind.name());
                    snapshots.insert(key, resolved.fingerprint_bytes());
                }
            }
        }
        snapshots
    }

    let run_a = run_pipeline();
    let run_b = run_pipeline();
    assert_eq!(run_a.len(), 18);
    assert_eq!(run_a, run_b);
}
