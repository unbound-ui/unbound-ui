use serde::{Deserialize, Serialize};
use unbound_math::color::Color;

use crate::corner::CornerContext;
use crate::floating_metrics::{FloatingMetrics, FloatingMetricsInput};
use crate::floating_surface::{
    FLOATING_BLUR_MAX, FLOATING_BLUR_MIN, FLOATING_BORDER_OPACITY_MAX, FLOATING_BORDER_OPACITY_MIN,
    FLOATING_BORDER_WIDTH_MAX, FLOATING_BORDER_WIDTH_MIN, FLOATING_LUMINOSITY_OPACITY_MAX,
    FLOATING_LUMINOSITY_OPACITY_MIN, FLOATING_NOISE_OPACITY_MAX, FLOATING_NOISE_OPACITY_MIN,
    FLOATING_PANEL_ALPHA_MAX, FLOATING_SATURATION_MAX, FLOATING_SATURATION_MIN,
    FLOATING_SURFACE_OPACITY_MAX, FLOATING_SURFACE_OPACITY_MIN, FloatingSurfaceRecipe,
    FloatingTintPreset, ResolvedFloatingSurface, TabActiveStyle,
};
use crate::{Palette, SurfaceStyle, ThemeKind, Token};

pub const DIAG_L0_CLAMPED: &str = "L0_CLAMPED";
pub const DIAG_L1_TEXT_CONTRAST: &str = "L1_WCAG_TEXT_CONTRAST";
pub const DIAG_L1_TAB_ACTIVE_CONTRAST: &str = "L1_WCAG_TAB_ACTIVE_CONTRAST";
pub const DIAG_L1_UI_CONTRAST: &str = "L1_WCAG_UI_CONTRAST";
pub const DIAG_L1_TRANSLUCENT_VISIBILITY: &str = "L1_TRANSLUCENT_VISIBILITY_FLOOR";
pub const DIAG_L1_LOW_OPACITY_LOW_BLUR: &str = "L1_LOW_OPACITY_LOW_BLUR";
pub const DIAG_L1_DARK_HIGH_SAT_MUDDY: &str = "L1_DARK_HIGH_SATURATION_MUDDY";
pub const DIAG_L1_METRICS_WRAP_OVERFLOW: &str = "L1_METRICS_WRAP_OVERFLOW";
pub const DIAG_L2_A11Y_DEGRADED: &str = "L2_ACCESSIBILITY_DEGRADED";

pub const WCAG_TEXT_CONTRAST_MIN: f32 = 4.5;
pub const WCAG_UI_CONTRAST_MIN: f32 = 3.0;
pub const ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA: f32 = 0.44;
pub const ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA: f32 = 0.32;
pub const ADR_0127_DARK_MAX_CHROMA_U8: f32 = 64.0;
pub const L1_LOW_OPACITY_THRESHOLD: f32 = 0.45;
pub const L1_LOW_BLUR_THRESHOLD: f32 = 12.0;
pub const L1_MIN_PANEL_INNER_WIDTH: f32 = 120.0;
pub const L1_MIN_DOCK_INNER_WIDTH: f32 = 100.0;

const EPSILON: f32 = 1e-5;
const ADR_0127_CHROMATIC_PROBES: [(&str, [f32; 3]); 2] = [
    ("error-red", [1.0, 153.0 / 255.0, 164.0 / 255.0]),
    (
        "success-green",
        [108.0 / 255.0, 203.0 / 255.0, 95.0 / 255.0],
    ),
];

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDiagnostic {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub path: String,
    pub detail: String,
    pub suggestion: Option<String>,
}

impl ThemeDiagnostic {
    #[must_use]
    pub fn new(
        severity: DiagnosticSeverity,
        code: impl Into<String>,
        path: impl Into<String>,
        detail: impl Into<String>,
        suggestion: Option<String>,
    ) -> Self {
        Self {
            severity,
            code: code.into(),
            path: path.into(),
            detail: detail.into(),
            suggestion,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDiagnostics {
    pub items: Vec<ThemeDiagnostic>,
}

impl ThemeDiagnostics {
    #[must_use]
    pub const fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn push(&mut self, diagnostic: ThemeDiagnostic) {
        self.items.push(diagnostic);
    }

    pub fn extend(&mut self, other: Self) {
        self.items.extend(other.items);
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.severity == DiagnosticSeverity::Error)
    }

    #[must_use]
    pub fn has_warnings(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.severity == DiagnosticSeverity::Warning)
    }

    #[must_use]
    pub fn error_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.severity == DiagnosticSeverity::Error)
            .count()
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.severity == DiagnosticSeverity::Warning)
            .count()
    }

    #[must_use]
    pub fn info_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.severity == DiagnosticSeverity::Info)
            .count()
    }

    #[must_use]
    pub fn passed(&self) -> bool {
        !self.has_errors()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AccessibilityContext {
    pub theme_kind: ThemeKind,
    pub system_transparency_enabled: bool,
}

impl AccessibilityContext {
    #[must_use]
    pub const fn new(theme_kind: ThemeKind, system_transparency_enabled: bool) -> Self {
        Self {
            theme_kind,
            system_transparency_enabled,
        }
    }

    #[must_use]
    pub const fn forces_solid(self) -> bool {
        matches!(self.theme_kind, ThemeKind::HighContrast) || !self.system_transparency_enabled
    }
}

#[derive(Clone, Debug)]
pub struct ThemeValidationInput<'a> {
    pub preset: FloatingTintPreset,
    pub surface_style: SurfaceStyle,
    pub recipe: FloatingSurfaceRecipe,
    pub metrics_input: FloatingMetricsInput,
    pub corner_ctx: CornerContext,
    pub dpi_scale: f32,
    pub palette: &'a Palette,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedThemeResolution {
    pub clamped_recipe: FloatingSurfaceRecipe,
    pub surface: ResolvedFloatingSurface,
    pub metrics: FloatingMetrics,
    pub diagnostics: ThemeDiagnostics,
}

fn srgb_channel_to_linear(c: f32) -> f32 {
    let clamped = c.clamp(0.0, 1.0);
    if clamped <= 0.04045 {
        clamped / 12.92
    } else {
        ((clamped + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_rgba_to_linear_color(rgba: [f32; 4]) -> Color {
    Color::new(
        srgb_channel_to_linear(rgba[0]),
        srgb_channel_to_linear(rgba[1]),
        srgb_channel_to_linear(rgba[2]),
        rgba[3].clamp(0.0, 1.0),
    )
}

fn composite_over_opaque(foreground: Color, background: Color) -> Color {
    let a = if foreground.a.is_finite() {
        foreground.a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let inv = 1.0 - a;
    let bg_r = if background.r.is_finite() {
        background.r.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bg_g = if background.g.is_finite() {
        background.g.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bg_b = if background.b.is_finite() {
        background.b.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fg_r = if foreground.r.is_finite() {
        foreground.r.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fg_g = if foreground.g.is_finite() {
        foreground.g.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fg_b = if foreground.b.is_finite() {
        foreground.b.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Color::new(
        (fg_r * a + bg_r * inv).clamp(0.0, 1.0),
        (fg_g * a + bg_g * inv).clamp(0.0, 1.0),
        (fg_b * a + bg_b * inv).clamp(0.0, 1.0),
        1.0,
    )
}

#[must_use]
pub fn wcag_contrast_ratio(foreground: Color, background: Color) -> f32 {
    let opaque_bg = Color::new(
        if background.r.is_finite() {
            background.r.clamp(0.0, 1.0)
        } else {
            0.0
        },
        if background.g.is_finite() {
            background.g.clamp(0.0, 1.0)
        } else {
            0.0
        },
        if background.b.is_finite() {
            background.b.clamp(0.0, 1.0)
        } else {
            0.0
        },
        1.0,
    );
    let effective_fg = composite_over_opaque(foreground, opaque_bg);
    let l1 = effective_fg.luminance().clamp(0.0, 1.0);
    let l2 = opaque_bg.luminance().clamp(0.0, 1.0);
    let hi = l1.max(l2);
    let lo = l1.min(l2);
    (hi + 0.05) / (lo + 0.05)
}

fn srgb_luma(c: [f32; 3]) -> f32 {
    c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114
}

fn clip_srgb_color(mut c: [f32; 3]) -> [f32; 3] {
    let l = srgb_luma(c);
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

fn set_srgb_lum(c: [f32; 3], target_l: f32) -> [f32; 3] {
    let d = target_l - srgb_luma(c);
    clip_srgb_color([c[0] + d, c[1] + d, c[2] + d])
}

fn lerp_srgb3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn simulate_backdrop_pass2_srgb(
    bg_srgb: [f32; 3],
    tint_srgb: [f32; 3],
    tint_op: f32,
    lum_op: f32,
    saturation: f32,
) -> [f32; 3] {
    let mut bg = bg_srgb;
    if saturation > 0.0 {
        let bg_l = srgb_luma(bg);
        bg = [
            (bg_l + (bg[0] - bg_l) * saturation).clamp(0.0, 1.0),
            (bg_l + (bg[1] - bg_l) * saturation).clamp(0.0, 1.0),
            (bg_l + (bg[2] - bg_l) * saturation).clamp(0.0, 1.0),
        ];
    }
    let after_lum = if lum_op > 0.0 {
        lerp_srgb3(bg, set_srgb_lum(bg, srgb_luma(tint_srgb)), lum_op)
    } else {
        bg
    };
    if tint_op > 0.0 {
        lerp_srgb3(after_lum, tint_srgb, tint_op)
    } else {
        after_lum
    }
}

fn clamp_l0_param(
    value: f32,
    min: f32,
    max: f32,
    fallback: f32,
    path: &str,
    diagnostics: &mut ThemeDiagnostics,
) -> f32 {
    if !value.is_finite() {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            path,
            format!("non-finite value replaced with {fallback:.3} (allowed {min:.3}..={max:.3})"),
            Some(format!("use a finite value within {min:.3}..={max:.3}")),
        ));
        return fallback;
    }
    let clamped = value.clamp(min, max);
    if (clamped - value).abs() > EPSILON {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            path,
            format!("value {value:.3} clamped to {clamped:.3} (allowed {min:.3}..={max:.3})"),
            Some(format!("keep {path} within {min:.3}..={max:.3}")),
        ));
    }
    clamped
}

#[must_use]
pub fn clamp_floating_surface_recipe_l0(
    recipe: FloatingSurfaceRecipe,
) -> (FloatingSurfaceRecipe, ThemeDiagnostics) {
    let mut diagnostics = ThemeDiagnostics::new();
    let blur_radius = clamp_l0_param(
        recipe.blur_radius,
        FLOATING_BLUR_MIN,
        FLOATING_BLUR_MAX,
        24.0,
        "overlays.blur_radius",
        &mut diagnostics,
    );
    let surface_opacity = clamp_l0_param(
        recipe.surface_opacity,
        FLOATING_SURFACE_OPACITY_MIN,
        FLOATING_SURFACE_OPACITY_MAX,
        0.74,
        "overlays.surface_opacity",
        &mut diagnostics,
    );
    let max_delta = (FLOATING_PANEL_ALPHA_MAX - surface_opacity).max(0.0);
    let panel_alpha_delta = if !recipe.panel_alpha_delta.is_finite() {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            "overlays.panel_alpha_delta",
            format!("non-finite panel_alpha_delta replaced with 0.000 (panel alpha cap {FLOATING_PANEL_ALPHA_MAX:.2})"),
            Some(format!("use a finite delta within 0.000..={max_delta:.3}")),
        ));
        0.0
    } else if recipe.panel_alpha_delta < 0.0 {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            "overlays.panel_alpha_delta",
            format!(
                "panel_alpha_delta {:.3} clamped to 0.000",
                recipe.panel_alpha_delta
            ),
            Some("use a non-negative panel_alpha_delta".to_owned()),
        ));
        0.0
    } else if surface_opacity + recipe.panel_alpha_delta > FLOATING_PANEL_ALPHA_MAX + EPSILON {
        let clamped_delta = max_delta;
        let requested_panel_alpha = surface_opacity + recipe.panel_alpha_delta;
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            "overlays.panel_alpha_delta",
            format!(
                "panel final alpha {requested_panel_alpha:.3} exceeded cap {FLOATING_PANEL_ALPHA_MAX:.2}; panel_alpha_delta clamped to {clamped_delta:.3}"
            ),
            Some(format!(
                "keep surface_opacity + panel_alpha_delta <= {FLOATING_PANEL_ALPHA_MAX:.2}"
            )),
        ));
        clamped_delta
    } else {
        recipe.panel_alpha_delta
    };
    let saturation = clamp_l0_param(
        recipe.saturation,
        FLOATING_SATURATION_MIN,
        FLOATING_SATURATION_MAX,
        1.50,
        "overlays.saturation",
        &mut diagnostics,
    );
    let luminosity_opacity = clamp_l0_param(
        recipe.luminosity_opacity,
        FLOATING_LUMINOSITY_OPACITY_MIN,
        FLOATING_LUMINOSITY_OPACITY_MAX,
        0.12,
        "overlays.luminosity_opacity",
        &mut diagnostics,
    );
    let noise_opacity = clamp_l0_param(
        recipe.noise_opacity,
        FLOATING_NOISE_OPACITY_MIN,
        FLOATING_NOISE_OPACITY_MAX,
        0.008,
        "overlays.noise_opacity",
        &mut diagnostics,
    );
    let border_opacity = clamp_l0_param(
        recipe.border_opacity,
        FLOATING_BORDER_OPACITY_MIN,
        FLOATING_BORDER_OPACITY_MAX,
        0.10,
        "overlays.border_opacity",
        &mut diagnostics,
    );
    let border_width = clamp_l0_param(
        recipe.border_width,
        FLOATING_BORDER_WIDTH_MIN,
        FLOATING_BORDER_WIDTH_MAX,
        1.0,
        "overlays.border_width",
        &mut diagnostics,
    );
    let shadow_scale = clamp_l0_param(
        recipe.shadow_scale,
        0.0,
        2.0,
        1.0,
        "overlays.shadow_scale",
        &mut diagnostics,
    );

    let clamped = FloatingSurfaceRecipe {
        blur_radius,
        saturation,
        surface_opacity,
        panel_alpha_delta,
        luminosity_opacity,
        noise_opacity,
        border_opacity,
        border_width,
        shadow_scale,
        tab_active_style: recipe.tab_active_style,
    };
    (clamped, diagnostics)
}

fn clamp_recipe_for_context(
    recipe: FloatingSurfaceRecipe,
    surface_style: SurfaceStyle,
    a11y: AccessibilityContext,
) -> (FloatingSurfaceRecipe, ThemeDiagnostics) {
    let is_builtin_hc_solid = matches!(a11y.theme_kind, ThemeKind::HighContrast)
        && recipe.blur_radius == 0.0
        && (recipe.surface_opacity - 1.0).abs() <= EPSILON
        && (recipe.border_opacity - 1.0).abs() <= EPSILON;
    if is_builtin_hc_solid {
        let mut diagnostics = ThemeDiagnostics::new();
        let border_width = clamp_l0_param(
            recipe.border_width,
            FLOATING_BORDER_WIDTH_MIN,
            FLOATING_BORDER_WIDTH_MAX,
            1.0,
            "overlays.border_width",
            &mut diagnostics,
        );
        let shadow_scale = clamp_l0_param(
            recipe.shadow_scale,
            0.0,
            2.0,
            1.0,
            "overlays.shadow_scale",
            &mut diagnostics,
        );
        return (
            FloatingSurfaceRecipe {
                border_width,
                shadow_scale,
                ..recipe
            },
            diagnostics,
        );
    }

    if matches!(surface_style, SurfaceStyle::Solid | SurfaceStyle::Flat)
        && recipe.blur_radius == 0.0
        && (recipe.surface_opacity - 1.0).abs() <= EPSILON
    {
        let mut diagnostics = ThemeDiagnostics::new();
        let border_opacity = clamp_l0_param(
            recipe.border_opacity,
            FLOATING_BORDER_OPACITY_MIN,
            FLOATING_BORDER_OPACITY_MAX,
            0.10,
            "overlays.border_opacity",
            &mut diagnostics,
        );
        let border_width = clamp_l0_param(
            recipe.border_width,
            FLOATING_BORDER_WIDTH_MIN,
            FLOATING_BORDER_WIDTH_MAX,
            1.0,
            "overlays.border_width",
            &mut diagnostics,
        );
        let shadow_scale = clamp_l0_param(
            recipe.shadow_scale,
            0.0,
            2.0,
            1.0,
            "overlays.shadow_scale",
            &mut diagnostics,
        );
        return (
            FloatingSurfaceRecipe {
                border_opacity,
                border_width,
                shadow_scale,
                ..recipe
            },
            diagnostics,
        );
    }

    clamp_floating_surface_recipe_l0(recipe)
}

#[must_use]
pub fn apply_l2_accessibility_degradation(
    resolved: ResolvedFloatingSurface,
    a11y: AccessibilityContext,
    diagnostics: &mut ThemeDiagnostics,
) -> ResolvedFloatingSurface {
    if !a11y.forces_solid() {
        return resolved;
    }

    let degraded = ResolvedFloatingSurface {
        effective_style: SurfaceStyle::Solid,
        tint_srgb: [
            resolved.tint_srgb[0],
            resolved.tint_srgb[1],
            resolved.tint_srgb[2],
            1.0,
        ],
        panel_tint_srgb: [
            resolved.panel_tint_srgb[0],
            resolved.panel_tint_srgb[1],
            resolved.panel_tint_srgb[2],
            1.0,
        ],
        blur_radius: 0.0,
        saturation: 1.0,
        luminosity_opacity: 0.0,
        noise_opacity: 0.0,
        border_opacity: if matches!(a11y.theme_kind, ThemeKind::HighContrast) {
            1.0
        } else {
            resolved.border_opacity
        },
        border_width: resolved.border_width.max(1.0),
        shadow_scale: resolved.shadow_scale,
        tab_active_style: resolved.tab_active_style,
    };

    let reason = if matches!(a11y.theme_kind, ThemeKind::HighContrast) {
        "HighContrast theme active"
    } else {
        "system transparency disabled"
    };
    diagnostics.push(ThemeDiagnostic::new(
        DiagnosticSeverity::Info,
        DIAG_L2_A11Y_DEGRADED,
        "overlays.effective_style",
        format!(
            "{reason}: forced SurfaceStyle::Solid with blur_radius=0.0, surface_opacity=1.0, border_width={:.2}",
            degraded.border_width
        ),
        None,
    ));

    degraded
}

pub fn validate_floating_metrics(metrics: &FloatingMetrics, diagnostics: &mut ThemeDiagnostics) {
    let required_cluster_h = metrics.ctrl_h + 2.0 * metrics.cluster_pad;
    if metrics.cluster_h + 1e-4 < required_cluster_h {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Error,
            DIAG_L1_METRICS_WRAP_OVERFLOW,
            "metrics.cluster_h",
            format!(
                "cluster_h {:.2} is smaller than ctrl_h + 2 * cluster_pad ({required_cluster_h:.2})",
                metrics.cluster_h
            ),
            Some(format!("increase cluster_h to at least {required_cluster_h:.2}")),
        ));
    }

    let required_bar_h = metrics.ctrl_h + 2.0 * (metrics.bar_pad + metrics.cluster_pad);
    if metrics.bar_h + 1e-4 < required_bar_h {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Error,
            DIAG_L1_METRICS_WRAP_OVERFLOW,
            "metrics.bar_h",
            format!(
                "bar_h {:.2} is smaller than ctrl_h + 2 * (bar_pad + cluster_pad) ({required_bar_h:.2})",
                metrics.bar_h
            ),
            Some(format!("increase bar_h to at least {required_bar_h:.2}")),
        ));
    }

    let required_seg_container_h = metrics.seg_h + 2.0 * metrics.seg_pad;
    if metrics.seg_container_h + 1e-4 < required_seg_container_h {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Error,
            DIAG_L1_METRICS_WRAP_OVERFLOW,
            "metrics.seg_container_h",
            format!(
                "seg_container_h {:.2} is smaller than seg_h + 2 * seg_pad ({required_seg_container_h:.2})",
                metrics.seg_container_h
            ),
            Some(format!(
                "increase seg_container_h to at least {required_seg_container_h:.2}"
            )),
        ));
    }

    let panel_inner_w = metrics.panel_w - 2.0 * (metrics.panel_pad + metrics.section_pad);
    if panel_inner_w <= 0.0 {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Error,
            DIAG_L1_METRICS_WRAP_OVERFLOW,
            "metrics.panel_w",
            format!(
                "panel inner width {panel_inner_w:.2} collapsed (panel_w={:.2}, panel_pad={:.2}, section_pad={:.2})",
                metrics.panel_w, metrics.panel_pad, metrics.section_pad
            ),
            Some(format!(
                "increase panel_w or reduce panel_pad/section_pad so inner width >= {L1_MIN_PANEL_INNER_WIDTH:.0}"
            )),
        ));
    } else if panel_inner_w < L1_MIN_PANEL_INNER_WIDTH {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L1_METRICS_WRAP_OVERFLOW,
            "metrics.panel_w",
            format!(
                "panel inner width {panel_inner_w:.2} is below recommended minimum {L1_MIN_PANEL_INNER_WIDTH:.0}"
            ),
            Some(format!(
                "increase panel_w or reduce panel_pad/section_pad to leave >= {L1_MIN_PANEL_INNER_WIDTH:.0}px"
            )),
        ));
    }

    let dock_inner_w = metrics.dock_w - 2.0 * metrics.dock_px;
    if dock_inner_w <= 0.0 {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Error,
            DIAG_L1_METRICS_WRAP_OVERFLOW,
            "metrics.dock_w",
            format!(
                "dock inner width {dock_inner_w:.2} collapsed (dock_w={:.2}, dock_px={:.2})",
                metrics.dock_w, metrics.dock_px
            ),
            Some(format!(
                "increase dock_w or reduce dock_px so inner width >= {L1_MIN_DOCK_INNER_WIDTH:.0}"
            )),
        ));
    } else if dock_inner_w < L1_MIN_DOCK_INNER_WIDTH {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L1_METRICS_WRAP_OVERFLOW,
            "metrics.dock_w",
            format!(
                "dock inner width {dock_inner_w:.2} is below recommended minimum {L1_MIN_DOCK_INNER_WIDTH:.0}"
            ),
            Some(format!(
                "increase dock_w or reduce dock_px to leave >= {L1_MIN_DOCK_INNER_WIDTH:.0}px"
            )),
        ));
    }
}

fn validate_l1_cross_parameters(
    resolved: ResolvedFloatingSurface,
    palette: &Palette,
    metrics: &FloatingMetrics,
    diagnostics: &mut ThemeDiagnostics,
) {
    let canvas_bg = palette.color(Token::CANVAS_BACKDROP);
    let tint_linear = srgb_rgba_to_linear_color(resolved.tint_srgb);
    let effective_surface_bg = composite_over_opaque(tint_linear, canvas_bg);

    let text_primary = palette.color(Token::TEXT_PRIMARY);
    let text_ratio = wcag_contrast_ratio(text_primary, effective_surface_bg);
    if text_ratio < WCAG_TEXT_CONTRAST_MIN {
        let severity = if text_ratio < WCAG_UI_CONTRAST_MIN {
            DiagnosticSeverity::Error
        } else {
            DiagnosticSeverity::Warning
        };
        diagnostics.push(ThemeDiagnostic::new(
            severity,
            DIAG_L1_TEXT_CONTRAST,
            "palette.text_primary",
            format!(
                "primary text contrast {text_ratio:.2}:1 against floating surface is below WCAG AA {WCAG_TEXT_CONTRAST_MIN:.1}:1"
            ),
            Some(
                "increase surface_opacity or adjust TEXT_PRIMARY / tint luminance for >= 4.5:1 contrast"
                    .to_owned(),
            ),
        ));
    }

    let text_secondary = palette.color(Token::TEXT_SECONDARY);
    let ui_ratio = wcag_contrast_ratio(text_secondary, effective_surface_bg);
    if ui_ratio < WCAG_UI_CONTRAST_MIN {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L1_UI_CONTRAST,
            "palette.text_secondary",
            format!(
                "secondary text/UI contrast {ui_ratio:.2}:1 against floating surface is below WCAG UI {WCAG_UI_CONTRAST_MIN:.1}:1"
            ),
            Some("increase TEXT_SECONDARY luminance separation or surface_opacity".to_owned()),
        ));
    }

    let tab_tokens = resolved.tab_active_style.tokens();
    let tab_fill =
        composite_over_opaque(palette.color(tab_tokens.fill_token), effective_surface_bg);
    let tab_text = palette.color(tab_tokens.text_token);
    let tab_text_ratio = wcag_contrast_ratio(tab_text, tab_fill);
    if tab_text_ratio < WCAG_TEXT_CONTRAST_MIN {
        let severity = if tab_text_ratio < WCAG_UI_CONTRAST_MIN {
            DiagnosticSeverity::Error
        } else {
            DiagnosticSeverity::Warning
        };
        diagnostics.push(ThemeDiagnostic::new(
            severity,
            DIAG_L1_TAB_ACTIVE_CONTRAST,
            "overlays.tab_active_style",
            format!(
                "active tab text contrast {tab_text_ratio:.2}:1 ({}) is below WCAG AA {WCAG_TEXT_CONTRAST_MIN:.1}:1",
                resolved.tab_active_style.name()
            ),
            Some("adjust active tab fill/text tokens or switch TabActiveStyle".to_owned()),
        ));
    }

    if matches!(
        resolved.tab_active_style,
        TabActiveStyle::AdaptiveMonochrome | TabActiveStyle::SolidAccent
    ) {
        let tab_fill_vs_surface = wcag_contrast_ratio(tab_fill, effective_surface_bg);
        if tab_fill_vs_surface < WCAG_UI_CONTRAST_MIN {
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Warning,
                DIAG_L1_UI_CONTRAST,
                "overlays.tab_active_style",
                format!(
                    "active tab fill contrast {tab_fill_vs_surface:.2}:1 against surface is below WCAG UI {WCAG_UI_CONTRAST_MIN:.1}:1"
                ),
                Some("increase contrast between active tab fill and floating surface tint".to_owned()),
            ));
        }
    }

    let tint_rgb = [
        resolved.tint_srgb[0],
        resolved.tint_srgb[1],
        resolved.tint_srgb[2],
    ];
    let surface_opacity = resolved.tint_srgb[3];
    let is_light_tint = srgb_luma(tint_rgb) > 0.5;
    let visibility_floor = if is_light_tint {
        ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA
    } else {
        ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA
    };

    if matches!(
        resolved.effective_style,
        SurfaceStyle::Acrylic | SurfaceStyle::Translucent
    ) {
        let effective_translucent_alpha =
            if matches!(resolved.effective_style, SurfaceStyle::Acrylic) {
                surface_opacity + resolved.luminosity_opacity * 0.25
            } else {
                surface_opacity
            };

        if effective_translucent_alpha + EPSILON < visibility_floor {
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Error,
                DIAG_L1_TRANSLUCENT_VISIBILITY,
                "overlays.surface_opacity",
                format!(
                    "effective translucent alpha {effective_translucent_alpha:.3} is below visibility floor {visibility_floor:.2} ({} tint)",
                    if is_light_tint { "light" } else { "dark" }
                ),
                Some(format!(
                    "raise surface_opacity to at least {visibility_floor:.2}"
                )),
            ));
        } else if matches!(resolved.effective_style, SurfaceStyle::Acrylic)
            && surface_opacity + EPSILON < visibility_floor
        {
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Warning,
                DIAG_L1_TRANSLUCENT_VISIBILITY,
                "overlays.surface_opacity",
                format!(
                    "surface_opacity {surface_opacity:.3} is below {visibility_floor:.2} and relies on luminosity_opacity {:.3} to meet visibility floor",
                    resolved.luminosity_opacity
                ),
                Some(format!(
                    "raise surface_opacity to at least {visibility_floor:.2} for consistent readability"
                )),
            ));
        }
    }

    if matches!(resolved.effective_style, SurfaceStyle::Acrylic) {
        if surface_opacity < L1_LOW_OPACITY_THRESHOLD
            && resolved.blur_radius < L1_LOW_BLUR_THRESHOLD
        {
            let severity = if surface_opacity < 0.35 && resolved.blur_radius < 8.0 {
                DiagnosticSeverity::Error
            } else {
                DiagnosticSeverity::Warning
            };
            diagnostics.push(ThemeDiagnostic::new(
                severity,
                DIAG_L1_LOW_OPACITY_LOW_BLUR,
                "overlays.blur_radius",
                format!(
                    "low surface_opacity ({surface_opacity:.2}) combined with low blur_radius ({:.1}px) degrades text readability over busy backgrounds",
                    resolved.blur_radius
                ),
                Some(format!(
                    "increase blur_radius to >= {L1_LOW_BLUR_THRESHOLD:.0}px or surface_opacity to >= {L1_LOW_OPACITY_THRESHOLD:.2}"
                )),
            ));
        }

        if !is_light_tint {
            let mut max_chroma_u8: f32 = 0.0;
            let mut worst_probe = "";
            for (probe_name, bg) in ADR_0127_CHROMATIC_PROBES {
                let out = simulate_backdrop_pass2_srgb(
                    bg,
                    tint_rgb,
                    surface_opacity,
                    resolved.luminosity_opacity,
                    resolved.saturation,
                );
                let chroma_u8 =
                    (out[0].max(out[1]).max(out[2]) - out[0].min(out[1]).min(out[2])) * 255.0;
                if chroma_u8 > max_chroma_u8 {
                    max_chroma_u8 = chroma_u8;
                    worst_probe = probe_name;
                }
            }

            if max_chroma_u8 > ADR_0127_DARK_MAX_CHROMA_U8 + EPSILON {
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Error,
                    DIAG_L1_DARK_HIGH_SAT_MUDDY,
                    "overlays.saturation",
                    format!(
                        "dark backdrop composite over {worst_probe} reaches chroma {max_chroma_u8:.1}/255 (saturation={:.2}, surface_opacity={surface_opacity:.2}, luminosity_opacity={:.2}), exceeding chroma <= {ADR_0127_DARK_MAX_CHROMA_U8:.0} anti-muddy gate",
                        resolved.saturation, resolved.luminosity_opacity
                    ),
                    Some(
                        "lower saturation, raise surface_opacity, or increase luminosity_opacity to keep dark composite chroma <= 64"
                            .to_owned(),
                    ),
                ));
            } else if resolved.saturation > 1.35
                && surface_opacity < 0.55
                && resolved.luminosity_opacity < 0.15
                && max_chroma_u8 > 48.0
            {
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Warning,
                    DIAG_L1_DARK_HIGH_SAT_MUDDY,
                    "overlays.saturation",
                    format!(
                        "high dark saturation ({:.2}) with low surface_opacity ({surface_opacity:.2}) and low luminosity_opacity ({:.2}) approaches anti-muddy chroma limit ({max_chroma_u8:.1}/64)",
                        resolved.saturation, resolved.luminosity_opacity
                    ),
                    Some(
                        "raise luminosity_opacity or surface_opacity, or reduce saturation toward 1.0..=1.5"
                            .to_owned(),
                    ),
                ));
            }
        }
    }

    validate_floating_metrics(metrics, diagnostics);
}

#[must_use]
pub fn resolve_and_validate(
    input: &ThemeValidationInput<'_>,
    a11y: AccessibilityContext,
) -> ValidatedThemeResolution {
    let (clamped_recipe, mut diagnostics) =
        clamp_recipe_for_context(input.recipe, input.surface_style, a11y);

    let pre_l2_surface = clamped_recipe.resolve(
        input.preset,
        a11y.theme_kind,
        input.surface_style,
        a11y.system_transparency_enabled,
    );
    let surface = apply_l2_accessibility_degradation(pre_l2_surface, a11y, &mut diagnostics);
    let metrics = FloatingMetrics::resolve(input.metrics_input, input.corner_ctx, input.dpi_scale);

    validate_l1_cross_parameters(surface, input.palette, &metrics, &mut diagnostics);

    ValidatedThemeResolution {
        clamped_recipe,
        surface,
        metrics,
        diagnostics,
    }
}

#[must_use]
pub fn validate_only(
    input: &ThemeValidationInput<'_>,
    a11y: AccessibilityContext,
) -> ThemeDiagnostics {
    resolve_and_validate(input, a11y).diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CornerContext, FloatingSpacingPreset, ThemeSet};

    fn make_input<'a>(
        preset: FloatingTintPreset,
        theme: ThemeKind,
        palette: &'a Palette,
    ) -> ThemeValidationInput<'a> {
        ThemeValidationInput {
            preset,
            surface_style: SurfaceStyle::Acrylic,
            recipe: preset.recipe(theme),
            metrics_input: FloatingMetricsInput::from_preset(FloatingSpacingPreset::Standard),
            corner_ctx: CornerContext::default(),
            dpi_scale: 1.0,
            palette,
        }
    }

    #[test]
    fn all_six_default_presets_pass_validation_with_zero_errors_across_themes() {
        for preset in FloatingTintPreset::ALL {
            let set = ThemeSet::default_set().with_floating_tint_preset(preset);
            for theme in [ThemeKind::Dark, ThemeKind::Light, ThemeKind::HighContrast] {
                let input = make_input(preset, theme, set.palette(theme));
                let a11y = AccessibilityContext::new(theme, true);
                let diagnostics = validate_only(&input, a11y);
                assert!(
                    diagnostics.passed(),
                    "{preset:?}/{theme:?} produced unexpected errors: {:?}",
                    diagnostics.items
                );
                assert_eq!(
                    diagnostics.warning_count(),
                    0,
                    "{preset:?}/{theme:?} produced unexpected warnings: {:?}",
                    diagnostics.items
                );
            }
        }
    }

    #[test]
    fn l0_clamps_every_out_of_range_parameter_and_emits_l0_clamped_warnings() {
        let recipe = FloatingSurfaceRecipe {
            blur_radius: 120.0,
            saturation: 3.5,
            surface_opacity: 0.10,
            panel_alpha_delta: 0.90,
            luminosity_opacity: 1.8,
            noise_opacity: 0.25,
            border_opacity: 0.90,
            border_width: 5.0,
            shadow_scale: 4.0,
            tab_active_style: TabActiveStyle::AdaptiveMonochrome,
        };

        let (clamped, diagnostics) = clamp_floating_surface_recipe_l0(recipe);
        assert_eq!(clamped.blur_radius, FLOATING_BLUR_MAX);
        assert_eq!(clamped.saturation, FLOATING_SATURATION_MAX);
        assert_eq!(clamped.surface_opacity, FLOATING_SURFACE_OPACITY_MIN);
        assert!(
            clamped.surface_opacity + clamped.panel_alpha_delta
                <= FLOATING_PANEL_ALPHA_MAX + EPSILON
        );
        assert_eq!(clamped.luminosity_opacity, FLOATING_LUMINOSITY_OPACITY_MAX);
        assert_eq!(clamped.noise_opacity, FLOATING_NOISE_OPACITY_MAX);
        assert_eq!(clamped.border_opacity, FLOATING_BORDER_OPACITY_MAX);
        assert_eq!(clamped.border_width, FLOATING_BORDER_WIDTH_MAX);
        assert_eq!(clamped.shadow_scale, 2.0);

        let paths: Vec<&str> = diagnostics.items.iter().map(|d| d.path.as_str()).collect();
        for expected in [
            "overlays.blur_radius",
            "overlays.surface_opacity",
            "overlays.panel_alpha_delta",
            "overlays.saturation",
            "overlays.luminosity_opacity",
            "overlays.noise_opacity",
            "overlays.border_opacity",
            "overlays.border_width",
            "overlays.shadow_scale",
        ] {
            assert!(
                paths.contains(&expected),
                "missing L0_CLAMPED diagnostic for {expected}: {paths:?}"
            );
        }
        assert!(
            diagnostics
                .items
                .iter()
                .all(|d| d.severity == DiagnosticSeverity::Warning && d.code == DIAG_L0_CLAMPED)
        );
    }

    #[test]
    fn l0_clamps_panel_final_alpha_cap_at_095_and_handles_nan() {
        let mut recipe = FloatingTintPreset::HighContrastGlass.recipe(ThemeKind::Light);
        recipe.surface_opacity = 0.92;
        recipe.panel_alpha_delta = 0.10;
        recipe.blur_radius = f32::NAN;

        let (clamped, diagnostics) = clamp_floating_surface_recipe_l0(recipe);
        assert!((clamped.surface_opacity - 0.92).abs() < EPSILON);
        assert!((clamped.surface_opacity + clamped.panel_alpha_delta - 0.95).abs() < EPSILON);
        assert_eq!(clamped.blur_radius, 24.0);
        assert_eq!(diagnostics.warning_count(), 2);
    }

    #[test]
    fn l1_detects_wcag_text_and_tab_active_contrast_failures() {
        let set = ThemeSet::default_set();
        let mut bad_palette = set.palette(ThemeKind::Dark).clone();
        bad_palette.set_color(Token::TEXT_PRIMARY, Color::from_srgb8(26, 28, 32, 255));
        bad_palette.set_color(
            Token::TAB_ACTIVE_FILL_ADAPTIVE,
            Color::from_srgb8(30, 32, 36, 255),
        );
        bad_palette.set_color(
            Token::TAB_ACTIVE_TEXT_ADAPTIVE,
            Color::from_srgb8(42, 44, 48, 255),
        );

        let input = make_input(FloatingTintPreset::Obsidian, ThemeKind::Dark, &bad_palette);
        let diagnostics = validate_only(&input, AccessibilityContext::new(ThemeKind::Dark, true));

        assert!(diagnostics.has_errors());
        assert!(
            diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TEXT_CONTRAST
                    && d.severity == DiagnosticSeverity::Error)
        );
        assert!(
            diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TAB_ACTIVE_CONTRAST
                    && d.severity == DiagnosticSeverity::Error)
        );
    }

    #[test]
    fn l1_enforces_adr_0127_translucent_visibility_floor_for_light_and_dark() {
        let set = ThemeSet::default_set();

        let mut light_input = make_input(
            FloatingTintPreset::Obsidian,
            ThemeKind::Light,
            set.palette(ThemeKind::Light),
        );
        light_input.recipe.surface_opacity = 0.35;
        light_input.recipe.luminosity_opacity = 0.0;
        let light_diag = validate_only(
            &light_input,
            AccessibilityContext::new(ThemeKind::Light, true),
        );
        assert!(
            light_diag
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TRANSLUCENT_VISIBILITY
                    && d.severity == DiagnosticSeverity::Error),
            "light opacity 0.35 (< 0.44) must fail visibility floor: {:?}",
            light_diag.items
        );

        let mut dark_input = make_input(
            FloatingTintPreset::Obsidian,
            ThemeKind::Dark,
            set.palette(ThemeKind::Dark),
        );
        dark_input.recipe.surface_opacity = 0.28;
        dark_input.recipe.luminosity_opacity = 0.0;
        let dark_diag = validate_only(
            &dark_input,
            AccessibilityContext::new(ThemeKind::Dark, true),
        );
        assert!(
            dark_diag
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TRANSLUCENT_VISIBILITY
                    && d.severity == DiagnosticSeverity::Error),
            "dark opacity 0.28 (< 0.32) must fail visibility floor: {:?}",
            dark_diag.items
        );
    }

    #[test]
    fn l1_detects_low_opacity_low_blur_conflict() {
        let set = ThemeSet::default_set();
        let mut input = make_input(
            FloatingTintPreset::Obsidian,
            ThemeKind::Dark,
            set.palette(ThemeKind::Dark),
        );
        input.recipe.surface_opacity = 0.40;
        input.recipe.blur_radius = 8.0;
        let diag = validate_only(&input, AccessibilityContext::new(ThemeKind::Dark, true));
        assert!(
            diag.items
                .iter()
                .any(|d| d.code == DIAG_L1_LOW_OPACITY_LOW_BLUR),
            "expected low opacity + low blur diagnostic: {:?}",
            diag.items
        );
    }

    #[test]
    fn l1_dark_high_saturation_anti_muddy_matches_backdrop_pass2_without_false_positive_on_obsidian()
     {
        let set = ThemeSet::default_set();

        let obsidian_input = make_input(
            FloatingTintPreset::Obsidian,
            ThemeKind::Dark,
            set.palette(ThemeKind::Dark),
        );
        let obsidian_diag = validate_only(
            &obsidian_input,
            AccessibilityContext::new(ThemeKind::Dark, true),
        );
        assert!(
            !obsidian_diag
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_DARK_HIGH_SAT_MUDDY),
            "Obsidian default (tint_op=0.74, sat=1.50) must not trigger anti-muddy diagnostic: {:?}",
            obsidian_diag.items
        );

        let mut muddy_input = obsidian_input;
        muddy_input.recipe.surface_opacity = 0.36;
        muddy_input.recipe.luminosity_opacity = 0.0;
        muddy_input.recipe.saturation = 2.0;
        let muddy_diag = validate_only(
            &muddy_input,
            AccessibilityContext::new(ThemeKind::Dark, true),
        );
        assert!(
            muddy_diag.items.iter().any(|d| {
                d.code == DIAG_L1_DARK_HIGH_SAT_MUDDY
                    && d.severity == DiagnosticSeverity::Error
                    && d.suggestion.is_some()
            }),
            "low-opacity high-saturation dark config must trigger anti-muddy error with suggestion: {:?}",
            muddy_diag.items
        );
    }

    #[test]
    fn l1_detects_floating_metrics_container_wrap_overflow() {
        let set = ThemeSet::default_set();
        let mut input = make_input(
            FloatingTintPreset::Obsidian,
            ThemeKind::Dark,
            set.palette(ThemeKind::Dark),
        );
        input.metrics_input.panel_w = Some(200.0);
        input.metrics_input.panel_pad = Some(60.0);
        input.metrics_input.section_pad = Some(50.0);

        let diag = validate_only(&input, AccessibilityContext::new(ThemeKind::Dark, true));
        assert!(
            diag.items
                .iter()
                .any(|d| d.code == DIAG_L1_METRICS_WRAP_OVERFLOW
                    && d.severity == DiagnosticSeverity::Error),
            "collapsed panel inner width must trigger wrap overflow error: {:?}",
            diag.items
        );

        let mut broken_metrics = FloatingMetrics::resolve(
            FloatingMetricsInput::default(),
            CornerContext::default(),
            1.0,
        );
        broken_metrics.bar_h = broken_metrics.ctrl_h;
        broken_metrics.seg_container_h = broken_metrics.seg_h;
        let mut direct_diag = ThemeDiagnostics::new();
        validate_floating_metrics(&broken_metrics, &mut direct_diag);
        assert!(
            direct_diag
                .items
                .iter()
                .any(|d| d.path == "metrics.bar_h" && d.code == DIAG_L1_METRICS_WRAP_OVERFLOW)
        );
        assert!(direct_diag.items.iter().any(|d| {
            d.path == "metrics.seg_container_h" && d.code == DIAG_L1_METRICS_WRAP_OVERFLOW
        }));
    }

    #[test]
    fn l2_hard_degrades_high_contrast_and_disabled_transparency_without_mutating_input() {
        let set = ThemeSet::default_set();
        let mut recipe = FloatingTintPreset::UltraClear.recipe(ThemeKind::Dark);
        recipe.border_width = 0.5;
        let original_recipe = recipe;

        let input = ThemeValidationInput {
            preset: FloatingTintPreset::UltraClear,
            surface_style: SurfaceStyle::Acrylic,
            recipe,
            metrics_input: FloatingMetricsInput::default(),
            corner_ctx: CornerContext::default(),
            dpi_scale: 1.0,
            palette: set.palette(ThemeKind::Dark),
        };

        let no_trans =
            resolve_and_validate(&input, AccessibilityContext::new(ThemeKind::Dark, false));
        assert_eq!(no_trans.surface.effective_style, SurfaceStyle::Solid);
        assert_eq!(no_trans.surface.blur_radius, 0.0);
        assert_eq!(no_trans.surface.tint_srgb[3], 1.0);
        assert_eq!(no_trans.surface.panel_tint_srgb[3], 1.0);
        assert_eq!(no_trans.surface.luminosity_opacity, 0.0);
        assert_eq!(no_trans.surface.noise_opacity, 0.0);
        assert!(no_trans.surface.border_width >= 1.0);
        assert_eq!(input.recipe, original_recipe);

        let hc_input = ThemeValidationInput {
            palette: set.palette(ThemeKind::HighContrast),
            ..input
        };
        let hc = resolve_and_validate(
            &hc_input,
            AccessibilityContext::new(ThemeKind::HighContrast, true),
        );
        assert_eq!(hc.surface.effective_style, SurfaceStyle::Solid);
        assert_eq!(hc.surface.blur_radius, 0.0);
        assert_eq!(hc.surface.tint_srgb[3], 1.0);
        assert_eq!(hc.surface.panel_tint_srgb[3], 1.0);
        assert_eq!(hc.surface.border_opacity, 1.0);
        assert!(hc.surface.border_width >= 1.0);
        assert_eq!(hc_input.recipe, original_recipe);
    }

    #[test]
    fn diagnostics_and_severity_serialize_and_deserialize_roundtrip() {
        let mut diagnostics = ThemeDiagnostics::new();
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            "overlays.blur_radius",
            "value 60.000 clamped to 44.000",
            Some("keep overlays.blur_radius within 4.000..=44.000".to_owned()),
        ));
        let json = serde_json::to_string(&diagnostics).expect("serialize ThemeDiagnostics");
        assert!(json.contains("\"warning\""));
        let back: ThemeDiagnostics =
            serde_json::from_str(&json).expect("deserialize ThemeDiagnostics");
        assert_eq!(back, diagnostics);
    }
}
