use unbound_theme::{
    AccessibilityContext, CornerContext, Palette, ResolvedTheme, SurfaceRole, SurfaceStyle,
    ThemeDensityPreset, ThemeFile, ThemeKind, ThemeLut, ThemeMeta, ThemeResolveContext, ThemeSet,
    resolve_theme_file,
};
use unbound_widgets::{SurfaceContext, WidgetStyleDefaults};

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ThemeMatrixSpec {
    pub theme: ThemeKind,
    pub transparency_enabled: bool,
    pub dpi_scale: f32,
    pub density: ThemeDensityPreset,
    pub accent_srgb: Option<[f32; 4]>,
}

impl ThemeMatrixSpec {
    pub const ALL_DPI_SCALES: [f32; 3] = [1.0, 1.5, 2.0];

    #[must_use]
    pub const fn new(theme: ThemeKind, transparency_enabled: bool, dpi_scale: f32) -> Self {
        Self {
            theme,
            transparency_enabled,
            dpi_scale,
            density: ThemeDensityPreset::Standard,
            accent_srgb: None,
        }
    }

    #[must_use]
    pub const fn with_density(mut self, density: ThemeDensityPreset) -> Self {
        self.density = density;
        self
    }

    #[must_use]
    pub const fn with_accent_srgb(mut self, accent: Option<[f32; 4]>) -> Self {
        self.accent_srgb = accent;
        self
    }

    #[must_use]
    pub const fn expects_l2_solid_downgrade(self) -> bool {
        matches!(self.theme, ThemeKind::HighContrast) || !self.transparency_enabled
    }

    #[must_use]
    pub fn matrix_modes() -> [(ThemeKind, bool); 4] {
        [
            (ThemeKind::Light, true),
            (ThemeKind::Dark, true),
            (ThemeKind::HighContrast, true),
            (ThemeKind::Dark, false),
        ]
    }
}

#[must_use]
pub fn build_matrix_theme_file(spec: ThemeMatrixSpec) -> ThemeFile {
    let mut file = ThemeFile::new(ThemeMeta::new("theme-matrix", "Theme Matrix"));
    file.intents.surface_style = Some(SurfaceStyle::Acrylic);
    file.density.preset = Some(spec.density);
    file.intents.accent_srgb = spec.accent_srgb;
    file
}

#[must_use]
pub fn resolve_theme_matrix(spec: ThemeMatrixSpec) -> ResolvedTheme {
    let file = build_matrix_theme_file(spec);
    resolve_theme_matrix_file(&file, spec)
}

#[must_use]
pub fn resolve_theme_matrix_file(file: &ThemeFile, spec: ThemeMatrixSpec) -> ResolvedTheme {
    let set = theme_set();
    let ctx = ThemeResolveContext::new(
        AccessibilityContext::new(spec.theme, spec.transparency_enabled),
        CornerContext::default(),
        spec.dpi_scale,
    );
    resolve_theme_file(file, &set, ctx).0
}

#[must_use]
pub const fn widget_style_defaults_for_resolved(resolved: &ResolvedTheme) -> WidgetStyleDefaults {
    WidgetStyleDefaults::from_resolved_theme(resolved)
}

#[must_use]
pub fn surface_context_for_resolved(
    resolved: &ResolvedTheme,
    spec: ThemeMatrixSpec,
) -> SurfaceContext {
    SurfaceContext {
        theme: spec.theme,
        style: resolved.requested_style,
        system_transparency_enabled: spec.transparency_enabled,
        corner: CornerContext::default(),
        supports_backdrop: spec.transparency_enabled
            && !matches!(spec.theme, ThemeKind::HighContrast),
        resolved_surfaces: Some(resolved.surfaces),
    }
}

#[must_use]
pub fn is_l2_solid_downgraded(resolved: &ResolvedTheme) -> bool {
    let all_surfaces_solid = SurfaceRole::ALL.into_iter().all(|role| {
        let surface = resolved.surface_for(role);
        surface.effective_style == SurfaceStyle::Solid
            && surface.blur_radius <= f32::EPSILON
            && surface.fill_opacity >= 0.99
    });
    let floating_solid = resolved.surface.effective_style == SurfaceStyle::Solid
        && resolved.surface.blur_radius <= f32::EPSILON
        && resolved.surface.tint_srgb[3] >= 0.99;
    all_surfaces_solid && floating_solid
}

#[must_use]
pub fn theme_set() -> ThemeSet {
    ThemeSet::default_set()
}

#[must_use]
pub const fn kind(theme: ThemeKind) -> ThemeKind {
    theme
}

#[must_use]
pub const fn from_dark(dark: bool) -> ThemeKind {
    if dark {
        ThemeKind::Dark
    } else {
        ThemeKind::Light
    }
}

#[must_use]
pub const fn is_dark(theme: ThemeKind) -> bool {
    !matches!(theme, ThemeKind::Light)
}

#[must_use]
pub fn palette(theme: ThemeKind) -> Palette {
    theme_set().palette(kind(theme)).clone()
}

#[must_use]
pub fn lut(theme: ThemeKind) -> ThemeLut {
    ThemeLut::from_palette(&palette(theme))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_math::color::linear_to_srgb;
    use unbound_theme::Token;

    fn alpha(lut: &ThemeLut, token: Token) -> f32 {
        lut.color(token).to_array()[3]
    }

    fn srgb8(value: f32) -> f32 {
        linear_to_srgb(value.clamp(0.0, 1.0)) * 255.0
    }

    #[test]
    fn the_lut_is_exactly_four_kibibytes() {
        for theme in ThemeKind::ALL {
            assert_eq!(lut(theme).bytes().len(), 4096);
        }
    }

    #[test]
    fn the_showcase_uses_the_win11_base_surfaces() {
        let light = lut(ThemeKind::Light);
        let dark = lut(ThemeKind::Dark);
        let high_contrast = lut(ThemeKind::HighContrast);
        let light_surface = light.color(Token::SURFACE).to_array();
        let dark_surface = dark.color(Token::SURFACE).to_array();
        assert!((srgb8(light_surface[0]) - 243.0).abs() < 1.0);
        assert!((srgb8(dark_surface[0]) - 32.0).abs() < 1.0);
        assert_ne!(
            high_contrast.color(Token::SURFACE).to_array(),
            light_surface
        );
        assert_ne!(high_contrast.color(Token::SURFACE).to_array(), dark_surface);
    }

    #[test]
    fn the_header_and_navigation_are_transparent_so_mica_shows_through() {
        for theme in [ThemeKind::Light, ThemeKind::Dark] {
            let lut = lut(theme);
            assert_eq!(alpha(&lut, Token::HEADER_BG), 0.0);
            assert_eq!(alpha(&lut, Token::NAV_BG), 0.0);
        }
    }

    #[test]
    fn every_engine_token_is_defined_in_all_themes() {
        for theme in ThemeKind::ALL {
            let lut = lut(theme);
            for token in unbound_theme::TOKENS {
                let color = lut.color(token);
                assert!(
                    color.to_array().iter().all(|channel| channel.is_finite()),
                    "token {} is not finite in {} theme",
                    token.raw(),
                    theme.name(),
                );
            }
        }
    }
}
