use serde::{Deserialize, Serialize};
use unbound_math::color::Color;

use crate::{Palette, ResolvedSurface, SurfaceRole, SurfaceStyle, ThemeKind, Token};

pub const FLOATING_BLUR_MIN: f32 = 4.0;
pub const FLOATING_BLUR_MAX: f32 = 44.0;
pub const FLOATING_SURFACE_OPACITY_MIN: f32 = 0.25;
pub const FLOATING_SURFACE_OPACITY_MAX: f32 = 0.94;
pub const FLOATING_PANEL_ALPHA_MAX: f32 = 0.95;
pub const FLOATING_PANEL_ALPHA_DELTA_DEFAULT: f32 = 0.04;
pub const FLOATING_SATURATION_MIN: f32 = 0.0;
pub const FLOATING_SATURATION_MAX: f32 = 2.0;
pub const FLOATING_LUMINOSITY_OPACITY_MIN: f32 = 0.0;
pub const FLOATING_LUMINOSITY_OPACITY_MAX: f32 = 1.0;
pub const FLOATING_NOISE_OPACITY_MIN: f32 = 0.0;
pub const FLOATING_NOISE_OPACITY_MAX: f32 = 0.08;
pub const FLOATING_BORDER_OPACITY_MIN: f32 = 0.0;
pub const FLOATING_BORDER_OPACITY_MAX: f32 = 0.35;
pub const FLOATING_BORDER_WIDTH_MIN: f32 = 0.0;
pub const FLOATING_BORDER_WIDTH_MAX: f32 = 2.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FloatingTintPreset {
    #[default]
    Obsidian,
    DeepClear,
    UltraClear,
    HighContrastGlass,
    CoolSlate,
    WarmPaper,
}

impl FloatingTintPreset {
    pub const ALL: [Self; 6] = [
        Self::Obsidian,
        Self::DeepClear,
        Self::UltraClear,
        Self::HighContrastGlass,
        Self::CoolSlate,
        Self::WarmPaper,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Obsidian => "obsidian",
            Self::DeepClear => "deep-clear",
            Self::UltraClear => "ultra-clear",
            Self::HighContrastGlass => "high-contrast-glass",
            Self::CoolSlate => "cool-slate",
            Self::WarmPaper => "warm-paper",
        }
    }

    #[must_use]
    pub const fn tint_srgb8(self, theme: ThemeKind) -> [u8; 3] {
        match theme {
            ThemeKind::HighContrast => [0, 0, 0],
            ThemeKind::Dark => match self {
                Self::Obsidian => [14, 16, 20],
                Self::DeepClear => [12, 14, 18],
                Self::UltraClear => [14, 16, 22],
                Self::HighContrastGlass => [15, 17, 21],
                Self::CoolSlate => [26, 30, 38],
                Self::WarmPaper => [24, 22, 20],
            },
            ThemeKind::Light => match self {
                Self::Obsidian => [254, 254, 255],
                Self::DeepClear => [255, 255, 255],
                Self::UltraClear => [255, 255, 255],
                Self::HighContrastGlass => [253, 254, 255],
                Self::CoolSlate => [246, 248, 252],
                Self::WarmPaper => [253, 251, 247],
            },
        }
    }

    #[must_use]
    pub const fn recipe(self, theme: ThemeKind) -> FloatingSurfaceRecipe {
        if matches!(theme, ThemeKind::HighContrast) {
            return FloatingSurfaceRecipe {
                blur_radius: 0.0,
                saturation: 1.0,
                surface_opacity: 1.0,
                panel_alpha_delta: 0.0,
                luminosity_opacity: 0.0,
                noise_opacity: 0.0,
                border_opacity: 1.0,
                border_width: 1.0,
                shadow_scale: 1.0,
                tab_active_style: TabActiveStyle::AdaptiveMonochrome,
            };
        }

        let is_light = matches!(theme, ThemeKind::Light);
        let (blur_radius, saturation, dark_opacity, light_opacity, dark_lum, light_lum) = match self
        {
            Self::Obsidian => (24.0, 1.50, 0.74, 0.80, 0.12, 0.08),
            Self::DeepClear => (20.0, 1.70, 0.58, 0.66, 0.24, 0.12),
            Self::UltraClear => (16.0, 1.80, 0.44, 0.52, 0.48, 0.16),
            Self::HighContrastGlass => (20.0, 1.15, 0.86, 0.90, 0.06, 0.04),
            Self::CoolSlate => (26.0, 1.55, 0.68, 0.76, 0.16, 0.10),
            Self::WarmPaper => (26.0, 1.35, 0.74, 0.82, 0.12, 0.08),
        };

        FloatingSurfaceRecipe {
            blur_radius,
            saturation,
            surface_opacity: if is_light {
                light_opacity
            } else {
                dark_opacity
            },
            panel_alpha_delta: FLOATING_PANEL_ALPHA_DELTA_DEFAULT,
            luminosity_opacity: if is_light { light_lum } else { dark_lum },
            noise_opacity: if is_light { 0.010 } else { 0.008 },
            border_opacity: if is_light { 0.09 } else { 0.10 },
            border_width: 1.0,
            shadow_scale: 1.0,
            tab_active_style: TabActiveStyle::AdaptiveMonochrome,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabActiveStyle {
    #[default]
    AdaptiveMonochrome,
    TranslucentAccentBorder,
    SolidAccent,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabActiveTokens {
    pub fill_token: Token,
    pub text_token: Token,
    pub border_token: Token,
}

impl TabActiveStyle {
    pub const ALL: [Self; 3] = [
        Self::AdaptiveMonochrome,
        Self::TranslucentAccentBorder,
        Self::SolidAccent,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::AdaptiveMonochrome => "adaptive-monochrome",
            Self::TranslucentAccentBorder => "translucent-accent-border",
            Self::SolidAccent => "solid-accent",
        }
    }

    #[must_use]
    pub const fn tokens(self) -> TabActiveTokens {
        match self {
            Self::AdaptiveMonochrome => TabActiveTokens {
                fill_token: Token::TAB_ACTIVE_FILL_ADAPTIVE,
                text_token: Token::TAB_ACTIVE_TEXT_ADAPTIVE,
                border_token: Token::NONE,
            },
            Self::TranslucentAccentBorder => TabActiveTokens {
                fill_token: Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
                text_token: Token::TEXT_PRIMARY,
                border_token: Token::TAB_ACTIVE_BORDER_ACCENT_SOFT,
            },
            Self::SolidAccent => TabActiveTokens {
                fill_token: Token::PRIMARY,
                text_token: Token::ON_PRIMARY,
                border_token: Token::NONE,
            },
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingSurfaceRecipe {
    pub blur_radius: f32,
    pub saturation: f32,
    pub surface_opacity: f32,
    pub panel_alpha_delta: f32,
    pub luminosity_opacity: f32,
    pub noise_opacity: f32,
    pub border_opacity: f32,
    pub border_width: f32,
    pub shadow_scale: f32,
    pub tab_active_style: TabActiveStyle,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedFloatingSurface {
    pub effective_style: SurfaceStyle,
    pub tint_srgb: [f32; 4],
    pub panel_tint_srgb: [f32; 4],
    pub blur_radius: f32,
    pub saturation: f32,
    pub luminosity_opacity: f32,
    pub noise_opacity: f32,
    pub border_opacity: f32,
    pub border_width: f32,
    pub shadow_scale: f32,
    pub tab_active_style: TabActiveStyle,
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

impl FloatingSurfaceRecipe {
    #[must_use]
    pub const fn for_preset(preset: FloatingTintPreset, theme: ThemeKind) -> Self {
        preset.recipe(theme)
    }

    #[must_use]
    pub fn panel_opacity(self) -> f32 {
        if !self.surface_opacity.is_finite() {
            return FLOATING_SURFACE_OPACITY_MAX;
        }
        if self.surface_opacity >= 1.0 {
            return 1.0;
        }
        let base = self
            .surface_opacity
            .clamp(FLOATING_SURFACE_OPACITY_MIN, FLOATING_SURFACE_OPACITY_MAX);
        let delta = if self.panel_alpha_delta.is_finite() {
            self.panel_alpha_delta.max(0.0)
        } else {
            0.0
        };
        (base + delta).min(FLOATING_PANEL_ALPHA_MAX)
    }

    #[must_use]
    pub fn resolve(
        self,
        preset: FloatingTintPreset,
        theme: ThemeKind,
        style: SurfaceStyle,
        system_transparency_enabled: bool,
    ) -> ResolvedFloatingSurface {
        let rgb8 = preset.tint_srgb8(theme);
        let rgb = [
            f32::from(rgb8[0]) / 255.0,
            f32::from(rgb8[1]) / 255.0,
            f32::from(rgb8[2]) / 255.0,
        ];

        let force_solid = matches!(theme, ThemeKind::HighContrast) || !system_transparency_enabled;
        let effective_style = if force_solid {
            SurfaceStyle::Solid
        } else {
            style
        };

        let border_width = clamp_finite(
            self.border_width,
            FLOATING_BORDER_WIDTH_MIN,
            FLOATING_BORDER_WIDTH_MAX,
            1.0,
        );
        let shadow_scale = if matches!(effective_style, SurfaceStyle::Flat) {
            0.0
        } else {
            clamp_finite(self.shadow_scale, 0.0, 2.0, 1.0)
        };

        if matches!(effective_style, SurfaceStyle::Solid | SurfaceStyle::Flat) {
            return ResolvedFloatingSurface {
                effective_style,
                tint_srgb: [rgb[0], rgb[1], rgb[2], 1.0],
                panel_tint_srgb: [rgb[0], rgb[1], rgb[2], 1.0],
                blur_radius: 0.0,
                saturation: 1.0,
                luminosity_opacity: 0.0,
                noise_opacity: 0.0,
                border_opacity: if matches!(theme, ThemeKind::HighContrast) {
                    1.0
                } else {
                    clamp_finite(
                        self.border_opacity,
                        FLOATING_BORDER_OPACITY_MIN,
                        FLOATING_BORDER_OPACITY_MAX,
                        0.10,
                    )
                },
                border_width: if matches!(theme, ThemeKind::HighContrast) {
                    border_width.max(1.0)
                } else {
                    border_width
                },
                shadow_scale,
                tab_active_style: self.tab_active_style,
            };
        }

        let surface_opacity = clamp_finite(
            self.surface_opacity,
            FLOATING_SURFACE_OPACITY_MIN,
            FLOATING_SURFACE_OPACITY_MAX,
            0.74,
        );
        let delta = if self.panel_alpha_delta.is_finite() {
            self.panel_alpha_delta.max(0.0)
        } else {
            0.0
        };
        let panel_opacity = (surface_opacity + delta).min(FLOATING_PANEL_ALPHA_MAX);
        let border_opacity = clamp_finite(
            self.border_opacity,
            FLOATING_BORDER_OPACITY_MIN,
            FLOATING_BORDER_OPACITY_MAX,
            0.10,
        );

        if matches!(effective_style, SurfaceStyle::Translucent) {
            return ResolvedFloatingSurface {
                effective_style,
                tint_srgb: [rgb[0], rgb[1], rgb[2], surface_opacity],
                panel_tint_srgb: [rgb[0], rgb[1], rgb[2], panel_opacity],
                blur_radius: 0.0,
                saturation: 1.0,
                luminosity_opacity: 0.0,
                noise_opacity: 0.0,
                border_opacity,
                border_width,
                shadow_scale,
                tab_active_style: self.tab_active_style,
            };
        }

        ResolvedFloatingSurface {
            effective_style,
            tint_srgb: [rgb[0], rgb[1], rgb[2], surface_opacity],
            panel_tint_srgb: [rgb[0], rgb[1], rgb[2], panel_opacity],
            blur_radius: clamp_finite(self.blur_radius, FLOATING_BLUR_MIN, FLOATING_BLUR_MAX, 24.0),
            saturation: clamp_finite(
                self.saturation,
                FLOATING_SATURATION_MIN,
                FLOATING_SATURATION_MAX,
                1.50,
            ),
            luminosity_opacity: clamp_finite(
                self.luminosity_opacity,
                FLOATING_LUMINOSITY_OPACITY_MIN,
                FLOATING_LUMINOSITY_OPACITY_MAX,
                0.12,
            ),
            noise_opacity: clamp_finite(
                self.noise_opacity,
                FLOATING_NOISE_OPACITY_MIN,
                FLOATING_NOISE_OPACITY_MAX,
                0.008,
            ),
            border_opacity,
            border_width,
            shadow_scale,
            tab_active_style: self.tab_active_style,
        }
    }

    #[must_use]
    pub fn resolve_for_role(
        self,
        role: SurfaceRole,
        preset: FloatingTintPreset,
        theme: ThemeKind,
        style: SurfaceStyle,
        system_transparency_enabled: bool,
    ) -> ResolvedSurface {
        let resolved = self.resolve(preset, theme, style, system_transparency_enabled);
        resolved.to_resolved_surface(role, theme, system_transparency_enabled)
    }
}

impl ResolvedFloatingSurface {
    #[must_use]
    pub const fn to_resolved_surface(
        self,
        role: SurfaceRole,
        theme: ThemeKind,
        system_transparency_enabled: bool,
    ) -> ResolvedSurface {
        ResolvedSurface::from_floating(role, self, theme, system_transparency_enabled)
    }
}

pub fn apply_floating_glass_tokens(palette: &mut Palette, preset: FloatingTintPreset) {
    let kind = palette.kind();
    let recipe = preset.recipe(kind);
    let [r, g, b] = preset.tint_srgb8(kind);

    match kind {
        ThemeKind::Dark => {
            palette.set_color(
                Token::FLOATING_GLASS_TINT,
                Color::from_srgb8(r, g, b, 255).with_alpha(recipe.surface_opacity),
            );
            palette.set_color(
                Token::FLOATING_GLASS_PANEL_TINT,
                Color::from_srgb8(r, g, b, 255).with_alpha(recipe.panel_opacity()),
            );
            palette.set_color(
                Token::FLOATING_GLASS_BORDER,
                Color::from_srgb8(255, 255, 255, 255).with_alpha(recipe.border_opacity),
            );
            palette.set_color(
                Token::FLOATING_GLASS_SUBTLE_DIVIDER,
                Color::from_srgb8(255, 255, 255, 255).with_alpha(0.075),
            );
            palette.set_color(
                Token::TAB_ACTIVE_FILL_ADAPTIVE,
                Color::from_srgb8(255, 255, 255, 255).with_alpha(0.93),
            );
            palette.set_color(
                Token::TAB_ACTIVE_TEXT_ADAPTIVE,
                Color::from_srgb8(15, 18, 24, 255),
            );
            palette.set_color(
                Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
                Color::from_srgb8(59, 130, 246, 255).with_alpha(0.26),
            );
            palette.set_color(
                Token::TAB_ACTIVE_BORDER_ACCENT_SOFT,
                Color::from_srgb8(96, 165, 250, 255).with_alpha(0.44),
            );
        }
        ThemeKind::Light => {
            palette.set_color(
                Token::FLOATING_GLASS_TINT,
                Color::from_srgb8(r, g, b, 255).with_alpha(recipe.surface_opacity),
            );
            palette.set_color(
                Token::FLOATING_GLASS_PANEL_TINT,
                Color::from_srgb8(r, g, b, 255).with_alpha(recipe.panel_opacity()),
            );
            palette.set_color(
                Token::FLOATING_GLASS_BORDER,
                Color::from_srgb8(15, 23, 42, 255).with_alpha(recipe.border_opacity),
            );
            palette.set_color(
                Token::FLOATING_GLASS_SUBTLE_DIVIDER,
                Color::from_srgb8(15, 23, 42, 255).with_alpha(0.07),
            );
            palette.set_color(
                Token::TAB_ACTIVE_FILL_ADAPTIVE,
                Color::from_srgb8(20, 24, 32, 255),
            );
            palette.set_color(
                Token::TAB_ACTIVE_TEXT_ADAPTIVE,
                Color::from_srgb8(255, 255, 255, 255),
            );
            palette.set_color(
                Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
                Color::from_srgb8(37, 99, 235, 255).with_alpha(0.15),
            );
            palette.set_color(
                Token::TAB_ACTIVE_BORDER_ACCENT_SOFT,
                Color::from_srgb8(37, 99, 235, 255).with_alpha(0.34),
            );
        }
        ThemeKind::HighContrast => {
            palette.set_color(Token::FLOATING_GLASS_TINT, Color::BLACK);
            palette.set_color(Token::FLOATING_GLASS_PANEL_TINT, Color::BLACK);
            palette.set_color(Token::FLOATING_GLASS_BORDER, Color::WHITE);
            palette.set_color(Token::FLOATING_GLASS_SUBTLE_DIVIDER, Color::WHITE);
            palette.set_color(
                Token::TAB_ACTIVE_FILL_ADAPTIVE,
                Color::from_srgb8(255, 230, 0, 255),
            );
            palette.set_color(Token::TAB_ACTIVE_TEXT_ADAPTIVE, Color::BLACK);
            palette.set_color(
                Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
                Color::from_srgb8(255, 230, 0, 255),
            );
            palette.set_color(Token::TAB_ACTIVE_BORDER_ACCENT_SOFT, Color::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FLOATING_GLASS_TOKENS, ThemeLut, ThemeSet};

    fn luma(c: [f32; 3]) -> f32 {
        c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114
    }

    fn clip_color(mut c: [f32; 3]) -> [f32; 3] {
        let l = luma(c);
        let n = c[0].min(c[1]).min(c[2]);
        let x = c[0].max(c[1]).max(c[2]);
        if n < 0.0 {
            let denom = (l - n).max(1e-5);
            for ch in &mut c {
                *ch = l + ((*ch - l) * l) / denom;
            }
        }
        if x > 1.0 {
            let denom = (x - l).max(1e-5);
            for ch in &mut c {
                *ch = l + ((*ch - l) * (1.0 - l)) / denom;
            }
        }
        [
            c[0].clamp(0.0, 1.0),
            c[1].clamp(0.0, 1.0),
            c[2].clamp(0.0, 1.0),
        ]
    }

    fn set_lum(c: [f32; 3], target_l: f32) -> [f32; 3] {
        let d = target_l - luma(c);
        clip_color([c[0] + d, c[1] + d, c[2] + d])
    }

    fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    }

    fn simulate_backdrop_pass2_srgb(
        bg_srgb: [f32; 3],
        resolved: ResolvedFloatingSurface,
    ) -> [f32; 3] {
        let mut bg = bg_srgb;
        if resolved.saturation > 0.0 {
            let bg_l = luma(bg);
            bg = [
                (bg_l + (bg[0] - bg_l) * resolved.saturation).clamp(0.0, 1.0),
                (bg_l + (bg[1] - bg_l) * resolved.saturation).clamp(0.0, 1.0),
                (bg_l + (bg[2] - bg_l) * resolved.saturation).clamp(0.0, 1.0),
            ];
        }
        let tint = [
            resolved.tint_srgb[0],
            resolved.tint_srgb[1],
            resolved.tint_srgb[2],
        ];
        let after_lum = if resolved.luminosity_opacity > 0.0 {
            lerp3(bg, set_lum(bg, luma(tint)), resolved.luminosity_opacity)
        } else {
            bg
        };
        let tint_op = resolved.tint_srgb[3];
        if tint_op > 0.0 {
            lerp3(after_lum, tint, tint_op)
        } else {
            after_lum
        }
    }

    #[test]
    fn defaults_and_kebab_case_serde_roundtrip() {
        assert_eq!(FloatingTintPreset::default(), FloatingTintPreset::Obsidian);
        assert_eq!(
            TabActiveStyle::default(),
            TabActiveStyle::AdaptiveMonochrome
        );

        for preset in FloatingTintPreset::ALL {
            let json = serde_json::to_string(&preset).expect("serialize FloatingTintPreset");
            assert_eq!(json, format!("\"{}\"", preset.name()));
            let back: FloatingTintPreset =
                serde_json::from_str(&json).expect("deserialize FloatingTintPreset");
            assert_eq!(back, preset);
        }

        for style in TabActiveStyle::ALL {
            let json = serde_json::to_string(&style).expect("serialize TabActiveStyle");
            assert_eq!(json, format!("\"{}\"", style.name()));
            let back: TabActiveStyle =
                serde_json::from_str(&json).expect("deserialize TabActiveStyle");
            assert_eq!(back, style);
        }

        for kind in ThemeKind::ALL {
            let json = serde_json::to_string(&kind).expect("serialize ThemeKind");
            assert_eq!(json, format!("\"{}\"", kind.name()));
            let back: ThemeKind = serde_json::from_str(&json).expect("deserialize ThemeKind");
            assert_eq!(back, kind);
        }

        let recipe =
            FloatingSurfaceRecipe::for_preset(FloatingTintPreset::Obsidian, ThemeKind::Dark);
        let json = serde_json::to_string(&recipe).expect("serialize FloatingSurfaceRecipe");
        let back: FloatingSurfaceRecipe =
            serde_json::from_str(&json).expect("deserialize FloatingSurfaceRecipe");
        assert_eq!(back, recipe);
    }

    #[test]
    fn obsidian_default_matches_dark_black_and_light_white_glass_targets() {
        let dark_recipe = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        assert_eq!(
            FloatingTintPreset::Obsidian.tint_srgb8(ThemeKind::Dark),
            [14, 16, 20]
        );
        assert!((dark_recipe.blur_radius - 24.0).abs() < 1e-6);
        assert!((dark_recipe.saturation - 1.50).abs() < 1e-6);
        assert!((dark_recipe.surface_opacity - 0.74).abs() < 1e-6);
        assert!((dark_recipe.panel_opacity() - 0.78).abs() < 1e-6);
        assert!((dark_recipe.border_opacity - 0.10).abs() < 1e-6);
        assert_eq!(
            dark_recipe.tab_active_style,
            TabActiveStyle::AdaptiveMonochrome
        );

        let light_recipe = FloatingTintPreset::Obsidian.recipe(ThemeKind::Light);
        assert_eq!(
            FloatingTintPreset::Obsidian.tint_srgb8(ThemeKind::Light),
            [254, 254, 255]
        );
        assert!((light_recipe.blur_radius - 24.0).abs() < 1e-6);
        assert!((light_recipe.saturation - 1.50).abs() < 1e-6);
        assert!((light_recipe.surface_opacity - 0.80).abs() < 1e-6);
        assert!((light_recipe.panel_opacity() - 0.84).abs() < 1e-6);
        assert!((light_recipe.border_opacity - 0.09).abs() < 1e-6);

        let set = ThemeSet::default_set();
        let dark_pal = set.palette(ThemeKind::Dark);
        assert_eq!(
            dark_pal.color(Token::FLOATING_GLASS_TINT),
            Color::from_srgb8(14, 16, 20, 255).with_alpha(0.74)
        );
        let dark_panel = dark_pal.color(Token::FLOATING_GLASS_PANEL_TINT);
        let expected_dark_panel = Color::from_srgb8(14, 16, 20, 255).with_alpha(0.78);
        assert!((dark_panel.r - expected_dark_panel.r).abs() < 1e-6);
        assert!((dark_panel.g - expected_dark_panel.g).abs() < 1e-6);
        assert!((dark_panel.b - expected_dark_panel.b).abs() < 1e-6);
        assert!((dark_panel.a - expected_dark_panel.a).abs() < 1e-6);
        assert_eq!(
            dark_pal.color(Token::FLOATING_GLASS_BORDER),
            Color::from_srgb8(255, 255, 255, 255).with_alpha(0.10)
        );
        assert_eq!(
            dark_pal.color(Token::FLOATING_GLASS_SUBTLE_DIVIDER),
            Color::from_srgb8(255, 255, 255, 255).with_alpha(0.075)
        );

        let light_pal = set.palette(ThemeKind::Light);
        assert_eq!(
            light_pal.color(Token::FLOATING_GLASS_TINT),
            Color::from_srgb8(254, 254, 255, 255).with_alpha(0.80)
        );
        let light_panel = light_pal.color(Token::FLOATING_GLASS_PANEL_TINT);
        let expected_light_panel = Color::from_srgb8(254, 254, 255, 255).with_alpha(0.84);
        assert!((light_panel.r - expected_light_panel.r).abs() < 1e-6);
        assert!((light_panel.g - expected_light_panel.g).abs() < 1e-6);
        assert!((light_panel.b - expected_light_panel.b).abs() < 1e-6);
        assert!((light_panel.a - expected_light_panel.a).abs() < 1e-6);
        assert_eq!(
            light_pal.color(Token::FLOATING_GLASS_BORDER),
            Color::from_srgb8(15, 23, 42, 255).with_alpha(0.09)
        );
        assert_eq!(
            light_pal.color(Token::FLOATING_GLASS_SUBTLE_DIVIDER),
            Color::from_srgb8(15, 23, 42, 255).with_alpha(0.07)
        );
    }

    #[test]
    fn all_six_presets_stay_within_safe_bounds_and_panel_alpha_cap() {
        for preset in FloatingTintPreset::ALL {
            for theme in [ThemeKind::Dark, ThemeKind::Light] {
                let recipe = preset.recipe(theme);
                assert!(
                    (FLOATING_BLUR_MIN..=FLOATING_BLUR_MAX).contains(&recipe.blur_radius),
                    "{preset:?}/{theme:?} blur out of bounds"
                );
                assert!(
                    (FLOATING_SATURATION_MIN..=FLOATING_SATURATION_MAX)
                        .contains(&recipe.saturation),
                    "{preset:?}/{theme:?} saturation out of bounds"
                );
                assert!(
                    (FLOATING_SURFACE_OPACITY_MIN..=FLOATING_SURFACE_OPACITY_MAX)
                        .contains(&recipe.surface_opacity),
                    "{preset:?}/{theme:?} opacity out of bounds"
                );
                assert!(
                    recipe.panel_opacity() <= FLOATING_PANEL_ALPHA_MAX + 1e-6,
                    "{preset:?}/{theme:?} panel opacity exceeded cap"
                );
                assert!(
                    (FLOATING_BORDER_OPACITY_MIN..=FLOATING_BORDER_OPACITY_MAX)
                        .contains(&recipe.border_opacity),
                    "{preset:?}/{theme:?} border opacity out of bounds"
                );
                assert!(
                    (FLOATING_NOISE_OPACITY_MIN..=FLOATING_NOISE_OPACITY_MAX)
                        .contains(&recipe.noise_opacity),
                    "{preset:?}/{theme:?} noise opacity out of bounds"
                );
            }
        }
    }

    #[test]
    fn dark_floating_presets_preserve_adr_0127_anti_muddy_chroma_gate_with_saturation_up_to_2() {
        let fixtures: [(&str, [f32; 3]); 2] = [
            ("ERROR", [255.0 / 255.0, 153.0 / 255.0, 164.0 / 255.0]),
            ("SUCCESS", [108.0 / 255.0, 203.0 / 255.0, 95.0 / 255.0]),
        ];

        for preset in FloatingTintPreset::ALL {
            let recipe = preset.recipe(ThemeKind::Dark);
            let resolved = recipe.resolve(preset, ThemeKind::Dark, SurfaceStyle::Acrylic, true);
            for (name, bg) in fixtures {
                let out = simulate_backdrop_pass2_srgb(bg, resolved);
                let chroma_u8 =
                    (out[0].max(out[1]).max(out[2]) - out[0].min(out[1]).min(out[2])) * 255.0;
                assert!(
                    chroma_u8 <= 64.0,
                    "{preset:?} dark over {name} violated ADR-0127 chroma <= 64 gate: {chroma_u8:.2}"
                );
            }
        }

        let obsidian = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        let mut obsidian_zero_lum = obsidian;
        obsidian_zero_lum.luminosity_opacity = 0.0;
        let resolved_zero_lum = obsidian_zero_lum.resolve(
            FloatingTintPreset::Obsidian,
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            true,
        );
        assert!((resolved_zero_lum.saturation - 1.50).abs() < 1e-6);
        for (name, bg) in fixtures {
            let out = simulate_backdrop_pass2_srgb(bg, resolved_zero_lum);
            let chroma_u8 =
                (out[0].max(out[1]).max(out[2]) - out[0].min(out[1]).min(out[2])) * 255.0;
            assert!(
                chroma_u8 <= 45.0,
                "Obsidian dark (sat=1.50, lum=0) over {name} should stay crisp <= 45, got {chroma_u8:.2}"
            );
        }
    }

    #[test]
    fn high_contrast_and_disabled_transparency_hard_degrade_floating_surface_to_solid() {
        for preset in FloatingTintPreset::ALL {
            let dark_recipe = preset.recipe(ThemeKind::Dark);

            let hc =
                dark_recipe.resolve(preset, ThemeKind::HighContrast, SurfaceStyle::Acrylic, true);
            assert_eq!(hc.effective_style, SurfaceStyle::Solid);
            assert_eq!(hc.blur_radius, 0.0);
            assert_eq!(hc.tint_srgb[3], 1.0);
            assert_eq!(hc.panel_tint_srgb[3], 1.0);
            assert_eq!(hc.luminosity_opacity, 0.0);
            assert_eq!(hc.noise_opacity, 0.0);
            assert!(hc.border_width >= 1.0);

            let no_trans =
                dark_recipe.resolve(preset, ThemeKind::Dark, SurfaceStyle::Acrylic, false);
            assert_eq!(no_trans.effective_style, SurfaceStyle::Solid);
            assert_eq!(no_trans.blur_radius, 0.0);
            assert_eq!(no_trans.tint_srgb[3], 1.0);
            assert_eq!(no_trans.panel_tint_srgb[3], 1.0);
            assert_eq!(no_trans.luminosity_opacity, 0.0);
            assert_eq!(no_trans.noise_opacity, 0.0);
        }
    }

    #[test]
    fn tab_active_style_maps_all_three_modes_to_expected_tokens() {
        let mono = TabActiveStyle::AdaptiveMonochrome.tokens();
        assert_eq!(mono.fill_token, Token::TAB_ACTIVE_FILL_ADAPTIVE);
        assert_eq!(mono.text_token, Token::TAB_ACTIVE_TEXT_ADAPTIVE);
        assert_eq!(mono.border_token, Token::NONE);

        let soft = TabActiveStyle::TranslucentAccentBorder.tokens();
        assert_eq!(soft.fill_token, Token::TAB_ACTIVE_FILL_ACCENT_SOFT);
        assert_eq!(soft.text_token, Token::TEXT_PRIMARY);
        assert_eq!(soft.border_token, Token::TAB_ACTIVE_BORDER_ACCENT_SOFT);

        let solid = TabActiveStyle::SolidAccent.tokens();
        assert_eq!(solid.fill_token, Token::PRIMARY);
        assert_eq!(solid.text_token, Token::ON_PRIMARY);
        assert_eq!(solid.border_token, Token::NONE);
    }

    #[test]
    fn floating_glass_tokens_populate_lut_in_all_themes_and_stay_opaque_in_high_contrast() {
        for preset in FloatingTintPreset::ALL {
            let set = ThemeSet::default_set().with_floating_tint_preset(preset);
            for kind in ThemeKind::ALL {
                let pal = set.palette(kind);
                let lut = ThemeLut::from_palette(pal);
                assert_eq!(lut.bytes().len(), crate::LUT_BYTES);
                for tok in FLOATING_GLASS_TOKENS {
                    let c = pal.color(tok);
                    assert!(c.is_finite(), "{preset:?}/{kind:?}/{tok:?} must be finite");
                    assert!(c.a > 0.0, "{preset:?}/{kind:?}/{tok:?} must be visible");
                    if kind == ThemeKind::HighContrast {
                        assert_eq!(
                            c.a, 1.0,
                            "{preset:?}/HighContrast/{tok:?} must be fully opaque"
                        );
                    }
                }
            }
        }
    }
}
