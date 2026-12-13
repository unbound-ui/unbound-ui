//! Win11 Fluent 2 主题令牌、专业产品预设薄纱层次与排版几何常量的回归契约测试。

use unbound_math::color::Color;
use unbound_theme::{
    AccentBrand, Palette, ProductPreset, TOKENS, ThemeKind, ThemeSet, Token, typography, win11,
};

/// 将前景色按标准源覆盖公式（Source-Over）合成到背景色上，用于评估薄纱令牌在暗色表面上的实际亮度。
fn composite_over(fg: Color, bg: Color) -> Color {
    let inv = 1.0 - fg.a;
    Color::new(
        fg.r * fg.a + bg.r * inv,
        fg.g * fg.a + bg.g * inv,
        fg.b * fg.a + bg.b * inv,
        fg.a + bg.a * inv,
    )
}

/// 校验单个调色板中的新增 Win11 语义令牌均为有限、非全透明颜色。
fn assert_new_tokens_valid(palette: &Palette, label: &str) {
    for token in [
        Token::INFO,
        Token::INFO_SOFT,
        Token::EXPANDER_CONTENT_BG,
        Token::CHROME_SURFACE,
        Token::SETTINGS_CARD_DIVIDER,
    ] {
        let color = palette.color(token);
        assert!(
            color.is_finite(),
            "{label}: token {token:?} must resolve to a finite color, got {color:?}"
        );
        assert!(
            color.a > 0.0,
            "{label}: token {token:?} must not be fully transparent (a = {})",
            color.a
        );
    }
}

#[test]
fn new_win11_tokens_are_valid_and_distinct_from_none_across_themes() {
    let new_tokens = [
        Token::INFO,
        Token::INFO_SOFT,
        Token::EXPANDER_CONTENT_BG,
        Token::CHROME_SURFACE,
        Token::SETTINGS_CARD_DIVIDER,
    ];

    // 1. 令牌 ID 与 Token::NONE 不冲突、两两唯一且已注册进全局 TOKENS 与名称表。
    for (i, &token) in new_tokens.iter().enumerate() {
        assert_ne!(
            token,
            Token::NONE,
            "new token {token:?} must not collide with Token::NONE"
        );
        assert!(
            token.raw() > 0,
            "new token {token:?} must have non-zero raw id"
        );
        assert!(
            TOKENS.contains(&token),
            "new token {token:?} must be listed in TOKENS"
        );
        for &other in &new_tokens[(i + 1)..] {
            assert_ne!(
                token, other,
                "new tokens {token:?} and {other:?} must have distinct ids"
            );
        }
    }
    assert_eq!(Token::INFO.name(), Some("INFO"));
    assert_eq!(Token::INFO_SOFT.name(), Some("INFO_SOFT"));
    assert_eq!(
        Token::EXPANDER_CONTENT_BG.name(),
        Some("EXPANDER_CONTENT_BG")
    );
    assert_eq!(Token::CHROME_SURFACE.name(), Some("CHROME_SURFACE"));
    assert_eq!(
        Token::SETTINGS_CARD_DIVIDER.name(),
        Some("SETTINGS_CARD_DIVIDER")
    );

    // 2. 在 Win11 明暗调色板、Standard 与全部专业产品预设中均解析为有效非全透明色。
    assert_new_tokens_valid(&win11::dark(), "win11::dark");
    assert_new_tokens_valid(&win11::light(), "win11::light");

    let standard = ThemeSet::standard();
    for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
        assert_new_tokens_valid(standard.palette(kind), "ThemeSet::standard");
    }

    for preset in [ProductPreset::AssetManager, ProductPreset::RenderWorkbench] {
        let set = ThemeSet::for_product(preset, AccentBrand::Blue);
        for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
            assert_new_tokens_valid(set.palette(kind), "ThemeSet::for_product");
        }
    }
}

#[test]
fn asset_manager_and_render_workbench_dark_inherit_win11_mica_and_veil_hierarchy() {
    for preset in [ProductPreset::AssetManager, ProductPreset::RenderWorkbench] {
        for &brand in &AccentBrand::ALL {
            let set = ThemeSet::for_product(preset, brand);
            let dark = set.palette(ThemeKind::Dark);

            // 导航栏背景透底（alpha == 0），使底层 Mica 云母透出。
            let nav_bg = dark.color(Token::NAV_BG);
            assert!(
                nav_bg.a.abs() < f32::EPSILON,
                "{preset:?}/{brand:?} dark NAV_BG must be transparent for Mica, got a={}",
                nav_bg.a
            );

            // 卡片背景采用半透明薄纱，而非不透明暗色实块。
            let card_bg = dark.color(Token::CARD_BG);
            assert!(
                card_bg.a > 0.0 && card_bg.a < 1.0,
                "{preset:?}/{brand:?} dark CARD_BG must be a translucent veil, got {card_bg:?}"
            );

            // 控件填充在暗色表面上合成后的亮度必须严格高于卡片背景，形成清晰层次。
            let surface = dark.color(Token::SURFACE);
            let control_fill = dark.color(Token::CONTROL_FILL);
            let card_lum = composite_over(card_bg, surface).luminance();
            let control_lum = composite_over(control_fill, surface).luminance();
            assert!(
                control_lum > card_lum,
                "{preset:?}/{brand:?} dark CONTROL_FILL composited luminance ({control_lum}) must exceed CARD_BG ({card_lum})"
            );

            // 暗色高明度强调色须搭配深色高对比度前景（ON_PRIMARY）。
            let primary = dark.color(Token::PRIMARY);
            let on_primary = dark.color(Token::ON_PRIMARY);
            assert!(
                on_primary.a > 0.99,
                "{preset:?}/{brand:?} dark ON_PRIMARY must be opaque, got a={}",
                on_primary.a
            );
            assert!(
                on_primary.luminance() < 0.05,
                "{preset:?}/{brand:?} dark ON_PRIMARY must be dark foreground, got lum={}",
                on_primary.luminance()
            );
            let contrast_ratio = (primary.luminance() + 0.05) / (on_primary.luminance() + 0.05);
            assert!(
                contrast_ratio >= 4.5,
                "{preset:?}/{brand:?} dark PRIMARY/ON_PRIMARY contrast ratio ({contrast_ratio}) must be >= 4.5"
            );
        }
    }
}

#[test]
fn standard_dark_switch_thumb_off_is_visible_on_dark_surface() {
    let standard = ThemeSet::standard();
    let dark = standard.palette(ThemeKind::Dark);
    let surface = dark.color(Token::SURFACE);
    let thumb_off = dark.color(Token::SWITCH_THUMB_OFF);

    // 回归护栏：暗色关闭态开关旋钮不得退回低亮度黑底黑钮。
    assert!(
        thumb_off.a >= 0.5,
        "standard dark SWITCH_THUMB_OFF must have visible alpha, got {}",
        thumb_off.a
    );
    let composited = composite_over(thumb_off, surface);
    assert!(
        composited.luminance() > surface.luminance() + 0.3,
        "standard dark SWITCH_THUMB_OFF composited luminance ({}) must stand out against SURFACE ({})",
        composited.luminance(),
        surface.luminance()
    );
}

#[test]
#[expect(deprecated)]
fn win11_typography_geometry_and_font_size_constants_match_spec() {
    assert!(
        (typography::geometry::SETTINGS_SIDEBAR_PADDING_X - 12.0).abs() < f32::EPSILON,
        "SETTINGS_SIDEBAR_PADDING_X must be 12.0"
    );
    assert!(
        (typography::geometry::SETTINGS_CARD_STACK_GAP - 3.0).abs() < f32::EPSILON,
        "SETTINGS_CARD_STACK_GAP must be 3.0 (Phase 1 measured)"
    );
    assert!(
        (typography::geometry::SETTINGS_SECTION_GAP - 32.0).abs() < f32::EPSILON,
        "SETTINGS_SECTION_GAP must be 32.0 (Phase 1 measured)"
    );
    assert!(
        (typography::geometry::SETTINGS_ROW_TEXT_INSET - 59.0).abs() < f32::EPSILON,
        "SETTINGS_ROW_TEXT_INSET must be 59.0 (Phase 1 measured)"
    );
    assert!(
        (typography::geometry::SETTINGS_ICONLESS_TEXT_INSET - 17.0).abs() < f32::EPSILON,
        "SETTINGS_ICONLESS_TEXT_INSET must be 17.0 (Phase 1 measured)"
    );
    assert!(
        (typography::geometry::OVERLAY_RADIUS - 8.0).abs() < f32::EPSILON,
        "OVERLAY_RADIUS must be 8.0"
    );
    assert!(
        (typography::geometry::CONTROL_RADIUS - 4.0).abs() < f32::EPSILON,
        "CONTROL_RADIUS must be 4.0"
    );

    assert!(
        (typography::font_size::BODY_STRONG - 14.0).abs() < f32::EPSILON,
        "BODY_STRONG must be 14.0"
    );
    assert!(
        (typography::font_size::TITLE - 28.0).abs() < f32::EPSILON,
        "TITLE must be 28.0"
    );
    assert!(
        (typography::font_size::DISPLAY - 68.0).abs() < f32::EPSILON,
        "DISPLAY must be 68.0"
    );

    // 字号阶梯单调递增关系校验。
    const {
        assert!(typography::font_size::CAPTION < typography::font_size::BODY);
        assert!(typography::font_size::BODY_STRONG < typography::font_size::SECTION_TITLE);
        assert!(typography::font_size::SECTION_TITLE < typography::font_size::SUBTITLE);
        assert!(typography::font_size::SUBTITLE < typography::font_size::TITLE);
        assert!(typography::font_size::TITLE < typography::font_size::DISPLAY);
    }
    assert!(
        (typography::font_size::BODY_STRONG - typography::font_size::BODY).abs() < f32::EPSILON
    );
    assert!(
        (typography::font_size::TITLE - typography::font_size::PAGE_TITLE).abs() < f32::EPSILON
    );
}

#[test]
fn settings_card_divider_hits_calibrated_targets_across_all_themes_and_presets() {
    let to_srgb8 = |v: f32| {
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (s.clamp(0.0, 1.0) * 255.0).round()
    };

    for preset in [
        ProductPreset::Win11,
        ProductPreset::Standard,
        ProductPreset::AssetManager,
        ProductPreset::RenderWorkbench,
    ] {
        let set = ThemeSet::for_product(preset, AccentBrand::Blue);

        // Dark（不透明卡片/展开体底板与透明 Mica 档位）均命中 #1D1D1D (29)
        let dark = set.palette(ThemeKind::Dark);
        let dark_surface = dark.color(Token::SURFACE);
        let dark_card = composite_over(dark.color(Token::CARD_BG), dark_surface);
        let dark_exp = composite_over(dark.color(Token::EXPANDER_CONTENT_BG), dark_surface);
        let dark_div = dark.color(Token::SETTINGS_CARD_DIVIDER);
        assert!((to_srgb8(composite_over(dark_div, dark_card).r) - 29.0).abs() <= 1.0);
        assert!((to_srgb8(composite_over(dark_div, dark_exp).r) - 29.0).abs() <= 1.0);

        let mica = dark.with_transparent_mica_calibration(true);
        let mica_div = mica.color(Token::SETTINGS_CARD_DIVIDER);
        assert!(
            (to_srgb8(composite_over(mica_div, dark_surface).r) - 29.0).abs() <= 1.0,
            "{preset:?} Mica dark SETTINGS_CARD_DIVIDER must hit #1D1D1D"
        );

        // Light 命中 #E5E5E5 (229)
        let light = set.palette(ThemeKind::Light);
        let light_surface = light.color(Token::SURFACE);
        let light_card = composite_over(light.color(Token::CARD_BG), light_surface);
        let light_div = light.color(Token::SETTINGS_CARD_DIVIDER);
        assert!(
            (to_srgb8(composite_over(light_div, light_card).r) - 229.0).abs() <= 1.0,
            "{preset:?} light SETTINGS_CARD_DIVIDER must hit #E5E5E5"
        );

        // HighContrast 保持不透明高对比可见
        let hc = set.palette(ThemeKind::HighContrast);
        let hc_div = hc.color(Token::SETTINGS_CARD_DIVIDER);
        assert_eq!(hc_div, Color::WHITE);
    }
}
