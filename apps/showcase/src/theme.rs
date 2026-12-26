use unbound_theme::{Palette, ThemeKind, ThemeLut, ThemeSet};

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
