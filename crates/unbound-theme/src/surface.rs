use serde::{Deserialize, Serialize};

use crate::{
    AcrylicPreset, FloatingSurfaceRecipe, FloatingTintPreset, ResolvedFloatingSurface,
    TabActiveStyle, ThemeKind, Token,
};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SurfaceRole {
    #[default]
    Card,
    Panel,
    Overlay,
    Dialog,
}

impl SurfaceRole {
    pub const ALL: [Self; 4] = [Self::Card, Self::Panel, Self::Overlay, Self::Dialog];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Panel => "panel",
            Self::Overlay => "overlay",
            Self::Dialog => "dialog",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SurfaceStyle {
    #[default]
    Acrylic,
    Solid,
    Translucent,
    Flat,
}

impl SurfaceStyle {
    pub const ALL: [Self; 4] = [Self::Acrylic, Self::Solid, Self::Translucent, Self::Flat];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Acrylic => "acrylic",
            Self::Solid => "solid",
            Self::Translucent => "translucent",
            Self::Flat => "flat",
        }
    }

    #[must_use]
    pub const fn uses_transparency(self) -> bool {
        matches!(self, Self::Acrylic | Self::Translucent)
    }
}

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum OverlayElevationTier {
    Tooltip,
    Menu,
    Island,
    #[default]
    Flyout,
    Modal,
}

impl OverlayElevationTier {
    pub const ALL: [Self; 5] = [
        Self::Tooltip,
        Self::Menu,
        Self::Island,
        Self::Flyout,
        Self::Modal,
    ];

    #[must_use]
    pub const fn shadow_radius(self) -> f32 {
        match self {
            Self::Tooltip => 8.0,
            Self::Menu => 18.0,
            Self::Island => 20.0,
            Self::Flyout => 24.0,
            Self::Modal => 40.0,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tooltip => "tooltip",
            Self::Menu => "menu",
            Self::Island => "island",
            Self::Flyout => "flyout",
            Self::Modal => "modal",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedSurface {
    pub role: SurfaceRole,
    pub effective_style: SurfaceStyle,
    pub fill_token: Token,
    pub fill_opacity: f32,
    pub tint_srgb: Option<[f32; 4]>,
    pub border_token: Token,
    pub border_opacity: f32,
    pub border_width: f32,
    pub top_highlight_token: Token,
    pub shadow_scale: f32,
    pub acrylic_preset: Option<AcrylicPreset>,
    pub blur_radius: f32,
    pub saturation: f32,
    pub luminosity_opacity: f32,
    pub noise_opacity: f32,
    pub tab_active_style: TabActiveStyle,
}

impl ResolvedSurface {
    #[must_use]
    pub const fn resolve(
        theme: ThemeKind,
        style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
    ) -> Self {
        let effective_style =
            if matches!(theme, ThemeKind::HighContrast) || !system_transparency_enabled {
                SurfaceStyle::Solid
            } else {
                style
            };
        let is_light = matches!(theme, ThemeKind::Light);

        let (fill_token, fill_opacity, border_token, shadow_scale, acrylic_preset, blur_radius) =
            match (effective_style, role) {
                (SurfaceStyle::Acrylic, SurfaceRole::Overlay) => (
                    Token::ACRYLIC_TINT_TRANSIENT,
                    if is_light { 0.08 } else { 0.04 },
                    Token::FLYOUT_STROKE,
                    1.0,
                    Some(AcrylicPreset::Transient),
                    AcrylicPreset::Transient.default_blur(),
                ),
                (SurfaceStyle::Acrylic, SurfaceRole::Panel) => (
                    Token::ACRYLIC_TINT_TRANSIENT,
                    if is_light { 0.36 } else { 0.32 },
                    Token::FLYOUT_STROKE,
                    1.0,
                    Some(AcrylicPreset::Pane),
                    AcrylicPreset::Pane.default_blur(),
                ),
                (SurfaceStyle::Acrylic, SurfaceRole::Card) => {
                    (Token::CARD_BG, 1.0, Token::CARD_BORDER, 1.0, None, 0.0)
                }
                (SurfaceStyle::Solid, SurfaceRole::Overlay) => (
                    Token::ACRYLIC_FALLBACK,
                    1.0,
                    Token::FLYOUT_STROKE,
                    1.0,
                    None,
                    0.0,
                ),
                (SurfaceStyle::Solid, SurfaceRole::Panel | SurfaceRole::Card) => (
                    Token::SURFACE_RAISED,
                    1.0,
                    Token::CARD_BORDER,
                    1.0,
                    None,
                    0.0,
                ),
                (SurfaceStyle::Translucent, SurfaceRole::Overlay) => (
                    Token::ACRYLIC_FALLBACK,
                    if is_light { 0.84 } else { 0.82 },
                    Token::FLYOUT_STROKE,
                    1.0,
                    None,
                    0.0,
                ),
                (SurfaceStyle::Translucent, SurfaceRole::Panel) => (
                    Token::SURFACE_RAISED,
                    if is_light { 0.80 } else { 0.76 },
                    Token::CARD_BORDER,
                    1.0,
                    None,
                    0.0,
                ),
                (SurfaceStyle::Translucent, SurfaceRole::Card) => {
                    (Token::CARD_BG, 1.0, Token::CARD_BORDER, 1.0, None, 0.0)
                }
                (SurfaceStyle::Flat, SurfaceRole::Overlay | SurfaceRole::Dialog) => (
                    Token::ACRYLIC_FALLBACK,
                    1.0,
                    Token::CARD_BORDER,
                    0.0,
                    None,
                    0.0,
                ),
                (SurfaceStyle::Flat, SurfaceRole::Panel | SurfaceRole::Card) => (
                    Token::SURFACE_RAISED,
                    1.0,
                    Token::CARD_BORDER,
                    0.0,
                    None,
                    0.0,
                ),
                (
                    SurfaceStyle::Acrylic | SurfaceStyle::Solid | SurfaceStyle::Translucent,
                    SurfaceRole::Dialog,
                ) => (
                    Token::ACRYLIC_FALLBACK,
                    1.0,
                    Token::FLYOUT_STROKE,
                    1.0,
                    None,
                    0.0,
                ),
            };

        Self {
            role,
            effective_style,
            fill_token,
            fill_opacity,
            tint_srgb: None,
            border_token,
            border_opacity: 1.0,
            border_width: 1.0,
            top_highlight_token: Token::NONE,
            shadow_scale,
            acrylic_preset,
            blur_radius,
            saturation: 1.0,
            luminosity_opacity: 0.0,
            noise_opacity: 0.0,
            tab_active_style: TabActiveStyle::AdaptiveMonochrome,
        }
    }

    #[must_use]
    pub const fn resolve_with_override(
        theme: ThemeKind,
        global_style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
        surface_override: Option<SurfaceOverride>,
    ) -> Self {
        match surface_override {
            Some(SurfaceOverride::Style(locked_style)) => {
                Self::resolve(theme, locked_style, role, system_transparency_enabled)
            }
            None => Self::resolve(theme, global_style, role, system_transparency_enabled),
        }
    }

    #[must_use]
    pub const fn from_floating(
        role: SurfaceRole,
        resolved: ResolvedFloatingSurface,
        theme: ThemeKind,
        system_transparency_enabled: bool,
    ) -> Self {
        let force_solid = matches!(theme, ThemeKind::HighContrast) || !system_transparency_enabled;
        if force_solid {
            let mut degraded = Self::resolve(theme, SurfaceStyle::Solid, role, false);
            degraded.tab_active_style = resolved.tab_active_style;
            return degraded;
        }

        match (resolved.effective_style, role) {
            (SurfaceStyle::Acrylic, SurfaceRole::Overlay) => Self {
                role,
                effective_style: SurfaceStyle::Acrylic,
                fill_token: Token::FLOATING_GLASS_TINT,
                fill_opacity: resolved.tint_srgb[3],
                tint_srgb: Some(resolved.tint_srgb),
                border_token: Token::FLOATING_GLASS_BORDER,
                border_opacity: resolved.border_opacity,
                border_width: resolved.border_width,
                top_highlight_token: Token::NONE,
                shadow_scale: resolved.shadow_scale,
                acrylic_preset: Some(AcrylicPreset::Transient),
                blur_radius: resolved.blur_radius,
                saturation: resolved.saturation,
                luminosity_opacity: resolved.luminosity_opacity,
                noise_opacity: resolved.noise_opacity,
                tab_active_style: resolved.tab_active_style,
            },
            (SurfaceStyle::Acrylic, SurfaceRole::Panel) => Self {
                role,
                effective_style: SurfaceStyle::Acrylic,
                fill_token: Token::FLOATING_GLASS_PANEL_TINT,
                fill_opacity: resolved.panel_tint_srgb[3],
                tint_srgb: Some(resolved.panel_tint_srgb),
                border_token: Token::FLOATING_GLASS_BORDER,
                border_opacity: resolved.border_opacity,
                border_width: resolved.border_width,
                top_highlight_token: Token::NONE,
                shadow_scale: resolved.shadow_scale,
                acrylic_preset: Some(AcrylicPreset::Pane),
                blur_radius: resolved.blur_radius,
                saturation: resolved.saturation,
                luminosity_opacity: resolved.luminosity_opacity,
                noise_opacity: resolved.noise_opacity,
                tab_active_style: resolved.tab_active_style,
            },
            (SurfaceStyle::Translucent, SurfaceRole::Overlay) => Self {
                role,
                effective_style: SurfaceStyle::Translucent,
                fill_token: Token::FLOATING_GLASS_TINT,
                fill_opacity: resolved.tint_srgb[3],
                tint_srgb: Some(resolved.tint_srgb),
                border_token: Token::FLOATING_GLASS_BORDER,
                border_opacity: resolved.border_opacity,
                border_width: resolved.border_width,
                top_highlight_token: Token::NONE,
                shadow_scale: resolved.shadow_scale,
                acrylic_preset: None,
                blur_radius: 0.0,
                saturation: 1.0,
                luminosity_opacity: 0.0,
                noise_opacity: 0.0,
                tab_active_style: resolved.tab_active_style,
            },
            (SurfaceStyle::Translucent, SurfaceRole::Panel) => Self {
                role,
                effective_style: SurfaceStyle::Translucent,
                fill_token: Token::FLOATING_GLASS_PANEL_TINT,
                fill_opacity: resolved.panel_tint_srgb[3],
                tint_srgb: Some(resolved.panel_tint_srgb),
                border_token: Token::FLOATING_GLASS_BORDER,
                border_opacity: resolved.border_opacity,
                border_width: resolved.border_width,
                top_highlight_token: Token::NONE,
                shadow_scale: resolved.shadow_scale,
                acrylic_preset: None,
                blur_radius: 0.0,
                saturation: 1.0,
                luminosity_opacity: 0.0,
                noise_opacity: 0.0,
                tab_active_style: resolved.tab_active_style,
            },
            (effective_style, _) => {
                let mut base =
                    Self::resolve(theme, effective_style, role, system_transparency_enabled);
                base.tab_active_style = resolved.tab_active_style;
                base
            }
        }
    }

    #[must_use]
    pub fn resolve_floating(
        theme: ThemeKind,
        style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
        preset: FloatingTintPreset,
        floating: FloatingSurfaceRecipe,
    ) -> Self {
        let resolved = floating.resolve(preset, theme, style, system_transparency_enabled);
        Self::from_floating(role, resolved, theme, system_transparency_enabled)
    }

    #[must_use]
    pub const fn apply_a11y_degradation(
        mut self,
        theme: ThemeKind,
        system_transparency_enabled: bool,
    ) -> Self {
        let is_hc = matches!(theme, ThemeKind::HighContrast);
        if !is_hc && system_transparency_enabled {
            return self;
        }
        self.effective_style = SurfaceStyle::Solid;
        self.fill_opacity = 1.0;
        if let Some(mut tint) = self.tint_srgb {
            tint[3] = 1.0;
            self.tint_srgb = Some(tint);
        }
        self.acrylic_preset = None;
        self.blur_radius = 0.0;
        self.saturation = 1.0;
        self.luminosity_opacity = 0.0;
        self.noise_opacity = 0.0;
        if is_hc {
            self.border_opacity = 1.0;
            if self.border_width < 1.0 {
                self.border_width = 1.0;
            }
        }
        self
    }

    #[must_use]
    pub const fn effective_blur_radius(self) -> Option<f32> {
        match self.acrylic_preset {
            Some(_) if self.blur_radius > 0.0 => Some(self.blur_radius),
            Some(preset) => Some(preset.default_blur()),
            None => None,
        }
    }

    #[must_use]
    pub const fn uses_backdrop(self) -> bool {
        self.acrylic_preset.is_some() && self.blur_radius > 0.0
    }

    #[must_use]
    pub const fn is_opaque(self) -> bool {
        self.fill_opacity >= 1.0 && self.acrylic_preset.is_none()
    }

    #[must_use]
    pub const fn to_recipe(self) -> SurfaceRecipe {
        SurfaceRecipe {
            fill_token: self.fill_token,
            fill_opacity: self.fill_opacity,
            border_token: self.border_token,
            border_width: self.border_width,
            top_highlight_token: self.top_highlight_token,
            shadow_scale: self.shadow_scale,
            acrylic_preset: self.acrylic_preset,
            blur_radius: if self.acrylic_preset.is_some() {
                Some(self.blur_radius)
            } else {
                None
            },
        }
    }
}

impl From<ResolvedSurface> for SurfaceRecipe {
    fn from(surface: ResolvedSurface) -> Self {
        surface.to_recipe()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceRecipe {
    pub fill_token: Token,
    pub fill_opacity: f32,
    pub border_token: Token,
    pub border_width: f32,
    pub top_highlight_token: Token,
    pub shadow_scale: f32,
    pub acrylic_preset: Option<AcrylicPreset>,
    pub blur_radius: Option<f32>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SurfaceOverride {
    Style(SurfaceStyle),
}

impl SurfaceRecipe {
    #[must_use]
    pub const fn resolve_surface(
        theme: ThemeKind,
        style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
    ) -> ResolvedSurface {
        ResolvedSurface::resolve(theme, style, role, system_transparency_enabled)
    }

    #[must_use]
    pub const fn resolve_surface_with_override(
        theme: ThemeKind,
        global_style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
        surface_override: Option<SurfaceOverride>,
    ) -> ResolvedSurface {
        ResolvedSurface::resolve_with_override(
            theme,
            global_style,
            role,
            system_transparency_enabled,
            surface_override,
        )
    }

    #[must_use]
    pub fn resolve_floating_surface(
        theme: ThemeKind,
        style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
        preset: FloatingTintPreset,
        floating: FloatingSurfaceRecipe,
    ) -> ResolvedSurface {
        ResolvedSurface::resolve_floating(
            theme,
            style,
            role,
            system_transparency_enabled,
            preset,
            floating,
        )
    }

    #[must_use]
    pub const fn resolve(
        theme: ThemeKind,
        style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
    ) -> Self {
        ResolvedSurface::resolve(theme, style, role, system_transparency_enabled).to_recipe()
    }

    #[must_use]
    pub const fn resolve_with_override(
        theme: ThemeKind,
        global_style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
        surface_override: Option<SurfaceOverride>,
    ) -> Self {
        ResolvedSurface::resolve_with_override(
            theme,
            global_style,
            role,
            system_transparency_enabled,
            surface_override,
        )
        .to_recipe()
    }

    #[must_use]
    pub const fn effective_blur_radius(self) -> Option<f32> {
        match (self.acrylic_preset, self.blur_radius) {
            (Some(_), Some(r)) => Some(r),
            (Some(preset), None) => Some(preset.default_blur()),
            (None, _) => None,
        }
    }

    #[must_use]
    pub fn resolve_floating(
        theme: ThemeKind,
        style: SurfaceStyle,
        role: SurfaceRole,
        system_transparency_enabled: bool,
        preset: FloatingTintPreset,
        floating: FloatingSurfaceRecipe,
    ) -> Self {
        ResolvedSurface::resolve_floating(
            theme,
            style,
            role,
            system_transparency_enabled,
            preset,
            floating,
        )
        .to_recipe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_surface_style_is_acrylic() {
        assert_eq!(SurfaceStyle::default(), SurfaceStyle::Acrylic);
        assert_eq!(SurfaceRole::default(), SurfaceRole::Card);
    }

    #[test]
    fn acrylic_card_has_zero_blur_and_no_top_highlight_while_panel_and_overlay_blur() {
        for theme in [ThemeKind::Light, ThemeKind::Dark] {
            let card =
                SurfaceRecipe::resolve(theme, SurfaceStyle::Acrylic, SurfaceRole::Card, true);
            assert_eq!(card.acrylic_preset, None);
            assert_eq!(card.effective_blur_radius(), None);
            assert_eq!(card.fill_opacity, 1.0);
            assert_eq!(card.top_highlight_token, Token::NONE);
            assert_eq!(card.shadow_scale, 1.0);

            let panel =
                SurfaceRecipe::resolve(theme, SurfaceStyle::Acrylic, SurfaceRole::Panel, true);
            assert_eq!(panel.acrylic_preset, Some(AcrylicPreset::Pane));
            assert_eq!(
                panel.effective_blur_radius(),
                Some(AcrylicPreset::Pane.default_blur())
            );
            assert!(panel.fill_opacity > 0.0 && panel.fill_opacity < 1.0);

            let overlay =
                SurfaceRecipe::resolve(theme, SurfaceStyle::Acrylic, SurfaceRole::Overlay, true);
            assert_eq!(overlay.acrylic_preset, Some(AcrylicPreset::Transient));
            assert_eq!(
                overlay.effective_blur_radius(),
                Some(AcrylicPreset::Transient.default_blur())
            );
            assert!(overlay.fill_opacity > 0.0 && overlay.fill_opacity < 1.0);
            let expected_overlay_opacity = if matches!(theme, ThemeKind::Light) {
                0.08
            } else {
                0.04
            };
            assert!((overlay.fill_opacity - expected_overlay_opacity).abs() < 1e-6);
        }
    }

    #[test]
    fn non_acrylic_styles_never_request_blur_and_flat_zeroes_shadow() {
        for theme in [ThemeKind::Light, ThemeKind::Dark] {
            for role in SurfaceRole::ALL {
                let solid = SurfaceRecipe::resolve(theme, SurfaceStyle::Solid, role, true);
                assert_eq!(solid.acrylic_preset, None);
                assert_eq!(solid.fill_opacity, 1.0);
                assert_eq!(solid.shadow_scale, 1.0);
                assert_eq!(solid.top_highlight_token, Token::NONE);

                let translucent =
                    SurfaceRecipe::resolve(theme, SurfaceStyle::Translucent, role, true);
                assert_eq!(translucent.acrylic_preset, None);
                if matches!(role, SurfaceRole::Card | SurfaceRole::Dialog) {
                    assert_eq!(translucent.fill_opacity, 1.0);
                } else {
                    assert!(translucent.fill_opacity > 0.5 && translucent.fill_opacity < 1.0);
                }
                assert_eq!(translucent.shadow_scale, 1.0);

                let flat = SurfaceRecipe::resolve(theme, SurfaceStyle::Flat, role, true);
                assert_eq!(flat.acrylic_preset, None);
                assert_eq!(flat.fill_opacity, 1.0);
                assert_eq!(flat.shadow_scale, 0.0);
                assert_eq!(flat.top_highlight_token, Token::NONE);
            }
        }
    }

    #[test]
    fn high_contrast_and_system_transparency_off_always_degrade_to_solid() {
        for style in SurfaceStyle::ALL {
            for role in SurfaceRole::ALL {
                let hc = SurfaceRecipe::resolve(ThemeKind::HighContrast, style, role, true);
                let hc_solid = SurfaceRecipe::resolve(
                    ThemeKind::HighContrast,
                    SurfaceStyle::Solid,
                    role,
                    true,
                );
                assert_eq!(hc, hc_solid);
                assert_eq!(hc.fill_opacity, 1.0);
                assert_eq!(hc.acrylic_preset, None);

                for theme in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
                    let off = SurfaceRecipe::resolve(theme, style, role, false);
                    let expected = SurfaceRecipe::resolve(theme, SurfaceStyle::Solid, role, true);
                    assert_eq!(off, expected);
                    assert_eq!(off.fill_opacity, 1.0);
                    assert_eq!(off.acrylic_preset, None);
                }
            }
        }
    }

    #[test]
    fn surface_override_isolates_widget_from_global_style_changes_and_honors_a11y_gates() {
        for global_style in SurfaceStyle::ALL {
            let resolved_solid = SurfaceRecipe::resolve_with_override(
                ThemeKind::Dark,
                global_style,
                SurfaceRole::Overlay,
                true,
                Some(SurfaceOverride::Style(SurfaceStyle::Solid)),
            );
            assert_eq!(
                resolved_solid,
                SurfaceRecipe::resolve(
                    ThemeKind::Dark,
                    SurfaceStyle::Solid,
                    SurfaceRole::Overlay,
                    true
                )
            );

            let resolved_translucent = SurfaceRecipe::resolve_with_override(
                ThemeKind::Light,
                global_style,
                SurfaceRole::Panel,
                true,
                Some(SurfaceOverride::Style(SurfaceStyle::Translucent)),
            );
            assert_eq!(
                resolved_translucent,
                SurfaceRecipe::resolve(
                    ThemeKind::Light,
                    SurfaceStyle::Translucent,
                    SurfaceRole::Panel,
                    true
                )
            );

            let hc_override = SurfaceRecipe::resolve_with_override(
                ThemeKind::HighContrast,
                global_style,
                SurfaceRole::Overlay,
                true,
                Some(SurfaceOverride::Style(SurfaceStyle::Acrylic)),
            );
            assert_eq!(
                hc_override,
                SurfaceRecipe::resolve(
                    ThemeKind::HighContrast,
                    SurfaceStyle::Solid,
                    SurfaceRole::Overlay,
                    true
                )
            );
            assert_eq!(hc_override.top_highlight_token, Token::NONE);

            let no_trans_override = SurfaceRecipe::resolve_with_override(
                ThemeKind::Dark,
                global_style,
                SurfaceRole::Overlay,
                false,
                Some(SurfaceOverride::Style(SurfaceStyle::Acrylic)),
            );
            assert_eq!(
                no_trans_override,
                SurfaceRecipe::resolve(
                    ThemeKind::Dark,
                    SurfaceStyle::Solid,
                    SurfaceRole::Overlay,
                    false
                )
            );
            assert_eq!(no_trans_override.top_highlight_token, Token::NONE);
        }
    }

    #[test]
    fn top_highlight_activates_only_for_acrylic_and_translucent_overlay_or_panel() {
        for theme in ThemeKind::ALL {
            for style in SurfaceStyle::ALL {
                for role in SurfaceRole::ALL {
                    for system_transparency in [true, false] {
                        let recipe =
                            SurfaceRecipe::resolve(theme, style, role, system_transparency);
                        assert_eq!(
                            recipe.top_highlight_token,
                            Token::NONE,
                            "top highlight bevel must remain disabled for theme={theme:?}, style={style:?}, role={role:?}, trans={system_transparency}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn overlay_elevation_tier_maps_five_canonical_shadow_radii_in_order() {
        let expected = [
            (OverlayElevationTier::Tooltip, 8.0, "tooltip"),
            (OverlayElevationTier::Menu, 18.0, "menu"),
            (OverlayElevationTier::Island, 20.0, "island"),
            (OverlayElevationTier::Flyout, 24.0, "flyout"),
            (OverlayElevationTier::Modal, 40.0, "modal"),
        ];
        assert_eq!(OverlayElevationTier::ALL.len(), expected.len());
        assert_eq!(
            OverlayElevationTier::default(),
            OverlayElevationTier::Flyout
        );

        let mut prev_radius = 0.0_f32;
        for (idx, (tier, radius, name)) in expected.into_iter().enumerate() {
            assert_eq!(OverlayElevationTier::ALL[idx], tier);
            assert_eq!(tier.shadow_radius(), radius);
            assert_eq!(tier.name(), name);
            assert!(tier.shadow_radius() > prev_radius);
            prev_radius = tier.shadow_radius();

            let json = serde_json::to_string(&tier).expect("serialize OverlayElevationTier");
            let back: OverlayElevationTier =
                serde_json::from_str(&json).expect("deserialize OverlayElevationTier");
            assert_eq!(back, tier);
        }
    }

    #[test]
    fn dark_acrylic_overlay_calibrates_fill_opacity_while_preserving_light_and_fallbacks() {
        let dark_overlay = SurfaceRecipe::resolve(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(dark_overlay.fill_token, Token::ACRYLIC_TINT_TRANSIENT);
        assert_eq!(dark_overlay.acrylic_preset, Some(AcrylicPreset::Transient));
        assert!(
            (dark_overlay.fill_opacity - 0.04).abs() < 1e-6
                && dark_overlay.fill_opacity > 0.0
                && dark_overlay.fill_opacity < 0.08,
            "dark acrylic overlay fill_opacity should stay calibrated at 0.04 for translucent mica visibility (OPT-4): {}",
            dark_overlay.fill_opacity
        );

        let light_overlay = SurfaceRecipe::resolve(
            ThemeKind::Light,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(light_overlay.fill_opacity, 0.08);
        assert_eq!(light_overlay.acrylic_preset, Some(AcrylicPreset::Transient));

        for style in SurfaceStyle::ALL {
            let hc =
                SurfaceRecipe::resolve(ThemeKind::HighContrast, style, SurfaceRole::Overlay, true);
            assert_eq!(hc.fill_opacity, 1.0);
            assert_eq!(hc.acrylic_preset, None);

            let no_trans =
                SurfaceRecipe::resolve(ThemeKind::Dark, style, SurfaceRole::Overlay, false);
            assert_eq!(no_trans.fill_opacity, 1.0);
            assert_eq!(no_trans.acrylic_preset, None);
        }
    }

    #[test]
    fn dialog_role_resolves_to_opaque_zero_blur_while_overlay_remains_unchanged() {
        for theme in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
            for style in SurfaceStyle::ALL {
                for trans in [true, false] {
                    let dialog = SurfaceRecipe::resolve(theme, style, SurfaceRole::Dialog, trans);
                    assert_eq!(dialog.fill_token, Token::ACRYLIC_FALLBACK);
                    assert_eq!(dialog.fill_opacity, 1.0);
                    assert_eq!(dialog.acrylic_preset, None);
                    assert_eq!(dialog.effective_blur_radius(), None);
                    assert_eq!(dialog.border_width, 1.0);
                    assert_eq!(dialog.top_highlight_token, Token::NONE);
                }
            }
        }

        let light_overlay = SurfaceRecipe::resolve(
            ThemeKind::Light,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(light_overlay.fill_token, Token::ACRYLIC_TINT_TRANSIENT);
        assert_eq!(light_overlay.fill_opacity, 0.08);
        assert_eq!(light_overlay.acrylic_preset, Some(AcrylicPreset::Transient));

        let dark_overlay = SurfaceRecipe::resolve(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert_eq!(dark_overlay.fill_token, Token::ACRYLIC_TINT_TRANSIENT);
        assert_eq!(dark_overlay.fill_opacity, 0.04);
        assert_eq!(dark_overlay.acrylic_preset, Some(AcrylicPreset::Transient));
    }

    #[test]
    fn surface_style_serde_roundtrip() {
        for style in SurfaceStyle::ALL {
            let json = serde_json::to_string(&style).expect("serialize SurfaceStyle");
            let back: SurfaceStyle = serde_json::from_str(&json).expect("deserialize SurfaceStyle");
            assert_eq!(back, style);
        }
    }

    #[test]
    fn resolve_floating_uses_floating_tokens_and_degrades_on_high_contrast_or_no_transparency() {
        let dark_obsidian = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        let overlay = SurfaceRecipe::resolve_floating(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
            FloatingTintPreset::Obsidian,
            dark_obsidian,
        );
        assert_eq!(overlay.fill_token, Token::FLOATING_GLASS_TINT);
        assert_eq!(overlay.border_token, Token::FLOATING_GLASS_BORDER);
        assert!((overlay.fill_opacity - 0.74).abs() < 1e-6);
        assert_eq!(overlay.effective_blur_radius(), Some(24.0));
        assert_eq!(overlay.acrylic_preset, Some(AcrylicPreset::Transient));
        assert_eq!(overlay.top_highlight_token, Token::NONE);

        let panel = SurfaceRecipe::resolve_floating(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Panel,
            true,
            FloatingTintPreset::Obsidian,
            dark_obsidian,
        );
        assert_eq!(panel.fill_token, Token::FLOATING_GLASS_PANEL_TINT);
        assert!((panel.fill_opacity - 0.78).abs() < 1e-6);
        assert_eq!(panel.effective_blur_radius(), Some(24.0));
        assert_eq!(panel.acrylic_preset, Some(AcrylicPreset::Pane));

        let hc = SurfaceRecipe::resolve_floating(
            ThemeKind::HighContrast,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
            FloatingTintPreset::Obsidian,
            dark_obsidian,
        );
        assert_eq!(
            hc,
            SurfaceRecipe::resolve(
                ThemeKind::HighContrast,
                SurfaceStyle::Solid,
                SurfaceRole::Overlay,
                true,
            )
        );

        let no_trans = SurfaceRecipe::resolve_floating(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            false,
            FloatingTintPreset::Obsidian,
            dark_obsidian,
        );
        assert_eq!(
            no_trans,
            SurfaceRecipe::resolve(
                ThemeKind::Dark,
                SurfaceStyle::Solid,
                SurfaceRole::Overlay,
                false,
            )
        );
    }

    #[test]
    fn unified_resolved_surface_converges_standard_and_floating_paths_for_all_four_roles() {
        let dark_obsidian = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);

        for theme in ThemeKind::ALL {
            for style in SurfaceStyle::ALL {
                for role in SurfaceRole::ALL {
                    for trans in [true, false] {
                        let unified = ResolvedSurface::resolve(theme, style, role, trans);
                        let recipe = SurfaceRecipe::resolve(theme, style, role, trans);
                        assert_eq!(unified.role, role);
                        assert_eq!(unified.to_recipe(), recipe);
                        assert_eq!(
                            SurfaceRecipe::resolve_surface(theme, style, role, trans),
                            unified
                        );

                        let floating_unified = ResolvedSurface::resolve_floating(
                            theme,
                            style,
                            role,
                            trans,
                            FloatingTintPreset::Obsidian,
                            dark_obsidian,
                        );
                        let floating_recipe = SurfaceRecipe::resolve_floating(
                            theme,
                            style,
                            role,
                            trans,
                            FloatingTintPreset::Obsidian,
                            dark_obsidian,
                        );
                        assert_eq!(floating_unified.role, role);
                        assert_eq!(floating_unified.to_recipe(), floating_recipe);
                        assert_eq!(
                            dark_obsidian.resolve_for_role(
                                role,
                                FloatingTintPreset::Obsidian,
                                theme,
                                style,
                                trans,
                            ),
                            floating_unified
                        );
                        if matches!(theme, ThemeKind::HighContrast) || !trans {
                            assert_eq!(floating_unified.effective_style, SurfaceStyle::Solid);
                            assert_eq!(floating_unified.blur_radius, 0.0);
                            assert_eq!(floating_unified.fill_opacity, 1.0);
                            assert!(!floating_unified.uses_backdrop());
                            assert!(floating_unified.is_opaque());
                        }
                    }
                }
            }
        }
    }
}
