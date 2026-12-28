use unbound_math::color::{Color, Oklch};

use crate::{FloatingTintPreset, Palette, ThemeKind, ThemeSet, Token, apply_floating_glass_tokens};

pub const CANONICAL_SCALE_STEPS: [f32; 9] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0, 3.5];

#[must_use]
pub fn snap_ui_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return 1.0;
    }
    let mut best = 1.0;
    let mut best_diff = f32::INFINITY;
    for step in CANONICAL_SCALE_STEPS {
        let diff = (scale - step).abs();
        if diff < best_diff {
            best_diff = diff;
            best = step;
        }
    }
    best
}

#[must_use]
pub fn step_ui_scale(current: f32, delta: i32) -> f32 {
    if delta == 0 {
        return 1.0;
    }
    let snapped = snap_ui_scale(current);
    let idx = CANONICAL_SCALE_STEPS
        .iter()
        .position(|&s| (s - snapped).abs() < 1e-4)
        .unwrap_or(0);
    let next_idx = (idx as i32 + delta.signum()).clamp(0, (CANONICAL_SCALE_STEPS.len() - 1) as i32);
    CANONICAL_SCALE_STEPS[next_idx as usize]
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProductPreset {
    #[default]
    Win11,
    Standard,
    AssetManager,
    RenderWorkbench,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccentBrand {
    #[default]
    Blue,
    Indigo,
    Violet,
    Emerald,
    Teal,
    Amber,
    Rose,
    Crimson,
    Cyan,
    Slate,
}

impl AccentBrand {
    pub const ALL: [Self; 10] = [
        Self::Blue,
        Self::Indigo,
        Self::Violet,
        Self::Emerald,
        Self::Teal,
        Self::Amber,
        Self::Rose,
        Self::Crimson,
        Self::Cyan,
        Self::Slate,
    ];

    #[must_use]
    pub const fn oklch_hue_chroma(self) -> (f32, f32) {
        match self {
            Self::Blue => (255.0, 0.17),
            Self::Indigo => (275.0, 0.18),
            Self::Violet => (298.0, 0.18),
            Self::Emerald => (155.0, 0.16),
            Self::Teal => (190.0, 0.14),
            Self::Amber => (75.0, 0.16),
            Self::Rose => (12.0, 0.18),
            Self::Crimson => (25.0, 0.19),
            Self::Cyan => (218.0, 0.15),
            Self::Slate => (250.0, 0.05),
        }
    }

    #[must_use]
    pub fn light_ramp(self) -> (Color, Color, Color, Color) {
        let (h, c) = self.oklch_hue_chroma();
        let primary = Oklch::new(0.56, c, h, 1.0).to_linear();
        let hover = Oklch::new(0.62, c, h, 1.0).to_linear();
        let pressed = Oklch::new(0.49, c, h, 1.0).to_linear();
        let soft = Oklch::new(0.94, (c * 0.25).min(0.05), h, 1.0).to_linear();
        (primary, hover, pressed, soft)
    }

    #[must_use]
    pub fn dark_ramp(self) -> (Color, Color, Color, Color) {
        let (h, c) = self.oklch_hue_chroma();
        let primary = Oklch::new(0.68, c, h, 1.0).to_linear();
        let hover = Oklch::new(0.74, c, h, 1.0).to_linear();
        let pressed = Oklch::new(0.60, c, h, 1.0).to_linear();
        let soft = Oklch::new(0.28, (c * 0.45).min(0.08), h, 1.0).to_linear();
        (primary, hover, pressed, soft)
    }
}

impl ThemeSet {
    #[must_use]
    pub fn for_product(preset: ProductPreset, accent: AccentBrand) -> Self {
        let standard = Self::standard_ref();
        let uses_win11_base = matches!(
            preset,
            ProductPreset::Win11 | ProductPreset::AssetManager | ProductPreset::RenderWorkbench
        );
        let mut light_palette = if uses_win11_base {
            crate::win11::light_ref().clone()
        } else {
            standard.palette(ThemeKind::Light).clone()
        };
        let mut dark_palette = if uses_win11_base {
            crate::win11::dark_ref().clone()
        } else {
            standard.palette(ThemeKind::Dark).clone()
        };

        let mut high_contrast_palette = standard.palette(ThemeKind::HighContrast).clone();
        apply_floating_glass_tokens(&mut light_palette, FloatingTintPreset::default());
        apply_floating_glass_tokens(&mut dark_palette, FloatingTintPreset::default());
        apply_floating_glass_tokens(&mut high_contrast_palette, FloatingTintPreset::default());

        let native_accent = uses_win11_base && accent == crate::AccentBrand::Blue;
        if !native_accent {
            let (lp, lh, lpr, lsoft, lon) = if uses_win11_base {
                crate::win11::accent_ramp(accent, false)
            } else {
                let (p, h, pr, soft) = accent.light_ramp();
                (p, h, pr, soft, Color::WHITE)
            };
            let (dp, dh, dpr, dsoft, don) = if uses_win11_base {
                crate::win11::accent_ramp(accent, true)
            } else {
                let (p, h, pr, soft) = accent.dark_ramp();
                (p, h, pr, soft, Color::WHITE)
            };
            for (palette, dark_mode, (p, h, pr, soft, on)) in [
                (&mut light_palette, false, (lp, lh, lpr, lsoft, lon)),
                (&mut dark_palette, true, (dp, dh, dpr, dsoft, don)),
            ] {
                palette.set_color(Token::PRIMARY, p);
                palette.set_color(Token::PRIMARY_HOVER, h);
                palette.set_color(Token::PRIMARY_PRESSED, pr);
                palette.set_color(Token::PRIMARY_SOFT, soft);
                palette.set_color(Token::SELECTION, p.with_alpha(0.22));
                palette.set_color(Token::INDETERMINATE_FILL, p);
                palette.set_color(Token::PREEDIT_UNDERLINE, p);
                palette.set_color(Token::ICON_ACCENT, p);
                palette.set_color(Token::ICON_ACCENT_SOFT, p.with_alpha(0.26));
                palette.set_color(
                    Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
                    p.with_alpha(if dark_mode { 0.26 } else { 0.15 }),
                );
                palette.set_color(
                    Token::TAB_ACTIVE_BORDER_ACCENT_SOFT,
                    p.with_alpha(if dark_mode { 0.44 } else { 0.34 }),
                );
                if uses_win11_base {
                    palette.set_color(Token::ON_PRIMARY, on);
                }
            }
        }

        for (idx, brand) in crate::AccentBrand::ALL.iter().enumerate() {
            let light = if uses_win11_base {
                crate::win11::accent_ramp(*brand, false).0
            } else {
                brand.light_ramp().0
            };
            let dark = if uses_win11_base {
                crate::win11::accent_ramp(*brand, true).0
            } else {
                brand.dark_ramp().0
            };
            let swatch = Token::accent_swatch(idx);
            light_palette.set_color(swatch, light);
            dark_palette.set_color(swatch, dark);
            high_contrast_palette.set_color(swatch, light);
        }

        match preset {
            ProductPreset::Win11 | ProductPreset::Standard => {}
            ProductPreset::AssetManager => {
                dark_palette.set_color(Token::SURFACE_SUNKEN, Color::from_srgb8(18, 18, 20, 255));
                dark_palette.set_color(Token::CANVAS_BACKDROP, Color::from_srgb8(15, 15, 17, 255));
            }
            ProductPreset::RenderWorkbench => {
                dark_palette.set_color(Token::SURFACE_SUNKEN, Color::from_srgb8(18, 19, 23, 255));
                dark_palette.set_color(Token::CANVAS_BACKDROP, Color::from_srgb8(16, 17, 21, 255));
            }
        }

        Self::from_palettes(light_palette, dark_palette, high_contrast_palette)
    }

    fn apply_accent_ramp_in_place(
        palette: &mut Palette,
        dark_mode: bool,
        ramp: (Color, Color, Color, Color, Color),
    ) {
        let (p, h, pr, soft, on) = ramp;
        palette.set_color(Token::PRIMARY, p);
        palette.set_color(Token::ON_PRIMARY, on);
        palette.set_color(Token::PRIMARY_HOVER, h);
        palette.set_color(Token::PRIMARY_PRESSED, pr);
        palette.set_color(Token::PRIMARY_SOFT, soft);
        palette.set_color(Token::ACCENT, p);
        palette.set_color(Token::ON_ACCENT, on);
        palette.set_color(Token::ACCENT_SOFT, soft);
        palette.set_color(Token::SELECTION, p.with_alpha(0.22));
        palette.set_color(Token::INDETERMINATE_FILL, p);
        palette.set_color(Token::PREEDIT_UNDERLINE, p);
        palette.set_color(Token::ICON_ACCENT, p);
        palette.set_color(Token::ICON_ACCENT_SOFT, p.with_alpha(0.26));
        palette.set_color(
            Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
            p.with_alpha(if dark_mode { 0.26 } else { 0.15 }),
        );
        palette.set_color(
            Token::TAB_ACTIVE_BORDER_ACCENT_SOFT,
            p.with_alpha(if dark_mode { 0.44 } else { 0.34 }),
        );
    }

    #[must_use]
    pub fn with_floating_tint_preset(mut self, preset: FloatingTintPreset) -> Self {
        apply_floating_glass_tokens(&mut self.light, preset);
        apply_floating_glass_tokens(&mut self.dark, preset);
        apply_floating_glass_tokens(&mut self.high_contrast, preset);
        self
    }

    #[must_use]
    pub fn with_system_accent(mut self, accent_color: Color) -> Self {
        Self::apply_accent_ramp_in_place(
            &mut self.light,
            false,
            crate::win11::accent_ramp_from_color(accent_color, false),
        );
        Self::apply_accent_ramp_in_place(
            &mut self.dark,
            true,
            crate::win11::accent_ramp_from_color(accent_color, true),
        );
        self
    }

    #[must_use]
    pub fn with_win11_accent_palette(
        mut self,
        accent_palette: crate::win11::Win11AccentPalette,
    ) -> Self {
        Self::apply_accent_ramp_in_place(
            &mut self.light,
            false,
            crate::win11::accent_ramp_from_palette(accent_palette, false),
        );
        Self::apply_accent_ramp_in_place(
            &mut self.dark,
            true,
            crate::win11::accent_ramp_from_palette(accent_palette, true),
        );
        self
    }

    #[must_use]
    pub fn for_product_with_system_accent(
        preset: ProductPreset,
        accent: AccentBrand,
        system_accent: Option<Color>,
    ) -> Self {
        let base = Self::for_product(preset, accent);
        match system_accent {
            Some(color) => base.with_system_accent(color),
            None => base,
        }
    }

    #[must_use]
    pub fn for_product_with_win11_accent_palette(
        preset: ProductPreset,
        accent: AccentBrand,
        accent_palette: Option<crate::win11::Win11AccentPalette>,
    ) -> Self {
        let base = Self::for_product(preset, accent);
        match accent_palette {
            Some(pal) => base.with_win11_accent_palette(pal),
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThemeLut;

    #[test]
    fn canonical_scale_steps_snap_and_step_cleanly() {
        assert_eq!(CANONICAL_SCALE_STEPS.len(), 9);
        assert_eq!(CANONICAL_SCALE_STEPS[0], 1.0);
        assert_eq!(CANONICAL_SCALE_STEPS[8], 3.5);
        assert_eq!(snap_ui_scale(0.25), 1.0);
        assert_eq!(snap_ui_scale(0.75), 1.0);
        assert_eq!(snap_ui_scale(1.02), 1.0);
        assert_eq!(snap_ui_scale(1.48), 1.5);
        assert_eq!(snap_ui_scale(2.48), 2.5);
        assert_eq!(snap_ui_scale(4.0), 3.5);
        assert_eq!(step_ui_scale(1.0, 1), 1.25);
        assert_eq!(step_ui_scale(1.0, -1), 1.0);
        assert_eq!(step_ui_scale(2.0, 1), 2.25);
        assert_eq!(step_ui_scale(2.5, 1), 3.0);
        assert_eq!(step_ui_scale(3.0, 1), 3.5);
        assert_eq!(step_ui_scale(3.5, 1), 3.5);
        assert_eq!(step_ui_scale(1.5, 0), 1.0);
    }

    #[test]
    fn all_ten_oklch_accents_and_product_presets_produce_valid_4kib_luts() {
        const TRANSPARENT_BY_DESIGN: [Token; 2] = [Token::HEADER_BG, Token::NAV_BG];
        for preset in [
            ProductPreset::Win11,
            ProductPreset::Standard,
            ProductPreset::AssetManager,
            ProductPreset::RenderWorkbench,
        ] {
            for accent in AccentBrand::ALL {
                let set = ThemeSet::for_product(preset, accent);
                for kind in ThemeKind::ALL {
                    let lut = ThemeLut::from_palette(set.palette(kind));
                    assert_eq!(lut.bytes().len(), 4096);
                    for token in crate::TOKENS {
                        let c = lut.color(token);
                        assert!(c.is_finite());
                        if TRANSPARENT_BY_DESIGN.contains(&token) {
                            continue;
                        }
                        if kind == ThemeKind::HighContrast && token == Token::SURFACE_TOP_HIGHLIGHT
                        {
                            assert_eq!(
                                c.a, 0.0,
                                "SURFACE_TOP_HIGHLIGHT must be transparent in HighContrast"
                            );
                            continue;
                        }
                        assert!(c.a > 0.0, "token {:?} transparent in {:?}", token, kind);
                    }
                }
            }
        }
    }

    #[test]
    fn asset_manager_interaction_tokens_match_win11_neutral_veils() {
        let win11_dark = crate::win11::dark();
        let win11_light = crate::win11::light();
        let standard = ThemeSet::standard();
        let interaction_tokens = [
            Token::NAV_SELECTED,
            Token::NAV_HOVER,
            Token::HOVER,
            Token::PRESSED,
        ];

        for accent in AccentBrand::ALL {
            let asset_set = ThemeSet::for_product(ProductPreset::AssetManager, accent);
            let dark = asset_set.palette(ThemeKind::Dark);
            let light = asset_set.palette(ThemeKind::Light);
            for token in interaction_tokens {
                assert_eq!(
                    dark.color(token),
                    win11_dark.color(token),
                    "AssetManager dark {token:?} must match win11::dark() for accent {accent:?}"
                );
                assert_eq!(
                    light.color(token),
                    win11_light.color(token),
                    "AssetManager light {token:?} must match win11::light() for accent {accent:?}"
                );
            }
            assert_ne!(
                dark.color(Token::NAV_SELECTED),
                Color::from_srgb8(34, 52, 84, 255)
            );
            assert_eq!(
                dark.color(Token::NAV_BG),
                win11_dark.color(Token::NAV_BG),
                "AssetManager dark NAV_BG must inherit Win11 transparent Mica for accent {accent:?}"
            );
            assert_eq!(dark.color(Token::NAV_BG).a, 0.0);
            assert_eq!(
                dark.color(Token::CARD_BG),
                win11_dark.color(Token::CARD_BG),
                "AssetManager dark CARD_BG must inherit Win11 white veil for accent {accent:?}"
            );
            assert!(dark.color(Token::CARD_BG).a > 0.0 && dark.color(Token::CARD_BG).a < 1.0);
            assert_eq!(
                dark.color(Token::CONTROL_FILL),
                win11_dark.color(Token::CONTROL_FILL),
                "AssetManager dark CONTROL_FILL must inherit Win11 white veil for accent {accent:?}"
            );
            assert_eq!(
                dark.color(Token::WORKSPACE_SURFACE),
                win11_dark.color(Token::WORKSPACE_SURFACE),
                "AssetManager dark WORKSPACE_SURFACE must match win11::dark() for accent {accent:?}"
            );
        }

        let rw = ThemeSet::for_product(ProductPreset::RenderWorkbench, AccentBrand::Blue);
        let rw_dark = rw.palette(ThemeKind::Dark);
        assert_eq!(rw_dark.color(Token::NAV_BG).a, 0.0);
        assert_eq!(
            rw_dark.color(Token::CARD_BG),
            win11_dark.color(Token::CARD_BG)
        );
        assert_eq!(
            rw_dark.color(Token::NAV_SELECTED),
            win11_dark.color(Token::NAV_SELECTED)
        );
        assert_eq!(
            rw_dark.color(Token::ON_PRIMARY),
            win11_dark.color(Token::ON_PRIMARY)
        );

        let win11_default = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
        assert_eq!(
            win11_default
                .palette(ThemeKind::Dark)
                .color(Token::NAV_SELECTED),
            win11_dark.color(Token::NAV_SELECTED)
        );
        let std_default = ThemeSet::for_product(ProductPreset::Standard, AccentBrand::Blue);
        assert_eq!(
            std_default
                .palette(ThemeKind::Dark)
                .color(Token::NAV_SELECTED),
            standard.palette(ThemeKind::Dark).color(Token::NAV_SELECTED)
        );
    }

    #[test]
    fn with_system_accent_propagates_to_focus_selection_and_primary_tokens() {
        let base = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
        let custom_accent = Color::from_srgb8(0xE8, 0x5D, 0x75, 255);
        let themed = ThemeSet::for_product_with_system_accent(
            ProductPreset::Win11,
            AccentBrand::Blue,
            Some(custom_accent),
        );

        let base_dark = base.palette(ThemeKind::Dark);
        let themed_dark = themed.palette(ThemeKind::Dark);
        let themed_light = themed.palette(ThemeKind::Light);

        assert_ne!(
            themed_dark.color(Token::PRIMARY),
            base_dark.color(Token::PRIMARY)
        );
        assert_eq!(
            themed_dark.color(Token::PREEDIT_UNDERLINE),
            themed_dark.color(Token::PRIMARY)
        );
        assert_eq!(
            themed_dark.color(Token::INDETERMINATE_FILL),
            themed_dark.color(Token::PRIMARY)
        );
        assert_eq!(
            themed_dark.color(Token::FOCUS_RING),
            Color::from_srgb8(255, 255, 255, 255)
        );
        assert_eq!(
            themed_dark.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(0, 0, 0, 0xB3)
        );
        assert_eq!(
            themed_light.color(Token::FOCUS_RING),
            Color::from_srgb8(0, 0, 0, 0xE4)
        );
        assert_eq!(
            themed_light.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(255, 255, 255, 0xB3)
        );
        assert!(themed_dark.color(Token::SELECTION).a > 0.15);
        assert!(themed_light.color(Token::PRIMARY).is_finite());

        assert_eq!(
            themed.palette(ThemeKind::HighContrast),
            base.palette(ThemeKind::HighContrast)
        );

        let lut = ThemeLut::from_palette(themed_dark);
        assert_eq!(lut.bytes().len(), 4096);
    }

    #[test]
    fn with_win11_accent_palette_binds_exact_light2_and_dark1_slots() {
        let pal = crate::win11::Win11AccentPalette {
            light3: Color::from_srgb8(0xF5, 0xC6, 0xFF, 255),
            light2: Color::from_srgb8(0xDB, 0x9A, 0xE5, 255),
            light1: Color::from_srgb8(0xC7, 0x7A, 0xD4, 255),
            base: Color::from_srgb8(0x9A, 0x4C, 0xA8, 255),
            dark1: Color::from_srgb8(0x7B, 0x38, 0x87, 255),
            dark2: Color::from_srgb8(0x61, 0x2B, 0x6B, 255),
            dark3: Color::from_srgb8(0x47, 0x1E, 0x4F, 255),
        };
        let base = ThemeSet::for_product(ProductPreset::Win11, AccentBrand::Blue);
        let themed = ThemeSet::for_product_with_win11_accent_palette(
            ProductPreset::Win11,
            AccentBrand::Blue,
            Some(pal),
        );
        let dark = themed.palette(ThemeKind::Dark);
        let light = themed.palette(ThemeKind::Light);
        assert_eq!(dark.color(Token::PRIMARY), pal.light2);
        assert!(
            dark.color(Token::PRIMARY).luminance() > dark.color(Token::PRIMARY_HOVER).luminance()
                && dark.color(Token::PRIMARY_HOVER).luminance()
                    > dark.color(Token::PRIMARY_PRESSED).luminance(),
            "dark AccentButton must darken monotonically: rest={}, hover={}, pressed={}",
            dark.color(Token::PRIMARY).luminance(),
            dark.color(Token::PRIMARY_HOVER).luminance(),
            dark.color(Token::PRIMARY_PRESSED).luminance(),
        );
        assert_eq!(light.color(Token::PRIMARY), pal.dark1);
        assert!(
            light.color(Token::PRIMARY).luminance() < light.color(Token::PRIMARY_HOVER).luminance()
                && light.color(Token::PRIMARY_HOVER).luminance()
                    < light.color(Token::PRIMARY_PRESSED).luminance(),
            "light AccentButton must brighten monotonically: rest={}, hover={}, pressed={}",
            light.color(Token::PRIMARY).luminance(),
            light.color(Token::PRIMARY_HOVER).luminance(),
            light.color(Token::PRIMARY_PRESSED).luminance(),
        );
        assert_eq!(
            themed.palette(ThemeKind::HighContrast),
            base.palette(ThemeKind::HighContrast)
        );
        assert_eq!(
            dark.color(Token::FOCUS_RING),
            Color::from_srgb8(255, 255, 255, 255)
        );
        assert_eq!(
            dark.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(0, 0, 0, 0xB3)
        );
        assert_eq!(
            light.color(Token::FOCUS_RING),
            Color::from_srgb8(0, 0, 0, 0xE4)
        );
        assert_eq!(
            light.color(Token::FOCUS_RING_INNER),
            Color::from_srgb8(255, 255, 255, 0xB3)
        );
    }

    #[test]
    fn all_product_presets_and_brands_preserve_high_visibility_focus_tokens() {
        for preset in [
            ProductPreset::Win11,
            ProductPreset::Standard,
            ProductPreset::AssetManager,
            ProductPreset::RenderWorkbench,
        ] {
            for brand in AccentBrand::ALL {
                let set = ThemeSet::for_product(preset, brand);
                let dark = set.palette(ThemeKind::Dark);
                let light = set.palette(ThemeKind::Light);
                let hc = set.palette(ThemeKind::HighContrast);
                assert_eq!(
                    dark.color(Token::FOCUS_RING),
                    Color::from_srgb8(255, 255, 255, 255),
                    "dark FOCUS_RING must stay white for {preset:?}/{brand:?}"
                );
                assert_eq!(
                    dark.color(Token::FOCUS_RING_INNER),
                    Color::from_srgb8(0, 0, 0, 0xB3),
                    "dark FOCUS_RING_INNER must stay 70% black for {preset:?}/{brand:?}"
                );
                assert_eq!(
                    light.color(Token::FOCUS_RING),
                    Color::from_srgb8(0, 0, 0, 0xE4),
                    "light FOCUS_RING must stay #E4000000 for {preset:?}/{brand:?}"
                );
                assert_eq!(
                    light.color(Token::FOCUS_RING_INNER),
                    Color::from_srgb8(255, 255, 255, 0xB3),
                    "light FOCUS_RING_INNER must stay #B3FFFFFF for {preset:?}/{brand:?}"
                );
                assert_eq!(hc.color(Token::FOCUS_RING).a, 1.0);
                assert_eq!(hc.color(Token::FOCUS_RING_INNER), Color::BLACK);
            }
        }
    }

    #[test]
    fn with_floating_tint_preset_updates_floating_slots_and_preserves_high_contrast() {
        let base = ThemeSet::default_set();
        let warm = ThemeSet::default_set().with_floating_tint_preset(FloatingTintPreset::WarmPaper);
        assert_eq!(
            warm.palette(ThemeKind::Dark)
                .color(Token::FLOATING_GLASS_TINT),
            Color::from_srgb8(24, 22, 20, 255).with_alpha(0.74)
        );
        assert_eq!(
            warm.palette(ThemeKind::Light)
                .color(Token::FLOATING_GLASS_TINT),
            Color::from_srgb8(253, 251, 247, 255).with_alpha(0.82)
        );
        assert_eq!(
            warm.palette(ThemeKind::HighContrast),
            base.palette(ThemeKind::HighContrast)
        );
    }
}
