use smallvec::SmallVec;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::Rect;
use unbound_theme::{AcrylicPreset, CornerContext, ThemeKind, Token};

pub use unbound_theme::{
    FloatingSurfaceRecipe, FloatingTintPreset, OverlayElevationTier, ResolvedFloatingSurface,
    ResolvedSurface, ResolvedSurfaces, SurfaceOverride, SurfaceRecipe, SurfaceRole, SurfaceStyle,
    TabActiveStyle,
};

use crate::overlay::BackdropRequest;
use crate::primitive::instance;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceContext {
    pub theme: ThemeKind,
    pub style: SurfaceStyle,
    pub system_transparency_enabled: bool,
    pub corner: CornerContext,
    pub supports_backdrop: bool,
    pub resolved_surfaces: Option<ResolvedSurfaces>,
}

impl Default for SurfaceContext {
    fn default() -> Self {
        Self {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            corner: CornerContext::default(),
            supports_backdrop: false,
            resolved_surfaces: None,
        }
    }
}

impl SurfaceContext {
    #[must_use]
    pub const fn with_corner(mut self, corner: CornerContext) -> Self {
        self.corner = corner;
        self
    }

    #[must_use]
    pub const fn with_supports_backdrop(mut self, supports_backdrop: bool) -> Self {
        self.supports_backdrop = supports_backdrop;
        self
    }

    #[must_use]
    pub const fn with_resolved_surfaces(mut self, surfaces: ResolvedSurfaces) -> Self {
        self.resolved_surfaces = Some(surfaces);
        self
    }

    #[must_use]
    pub const fn with_resolved_theme(mut self, theme: &unbound_theme::ResolvedTheme) -> Self {
        self.resolved_surfaces = Some(theme.surfaces);
        self
    }

    #[must_use]
    pub const fn resolved_surface(&self, role: SurfaceRole) -> ResolvedSurface {
        match self.resolved_surfaces {
            Some(surfaces) => surfaces.get(role),
            None => ResolvedSurface::resolve(
                self.theme,
                self.style,
                role,
                self.system_transparency_enabled,
            ),
        }
    }

    #[must_use]
    pub fn resolve_floating_surface(
        self,
        preset: FloatingTintPreset,
        recipe: FloatingSurfaceRecipe,
    ) -> ResolvedFloatingSurface {
        recipe.resolve(
            preset,
            self.theme,
            self.style,
            self.system_transparency_enabled,
        )
    }

    #[must_use]
    pub fn resolve_floating_surface_with_override(
        self,
        preset: FloatingTintPreset,
        recipe: FloatingSurfaceRecipe,
        surface_override: Option<SurfaceOverride>,
    ) -> ResolvedFloatingSurface {
        let style = match surface_override {
            Some(SurfaceOverride::Style(locked)) => locked,
            None => self.style,
        };
        recipe.resolve(preset, self.theme, style, self.system_transparency_enabled)
    }

    #[must_use]
    pub const fn with_floating_surface(
        self,
        floating: ResolvedFloatingSurface,
    ) -> FloatingSurfaceContext {
        FloatingSurfaceContext {
            surface: self,
            floating,
        }
    }

    #[must_use]
    pub fn with_floating_recipe(
        self,
        preset: FloatingTintPreset,
        recipe: FloatingSurfaceRecipe,
    ) -> FloatingSurfaceContext {
        FloatingSurfaceContext {
            surface: self,
            floating: self.resolve_floating_surface(preset, recipe),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FloatingSurfaceContext {
    pub surface: SurfaceContext,
    pub floating: ResolvedFloatingSurface,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FloatingSurfaceSpec {
    Recipe {
        preset: FloatingTintPreset,
        recipe: FloatingSurfaceRecipe,
    },
    Resolved(ResolvedFloatingSurface),
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct FloatingBackdropMaterial {
    tint_color: [f32; 4],
    luminosity_opacity: f32,
    noise_opacity: f32,
    saturation: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceChrome {
    pub node: u64,
    pub role: SurfaceRole,
    pub rect: Rect,
    pub corner_radii: [f32; 4],
    pub elevation_shadow: f32,
    pub z: u16,
    pub fill_override: Option<Token>,
    pub border_override: Option<Token>,
    pub border_width_override: Option<f32>,
    pub surface_override: Option<SurfaceOverride>,
    pub floating_surface: Option<FloatingSurfaceSpec>,
    pub opacity: f32,
}

#[must_use]
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSurfaceChrome {
    pub recipe: SurfaceRecipe,
    pub primitives: SmallVec<[GpuPrimitiveInstance; 2]>,
    pub backdrop: Option<BackdropRequest>,
}

impl SurfaceChrome {
    #[must_use]
    pub const fn new(role: SurfaceRole, rect: Rect, z: u16) -> Self {
        Self {
            node: 0,
            role,
            rect,
            corner_radii: [8.0; 4],
            elevation_shadow: 0.0,
            z,
            fill_override: None,
            border_override: None,
            border_width_override: None,
            surface_override: None,
            floating_surface: None,
            opacity: 1.0,
        }
    }

    #[must_use]
    pub const fn card(rect: Rect, z: u16) -> Self {
        Self::new(SurfaceRole::Card, rect, z)
    }

    #[must_use]
    pub const fn panel(rect: Rect, z: u16) -> Self {
        Self::new(SurfaceRole::Panel, rect, z)
    }

    #[must_use]
    pub const fn overlay(rect: Rect, z: u16) -> Self {
        Self::new(SurfaceRole::Overlay, rect, z)
    }

    #[must_use]
    pub const fn dialog(rect: Rect, z: u16) -> Self {
        Self::new(SurfaceRole::Dialog, rect, z)
    }

    #[must_use]
    pub const fn with_node(mut self, node: u64) -> Self {
        self.node = node;
        self
    }

    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.corner_radii = [radius; 4];
        self
    }

    #[must_use]
    pub const fn with_corner_radii(mut self, corner_radii: [f32; 4]) -> Self {
        self.corner_radii = corner_radii;
        self
    }

    #[must_use]
    pub const fn with_shadow(mut self, elevation_shadow: f32) -> Self {
        self.elevation_shadow = elevation_shadow;
        self
    }

    #[must_use]
    pub const fn with_elevation(mut self, tier: OverlayElevationTier) -> Self {
        self.elevation_shadow = tier.shadow_radius();
        self
    }

    #[must_use]
    pub const fn with_fill_token(mut self, token: Token) -> Self {
        self.fill_override = Some(token);
        self
    }

    #[must_use]
    pub const fn with_border_token(mut self, token: Token) -> Self {
        self.border_override = Some(token);
        self
    }

    #[must_use]
    pub const fn with_border_width(mut self, width: f32) -> Self {
        self.border_width_override = Some(width);
        self
    }

    #[must_use]
    pub const fn with_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn with_override_opt(mut self, surface_override: Option<SurfaceOverride>) -> Self {
        self.surface_override = surface_override;
        self
    }

    #[must_use]
    pub const fn with_floating_surface(mut self, floating: ResolvedFloatingSurface) -> Self {
        self.floating_surface = Some(FloatingSurfaceSpec::Resolved(floating));
        self
    }

    #[must_use]
    pub const fn with_floating_recipe(
        mut self,
        preset: FloatingTintPreset,
        recipe: FloatingSurfaceRecipe,
    ) -> Self {
        self.floating_surface = Some(FloatingSurfaceSpec::Recipe { preset, recipe });
        self
    }

    #[must_use]
    pub const fn with_floating_spec(mut self, spec: Option<FloatingSurfaceSpec>) -> Self {
        self.floating_surface = spec;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    #[must_use = "resolved surface primitives and backdrop request must be submitted to SceneCollector"]
    pub fn resolve(&self, ctx: SurfaceContext) -> ResolvedSurfaceChrome {
        self.resolve_internal(ctx, None, self.floating_surface)
    }

    #[must_use = "resolved surface primitives and backdrop request must be submitted to SceneCollector"]
    pub fn resolve_surface(
        &self,
        surface: ResolvedSurface,
        ctx: SurfaceContext,
    ) -> ResolvedSurfaceChrome {
        self.resolve_internal(ctx, Some(surface), self.floating_surface)
    }

    #[must_use = "resolved surface primitives and backdrop request must be submitted to SceneCollector"]
    pub fn resolve_floating(&self, ctx: FloatingSurfaceContext) -> ResolvedSurfaceChrome {
        self.resolve_internal(
            ctx.surface,
            None,
            Some(FloatingSurfaceSpec::Resolved(ctx.floating)),
        )
    }

    fn resolve_internal(
        &self,
        ctx: SurfaceContext,
        explicit_surface: Option<ResolvedSurface>,
        floating_spec: Option<FloatingSurfaceSpec>,
    ) -> ResolvedSurfaceChrome {
        let mut resolved_surface = match (explicit_surface, self.surface_override) {
            (Some(surface), Some(SurfaceOverride::Style(locked))) => apply_surface_style_override(
                surface,
                locked,
                ctx.theme,
                ctx.system_transparency_enabled,
            ),
            (Some(surface), None) => surface,
            (None, Some(SurfaceOverride::Style(locked))) => match ctx.resolved_surfaces {
                Some(surfaces) => apply_surface_style_override(
                    surfaces.get(self.role),
                    locked,
                    ctx.theme,
                    ctx.system_transparency_enabled,
                ),
                None => ResolvedSurface::resolve(
                    ctx.theme,
                    locked,
                    self.role,
                    ctx.system_transparency_enabled,
                ),
            },
            (None, None) => ctx.resolved_surface(self.role),
        };

        let a11y_forced_solid =
            matches!(ctx.theme, ThemeKind::HighContrast) || !ctx.system_transparency_enabled;
        if a11y_forced_solid {
            resolved_surface =
                resolved_surface.apply_a11y_degradation(ctx.theme, ctx.system_transparency_enabled);
        }

        if !ctx.supports_backdrop && resolved_surface.acrylic_preset.is_some() {
            let fallback = ResolvedSurface::resolve(
                ctx.theme,
                SurfaceStyle::Solid,
                self.role,
                ctx.system_transparency_enabled,
            );
            resolved_surface.effective_style = SurfaceStyle::Solid;
            resolved_surface.acrylic_preset = None;
            resolved_surface.blur_radius = 0.0;
            resolved_surface.fill_opacity = 1.0;
            resolved_surface.luminosity_opacity = 0.0;
            resolved_surface.noise_opacity = 0.0;
            if matches!(
                resolved_surface.fill_token,
                Token::ACRYLIC_TINT_TRANSIENT
                    | Token::FLOATING_GLASS_TINT
                    | Token::FLOATING_GLASS_PANEL_TINT
            ) {
                resolved_surface.fill_token = fallback.fill_token;
            }
        }

        let mut recipe = SurfaceRecipe {
            fill_token: resolved_surface.fill_token,
            fill_opacity: resolved_surface.fill_opacity,
            border_token: resolved_surface.border_token,
            border_width: resolved_surface.border_width,
            top_highlight_token: resolved_surface.top_highlight_token,
            shadow_scale: resolved_surface.shadow_scale,
            acrylic_preset: resolved_surface.acrylic_preset,
            blur_radius: (resolved_surface.blur_radius > 0.0)
                .then_some(resolved_surface.blur_radius),
        };

        let requested_style = match self.surface_override {
            Some(SurfaceOverride::Style(locked)) => locked,
            None => resolved_surface.effective_style,
        };
        let hard_degraded = a11y_forced_solid
            || (!ctx.supports_backdrop && matches!(requested_style, SurfaceStyle::Acrylic));
        let effective_style = if hard_degraded {
            SurfaceStyle::Solid
        } else {
            requested_style
        };

        let mut floating_material =
            if matches!(resolved_surface.effective_style, SurfaceStyle::Acrylic)
                && resolved_surface.acrylic_preset.is_some()
                && (resolved_surface.tint_srgb.is_some()
                    || resolved_surface.luminosity_opacity > 0.0
                    || resolved_surface.noise_opacity > 0.0
                    || (resolved_surface.saturation - 1.0).abs() > f32::EPSILON)
            {
                Some(FloatingBackdropMaterial {
                    tint_color: resolved_surface.tint_srgb.unwrap_or([
                        0.0,
                        0.0,
                        0.0,
                        resolved_surface.fill_opacity,
                    ]),
                    luminosity_opacity: resolved_surface.luminosity_opacity,
                    noise_opacity: resolved_surface.noise_opacity,
                    saturation: resolved_surface.saturation,
                })
            } else {
                None
            };
        if let Some(spec) = floating_spec
            && matches!(self.role, SurfaceRole::Overlay | SurfaceRole::Panel)
        {
            let mut resolved_floating = match spec {
                FloatingSurfaceSpec::Recipe {
                    preset,
                    recipe: floating_recipe,
                } => floating_recipe.resolve(
                    preset,
                    ctx.theme,
                    effective_style,
                    ctx.system_transparency_enabled,
                ),
                FloatingSurfaceSpec::Resolved(mut resolved) => {
                    if hard_degraded {
                        resolved.effective_style = SurfaceStyle::Solid;
                        resolved.blur_radius = 0.0;
                        resolved.tint_srgb[3] = 1.0;
                        resolved.panel_tint_srgb[3] = 1.0;
                        resolved.luminosity_opacity = 0.0;
                        resolved.noise_opacity = 0.0;
                        if matches!(ctx.theme, ThemeKind::HighContrast) {
                            resolved.border_width = resolved.border_width.max(1.0);
                        }
                    } else if matches!(effective_style, SurfaceStyle::Flat) {
                        resolved.effective_style = SurfaceStyle::Flat;
                        resolved.blur_radius = 0.0;
                        resolved.shadow_scale = 0.0;
                    } else if matches!(effective_style, SurfaceStyle::Solid) {
                        resolved.effective_style = SurfaceStyle::Solid;
                        resolved.blur_radius = 0.0;
                    }
                    resolved
                }
            };

            if hard_degraded {
                resolved_floating.effective_style = SurfaceStyle::Solid;
                resolved_floating.blur_radius = 0.0;
            }

            match resolved_floating.effective_style {
                SurfaceStyle::Acrylic => {
                    let (fill_token, tint_color, acrylic_preset) = match self.role {
                        SurfaceRole::Overlay => (
                            Token::FLOATING_GLASS_TINT,
                            resolved_floating.tint_srgb,
                            AcrylicPreset::Transient,
                        ),
                        SurfaceRole::Panel => (
                            Token::FLOATING_GLASS_PANEL_TINT,
                            resolved_floating.panel_tint_srgb,
                            AcrylicPreset::Pane,
                        ),
                        SurfaceRole::Card | SurfaceRole::Dialog => unreachable!(),
                    };
                    recipe.fill_token = fill_token;
                    recipe.fill_opacity = tint_color[3];
                    recipe.border_token = Token::FLOATING_GLASS_BORDER;
                    recipe.border_width = resolved_floating.border_width;
                    recipe.shadow_scale = resolved_floating.shadow_scale;
                    recipe.acrylic_preset = Some(acrylic_preset);
                    recipe.blur_radius = Some(resolved_floating.blur_radius);
                    floating_material = Some(FloatingBackdropMaterial {
                        tint_color,
                        luminosity_opacity: resolved_floating.luminosity_opacity,
                        noise_opacity: resolved_floating.noise_opacity,
                        saturation: resolved_floating.saturation,
                    });
                }
                SurfaceStyle::Translucent => {
                    let (fill_token, tint_color) = match self.role {
                        SurfaceRole::Overlay => {
                            (Token::FLOATING_GLASS_TINT, resolved_floating.tint_srgb)
                        }
                        SurfaceRole::Panel => (
                            Token::FLOATING_GLASS_PANEL_TINT,
                            resolved_floating.panel_tint_srgb,
                        ),
                        SurfaceRole::Card | SurfaceRole::Dialog => unreachable!(),
                    };
                    recipe.fill_token = fill_token;
                    recipe.fill_opacity = tint_color[3];
                    recipe.border_token = Token::FLOATING_GLASS_BORDER;
                    recipe.border_width = resolved_floating.border_width;
                    recipe.shadow_scale = resolved_floating.shadow_scale;
                    recipe.acrylic_preset = None;
                    recipe.blur_radius = None;
                }
                SurfaceStyle::Solid => {
                    recipe.acrylic_preset = None;
                    recipe.blur_radius = None;
                    recipe.fill_opacity = 1.0;
                    recipe.shadow_scale = resolved_floating.shadow_scale;
                }
                SurfaceStyle::Flat => {
                    recipe.acrylic_preset = None;
                    recipe.blur_radius = None;
                    recipe.fill_opacity = 1.0;
                    recipe.shadow_scale = 0.0;
                }
            }
        }

        self.resolve_with_recipe(recipe, ctx.corner, floating_material)
    }

    fn resolve_with_recipe(
        &self,
        recipe: SurfaceRecipe,
        corner: CornerContext,
        floating_material: Option<FloatingBackdropMaterial>,
    ) -> ResolvedSurfaceChrome {
        let mut primitives = SmallVec::new();
        let mut backdrop = None;
        if self.rect.width() <= 0.0 || self.rect.height() <= 0.0 {
            return ResolvedSurfaceChrome {
                recipe,
                primitives,
                backdrop,
            };
        }

        let fill_token = self.fill_override.unwrap_or(recipe.fill_token);
        let border_token = self.border_override.unwrap_or(recipe.border_token);
        let border_width = self
            .border_width_override
            .unwrap_or(recipe.border_width)
            .max(0.0);
        let shadow = if self.elevation_shadow.is_finite()
            && self.elevation_shadow > 0.0
            && recipe.shadow_scale.is_finite()
            && recipe.shadow_scale > 0.0
        {
            self.elevation_shadow * recipe.shadow_scale
        } else {
            0.0
        };

        let opacity = if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let resolved_corner = corner.resolve_radii(self.corner_radii, false);
        let mut base = instance(
            self.rect,
            resolved_corner.radii,
            fill_token,
            border_token,
            border_width,
            shadow,
            PrimType::RoundedRect,
            SubElement::Background,
            self.z,
        );
        base.set_corner_n(resolved_corner.corner_n);
        base.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            self.z,
            (recipe.fill_opacity.clamp(0.0, 1.0) * opacity).clamp(0.0, 1.0),
        );
        primitives.push(base);

        if opacity > 0.0 {
            if let (Some(preset), Some(blur)) =
                (recipe.acrylic_preset, recipe.effective_blur_radius())
            {
                if blur.is_finite() && blur > 0.0 {
                    if let Some(mut req) = BackdropRequest::acrylic(self.node, self.rect, preset) {
                        req.blur = blur;
                        req = req
                            .with_corner_radii(resolved_corner.radii)
                            .with_corner_n(resolved_corner.corner_n)
                            .with_z(self.z)
                            .with_opacity(opacity);
                        if let Some(material) = floating_material {
                            req = req.with_material(
                                material.tint_color,
                                material.luminosity_opacity,
                                material.noise_opacity,
                                material.saturation,
                            );
                        }
                        backdrop = Some(req);
                    }
                }
            }
        }

        ResolvedSurfaceChrome {
            recipe,
            primitives,
            backdrop,
        }
    }
}

fn apply_surface_style_override(
    mut surface: ResolvedSurface,
    locked: SurfaceStyle,
    theme: ThemeKind,
    system_transparency_enabled: bool,
) -> ResolvedSurface {
    let locked_base =
        ResolvedSurface::resolve(theme, locked, surface.role, system_transparency_enabled);
    surface.effective_style = locked_base.effective_style;
    surface.acrylic_preset = locked_base.acrylic_preset;
    match locked_base.effective_style {
        SurfaceStyle::Acrylic => {
            if surface.blur_radius <= 0.0 {
                surface.blur_radius = locked_base.blur_radius;
            }
            if surface.fill_opacity >= 1.0 {
                surface.fill_opacity = locked_base.fill_opacity;
            }
        }
        SurfaceStyle::Translucent => {
            surface.blur_radius = 0.0;
            if surface.fill_opacity >= 1.0 {
                surface.fill_opacity = locked_base.fill_opacity;
            }
        }
        SurfaceStyle::Solid => {
            surface.blur_radius = 0.0;
            surface.fill_opacity = 1.0;
            surface.luminosity_opacity = 0.0;
            surface.noise_opacity = 0.0;
            if matches!(
                surface.fill_token,
                Token::ACRYLIC_TINT_TRANSIENT
                    | Token::FLOATING_GLASS_TINT
                    | Token::FLOATING_GLASS_PANEL_TINT
            ) {
                surface.fill_token = locked_base.fill_token;
            }
        }
        SurfaceStyle::Flat => {
            surface.blur_radius = 0.0;
            surface.fill_opacity = 1.0;
            surface.shadow_scale = 0.0;
            surface.luminosity_opacity = 0.0;
            surface.noise_opacity = 0.0;
            if matches!(
                surface.fill_token,
                Token::ACRYLIC_TINT_TRANSIENT
                    | Token::FLOATING_GLASS_TINT
                    | Token::FLOATING_GLASS_PANEL_TINT
            ) {
                surface.fill_token = locked_base.fill_token;
            }
        }
    }
    surface
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acrylic_card_emits_translucent_base_without_top_highlight_or_backdrop() {
        let chrome = SurfaceChrome::card(Rect::new(10.0, 20.0, 240.0, 120.0), 100)
            .with_node(42)
            .with_radius(8.0)
            .with_shadow(6.0);
        let resolved = chrome.resolve(SurfaceContext::default());
        assert!(resolved.backdrop.is_none());
        assert_eq!(resolved.primitives.len(), 1);
        assert_eq!(resolved.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn acrylic_overlay_and_panel_emit_backdrop_requests() {
        let backdrop_ctx = SurfaceContext::default().with_supports_backdrop(true);
        let overlay = SurfaceChrome::overlay(Rect::new(0.0, 0.0, 200.0, 160.0), 1000)
            .with_node(7)
            .with_shadow(12.0);
        let resolved_ov = overlay.resolve(backdrop_ctx);
        let bd = resolved_ov.backdrop.expect("overlay acrylic backdrop");
        assert_eq!(bd.node, 7);
        assert_eq!(bd.z, 1000);
        assert_eq!(bd.preset, unbound_theme::AcrylicPreset::Transient);

        let panel = SurfaceChrome::panel(Rect::new(0.0, 0.0, 260.0, 600.0), 200).with_node(8);
        let resolved_panel = panel.resolve(backdrop_ctx);
        let pbd = resolved_panel.backdrop.expect("panel acrylic backdrop");
        assert_eq!(pbd.preset, unbound_theme::AcrylicPreset::Pane);
    }

    #[test]
    fn default_surface_context_degrades_acrylic_to_opaque_solid_without_backdrop() {
        let default_ctx = SurfaceContext::default();
        assert!(!default_ctx.supports_backdrop);

        for theme in [ThemeKind::Light, ThemeKind::Dark] {
            let ctx = SurfaceContext {
                theme,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                supports_backdrop: false,
                ..SurfaceContext::default()
            };
            let overlay = SurfaceChrome::overlay(Rect::new(0.0, 0.0, 200.0, 160.0), 1000)
                .with_node(7)
                .with_shadow(12.0);
            let resolved_ov = overlay.resolve(ctx);
            assert!(resolved_ov.backdrop.is_none());
            assert_eq!(resolved_ov.recipe.fill_token, Token::ACRYLIC_FALLBACK);
            assert_eq!(resolved_ov.recipe.fill_opacity, 1.0);
            assert_eq!(resolved_ov.primitives[0].opacity(), 1.0);
            assert_eq!(
                resolved_ov.primitives[0].fill_token_or_uv,
                u32::from(Token::ACRYLIC_FALLBACK.raw())
            );

            let panel = SurfaceChrome::panel(Rect::new(0.0, 0.0, 260.0, 600.0), 200).with_node(8);
            let resolved_panel = panel.resolve(ctx);
            assert!(resolved_panel.backdrop.is_none());
            assert_eq!(resolved_panel.recipe.fill_token, Token::SURFACE_RAISED);
            assert_eq!(resolved_panel.recipe.fill_opacity, 1.0);
            assert_eq!(resolved_panel.primitives[0].opacity(), 1.0);
        }
    }

    #[test]
    fn flat_style_zeroes_elevation_shadow_and_degradation_falls_back_to_solid() {
        let chrome = SurfaceChrome::overlay(Rect::new(0.0, 0.0, 200.0, 160.0), 1000)
            .with_node(9)
            .with_shadow(16.0);

        let flat = chrome.resolve(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        assert!(flat.backdrop.is_none());
        assert_eq!(flat.primitives.len(), 1);
        assert_eq!(flat.primitives[0].shadow_blur, 0);
        assert_eq!(flat.primitives[0].opacity(), 1.0);

        let degraded = chrome.resolve(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: false,
            ..SurfaceContext::default()
        });
        assert!(degraded.backdrop.is_none());
        assert_eq!(degraded.primitives[0].opacity(), 1.0);
        assert_ne!(degraded.primitives[0].shadow_blur, 0);
    }
    #[test]
    fn with_opacity_modulates_primitives_and_backdrop_request() {
        let backdrop_ctx = SurfaceContext::default().with_supports_backdrop(true);
        let rect = Rect::new(0.0, 0.0, 240.0, 64.0);
        let full = SurfaceChrome::overlay(rect, 1000)
            .with_node(11)
            .resolve(backdrop_ctx);
        let full_bd = full.backdrop.expect("full acrylic backdrop");
        assert!((full_bd.opacity - 1.0).abs() < 1e-6);

        let half = SurfaceChrome::overlay(rect, 1000)
            .with_node(11)
            .with_opacity(0.5)
            .resolve(backdrop_ctx);
        let half_bd = half.backdrop.expect("half acrylic backdrop");
        assert!((half_bd.opacity - 0.5).abs() < 1e-6);
        assert!(
            (half.primitives[0].opacity() - full.primitives[0].opacity() * 0.5).abs() < 0.02,
            "base primitive opacity must scale with SurfaceChrome::with_opacity: half={}, full={}",
            half.primitives[0].opacity(),
            full.primitives[0].opacity()
        );

        let zero = SurfaceChrome::overlay(rect, 1000)
            .with_node(11)
            .with_opacity(0.0)
            .resolve(backdrop_ctx);
        assert_eq!(zero.primitives[0].opacity(), 0.0);
        assert!(zero.backdrop.is_none());

        let negative = SurfaceChrome::overlay(rect, 1000)
            .with_node(11)
            .with_opacity(-0.25)
            .resolve(backdrop_ctx);
        assert_eq!(negative.primitives[0].opacity(), 0.0);
        assert!(negative.backdrop.is_none());

        let clamped_nan = SurfaceChrome::overlay(rect, 1000)
            .with_node(11)
            .with_opacity(f32::NAN)
            .resolve(backdrop_ctx);
        assert_eq!(
            clamped_nan.backdrop.expect("nan fallback backdrop").opacity,
            1.0
        );
    }

    #[test]
    fn non_positive_or_non_finite_blur_radius_and_shadow_scale_take_zero_cost_short_path() {
        let rect = Rect::new(0.0, 0.0, 240.0, 96.0);
        let chrome = SurfaceChrome::overlay(rect, 1000)
            .with_node(19)
            .with_elevation(OverlayElevationTier::Flyout);
        let base_recipe = SurfaceRecipe::resolve(
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            SurfaceRole::Overlay,
            true,
        );
        assert!(base_recipe.acrylic_preset.is_some());

        for blur in [0.0_f32, -8.0, f32::NAN, f32::INFINITY] {
            let mut recipe = base_recipe;
            recipe.blur_radius = Some(blur);
            let resolved = chrome.resolve_with_recipe(recipe, CornerContext::default(), None);
            assert!(
                resolved.backdrop.is_none(),
                "blur_radius={blur:?} must suppress BackdropRequest"
            );
        }

        for shadow_scale in [0.0_f32, -1.0, f32::NAN, f32::INFINITY] {
            let mut recipe = base_recipe;
            recipe.shadow_scale = shadow_scale;
            let resolved = chrome.resolve_with_recipe(recipe, CornerContext::default(), None);
            assert_eq!(
                resolved.primitives[0].shadow_blur, 0,
                "shadow_scale={shadow_scale:?} must emit shadow_blur == 0"
            );
        }

        let mut negative_scale_recipe = base_recipe;
        negative_scale_recipe.shadow_scale = -1.0;
        let negative_elevation = SurfaceChrome::overlay(rect, 1000)
            .with_node(19)
            .with_shadow(-12.0)
            .resolve_with_recipe(negative_scale_recipe, CornerContext::default(), None);
        assert_eq!(negative_elevation.primitives[0].shadow_blur, 0);
    }

    #[test]
    fn floating_surface_context_forwards_material_and_preserves_zero_cost_short_path() {
        let base_ctx = SurfaceContext::default().with_supports_backdrop(true);
        let recipe = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        let floating_ctx = base_ctx.with_floating_recipe(FloatingTintPreset::Obsidian, recipe);
        let rect = Rect::new(0.0, 0.0, 280.0, 120.0);

        let resolved = SurfaceChrome::overlay(rect, 900)
            .with_node(55)
            .with_elevation(OverlayElevationTier::Flyout)
            .resolve_floating(floating_ctx);
        let bd = resolved.backdrop.expect("floating overlay backdrop");
        assert_eq!(bd.blur, floating_ctx.floating.blur_radius);
        assert_eq!(bd.tint_color, Some(floating_ctx.floating.tint_srgb));
        assert_eq!(
            bd.luminosity_opacity,
            Some(floating_ctx.floating.luminosity_opacity)
        );
        assert_eq!(bd.noise_opacity, Some(floating_ctx.floating.noise_opacity));
        assert_eq!(bd.saturation, Some(floating_ctx.floating.saturation));
        assert_eq!(resolved.recipe.fill_token, Token::FLOATING_GLASS_TINT);
        assert_eq!(resolved.recipe.border_token, Token::FLOATING_GLASS_BORDER);

        let zero_opacity = SurfaceChrome::overlay(rect, 900)
            .with_node(55)
            .with_opacity(0.0)
            .resolve_floating(floating_ctx);
        assert!(zero_opacity.backdrop.is_none());

        let mut zero_blur_floating = floating_ctx.floating;
        zero_blur_floating.blur_radius = 0.0;
        zero_blur_floating.shadow_scale = 0.0;
        let zero_blur_resolved = SurfaceChrome::overlay(rect, 900)
            .with_node(55)
            .with_elevation(OverlayElevationTier::Flyout)
            .resolve_floating(base_ctx.with_floating_surface(zero_blur_floating));
        assert!(zero_blur_resolved.backdrop.is_none());
        assert_eq!(zero_blur_resolved.primitives[0].shadow_blur, 0);

        let hc_ctx = SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        };
        let hc_resolved = SurfaceChrome::overlay(rect, 900)
            .with_node(55)
            .resolve_floating(hc_ctx.with_floating_surface(floating_ctx.floating));
        assert!(hc_resolved.backdrop.is_none());
        assert_eq!(hc_resolved.primitives[0].opacity(), 1.0);
        assert_eq!(hc_resolved.recipe.fill_token, Token::ACRYLIC_FALLBACK);

        let no_trans_ctx = SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: false,
            supports_backdrop: true,
            ..SurfaceContext::default()
        };
        let no_trans_resolved = SurfaceChrome::overlay(rect, 900)
            .with_node(55)
            .resolve_floating(no_trans_ctx.with_floating_surface(floating_ctx.floating));
        assert!(no_trans_resolved.backdrop.is_none());
        assert_eq!(no_trans_resolved.primitives[0].opacity(), 1.0);
        assert_eq!(no_trans_resolved.recipe.fill_token, Token::ACRYLIC_FALLBACK);
    }

    #[test]
    fn with_elevation_maps_five_canonical_tiers_and_flat_zeroes_shadow() {
        let rect = Rect::new(0.0, 0.0, 220.0, 120.0);
        let expected = [
            (OverlayElevationTier::Tooltip, 8.0_f32),
            (OverlayElevationTier::Menu, 18.0_f32),
            (OverlayElevationTier::Island, 20.0_f32),
            (OverlayElevationTier::Flyout, 24.0_f32),
            (OverlayElevationTier::Modal, 40.0_f32),
        ];
        for (tier, radius) in expected {
            let chrome = SurfaceChrome::overlay(rect, 100)
                .with_node(21)
                .with_elevation(tier);
            assert_eq!(chrome.elevation_shadow, radius);

            let acrylic = chrome.resolve(SurfaceContext::default());
            assert_ne!(acrylic.primitives[0].shadow_blur, 0);

            let flat = chrome.resolve(SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Flat,
                system_transparency_enabled: true,
                ..SurfaceContext::default()
            });
            assert_eq!(flat.primitives[0].shadow_blur, 0);
        }
    }

    #[test]
    fn surface_chrome_consumes_resolved_surfaces_and_enforces_l2_hard_degradation_all_four_roles() {
        let mut file = unbound_theme::ThemeFile::new(unbound_theme::ThemeMeta::new(
            "m3-t4-surfaces",
            "M3-T4 Surfaces",
        ));
        file.surfaces.card = Some(unbound_theme::ThemeSurfacePatch {
            border_width: Some(2.0),
            ..unbound_theme::ThemeSurfacePatch::default()
        });
        file.surfaces.dialog = Some(unbound_theme::ThemeSurfacePatch {
            border_width: Some(1.75),
            ..unbound_theme::ThemeSurfacePatch::default()
        });
        file.surfaces.panel = Some(unbound_theme::ThemeSurfacePatch {
            surface_style: Some(SurfaceStyle::Acrylic),
            blur_radius: Some(26.0),
            border_width: Some(1.5),
            ..unbound_theme::ThemeSurfacePatch::default()
        });
        file.surfaces.overlay = Some(unbound_theme::ThemeSurfacePatch {
            surface_style: Some(SurfaceStyle::Acrylic),
            blur_radius: Some(30.0),
            border_width: Some(1.25),
            ..unbound_theme::ThemeSurfacePatch::default()
        });

        let resolve_ctx = unbound_theme::ThemeResolveContext::new(
            unbound_theme::AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        );
        let (resolved_theme, _) = unbound_theme::resolve_theme_file(
            &file,
            &unbound_theme::ThemeSet::default_set(),
            resolve_ctx,
        );
        let ctx = SurfaceContext::default()
            .with_supports_backdrop(true)
            .with_resolved_theme(&resolved_theme);
        let rect = Rect::new(0.0, 0.0, 240.0, 140.0);

        let card = SurfaceChrome::card(rect, 10).with_node(1).resolve(ctx);
        assert_eq!(card.recipe.border_width, 2.0);
        assert!(card.backdrop.is_none());

        let dialog = SurfaceChrome::dialog(rect, 20).with_node(2).resolve(ctx);
        assert_eq!(dialog.recipe.border_width, 1.75);
        assert!(dialog.backdrop.is_none());

        let panel = SurfaceChrome::panel(rect, 30).with_node(3).resolve(ctx);
        assert_eq!(panel.recipe.border_width, 1.5);
        assert_eq!(panel.backdrop.as_ref().expect("panel backdrop").blur, 26.0);

        let overlay = SurfaceChrome::overlay(rect, 40).with_node(4).resolve(ctx);
        assert_eq!(overlay.recipe.border_width, 1.25);
        assert_eq!(
            overlay.backdrop.as_ref().expect("overlay backdrop").blur,
            30.0
        );

        let hc_ctx = SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            resolved_surfaces: Some(resolved_theme.surfaces),
            ..SurfaceContext::default()
        };
        let no_trans_ctx = SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: false,
            supports_backdrop: true,
            resolved_surfaces: Some(resolved_theme.surfaces),
            ..SurfaceContext::default()
        };
        for degraded_ctx in [hc_ctx, no_trans_ctx] {
            for role in [
                SurfaceRole::Card,
                SurfaceRole::Dialog,
                SurfaceRole::Panel,
                SurfaceRole::Overlay,
            ] {
                let resolved = SurfaceChrome::new(role, rect, 50)
                    .with_node(99)
                    .resolve(degraded_ctx);
                assert!(resolved.backdrop.is_none());
                assert!(resolved.recipe.blur_radius.is_none());
                assert_eq!(resolved.recipe.fill_opacity, 1.0);
                assert_eq!(resolved.primitives[0].opacity(), 1.0);
                if matches!(degraded_ctx.theme, ThemeKind::HighContrast) {
                    assert!(resolved.recipe.border_width >= 1.0);
                }
            }
        }
    }
}
