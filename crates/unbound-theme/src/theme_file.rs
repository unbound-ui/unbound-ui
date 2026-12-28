use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use unbound_math::color::Color;

use crate::corner::CornerContext;
use crate::dirty_flags::ResolvedThemeSnapshot;
use crate::floating_metrics::{FloatingMetrics, FloatingMetricsInput, FloatingSpacingPreset};
use crate::floating_surface::{
    FloatingSurfaceRecipe, FloatingTintPreset, ResolvedFloatingSurface, TabActiveStyle,
};
use crate::validation::{
    AccessibilityContext, DIAG_L0_CLAMPED, DiagnosticSeverity, ThemeDiagnostic, ThemeDiagnostics,
    ThemeValidationInput, resolve_and_validate,
};
use crate::{
    FLOATING_GLASS_TOKENS, Palette, SurfaceStyle, TOKENS, ThemeKind, ThemeLut, ThemeSet, Token,
};

pub const CURRENT_THEME_SCHEMA_VERSION: u32 = 1;

pub const DIAG_THEME_FILE_SCHEMA_MISMATCH: &str = "THEME_FILE_SCHEMA_MISMATCH";
pub const DIAG_THEME_FILE_UNKNOWN_TOKEN: &str = "THEME_FILE_UNKNOWN_TOKEN";
pub const DIAG_THEME_FILE_INVALID_OVERRIDE: &str = "THEME_FILE_INVALID_OVERRIDE";

const CHANNEL_EPSILON: f32 = 1e-6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeFileError {
    InvalidJson(String),
    SerializeFailed(String),
}

impl fmt::Display for ThemeFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(msg) => write!(f, "invalid theme JSON: {msg}"),
            Self::SerializeFailed(msg) => write!(f, "failed to serialize theme JSON: {msg}"),
        }
    }
}

impl std::error::Error for ThemeFileError {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeMeta {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_theme: Option<ThemeKind>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ThemeMeta {
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            author: None,
            description: None,
            base_theme: None,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeIntents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_kind: Option<ThemeKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint_preset: Option<FloatingTintPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_style: Option<SurfaceStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing_preset: Option<FloatingSpacingPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_active_style: Option<TabActiveStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent_srgb: Option<[f32; 4]>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ThemeIntents {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.theme_kind.is_none()
            && self.tint_preset.is_none()
            && self.surface_style.is_none()
            && self.spacing_preset.is_none()
            && self.tab_active_style.is_none()
            && self.accent_srgb.is_none()
            && self.extra.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeOverlayPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint_preset: Option<FloatingTintPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_style: Option<SurfaceStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_alpha_delta: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub luminosity_opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise_opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_active_style: Option<TabActiveStyle>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ThemeOverlayPatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tint_preset.is_none()
            && self.surface_style.is_none()
            && self.blur_radius.is_none()
            && self.saturation.is_none()
            && self.surface_opacity.is_none()
            && self.panel_alpha_delta.is_none()
            && self.luminosity_opacity.is_none()
            && self.noise_opacity.is_none()
            && self.border_opacity.is_none()
            && self.border_width.is_none()
            && self.shadow_scale.is_none()
            && self.tab_active_style.is_none()
            && self.extra.is_empty()
    }

    #[must_use]
    pub const fn apply_to(&self, mut base: FloatingSurfaceRecipe) -> FloatingSurfaceRecipe {
        if let Some(v) = self.blur_radius {
            base.blur_radius = v;
        }
        if let Some(v) = self.saturation {
            base.saturation = v;
        }
        if let Some(v) = self.surface_opacity {
            base.surface_opacity = v;
        }
        if let Some(v) = self.panel_alpha_delta {
            base.panel_alpha_delta = v;
        }
        if let Some(v) = self.luminosity_opacity {
            base.luminosity_opacity = v;
        }
        if let Some(v) = self.noise_opacity {
            base.noise_opacity = v;
        }
        if let Some(v) = self.border_opacity {
            base.border_opacity = v;
        }
        if let Some(v) = self.border_width {
            base.border_width = v;
        }
        if let Some(v) = self.shadow_scale {
            base.shadow_scale = v;
        }
        if let Some(v) = self.tab_active_style {
            base.tab_active_style = v;
        }
        base
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FloatingMetricsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<FloatingSpacingPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge_inset: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar_pad: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cluster_pad: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cluster_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub btn_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ctrl_h: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub btn_px: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_w: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_pad: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_pad: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seg_h: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seg_pad: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seg_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_w: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_py: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_px: Option<f32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl FloatingMetricsPatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.preset.is_none()
            && self.edge_inset.is_none()
            && self.bar_pad.is_none()
            && self.cluster_pad.is_none()
            && self.cluster_gap.is_none()
            && self.btn_gap.is_none()
            && self.ctrl_h.is_none()
            && self.btn_px.is_none()
            && self.panel_w.is_none()
            && self.panel_pad.is_none()
            && self.section_gap.is_none()
            && self.section_pad.is_none()
            && self.item_gap.is_none()
            && self.seg_h.is_none()
            && self.seg_pad.is_none()
            && self.seg_gap.is_none()
            && self.dock_w.is_none()
            && self.dock_py.is_none()
            && self.dock_px.is_none()
            && self.extra.is_empty()
    }

    #[must_use]
    pub fn to_metrics_input(&self, fallback_preset: FloatingSpacingPreset) -> FloatingMetricsInput {
        FloatingMetricsInput {
            preset: self.preset.unwrap_or(fallback_preset),
            edge_inset: self.edge_inset,
            bar_pad: self.bar_pad,
            cluster_pad: self.cluster_pad,
            cluster_gap: self.cluster_gap,
            btn_gap: self.btn_gap,
            ctrl_h: self.ctrl_h,
            btn_px: self.btn_px,
            panel_w: self.panel_w,
            panel_pad: self.panel_pad,
            section_gap: self.section_gap,
            section_pad: self.section_pad,
            item_gap: self.item_gap,
            seg_h: self.seg_h,
            seg_pad: self.seg_pad,
            seg_gap: self.seg_gap,
            dock_w: self.dock_w,
            dock_py: self.dock_py,
            dock_px: self.dock_px,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeFile {
    pub schema_version: u32,
    #[serde(default)]
    pub meta: ThemeMeta,
    #[serde(default, skip_serializing_if = "ThemeIntents::is_empty")]
    pub intents: ThemeIntents,
    #[serde(default, skip_serializing_if = "ThemeOverlayPatch::is_empty")]
    pub overlays: ThemeOverlayPatch,
    #[serde(default, skip_serializing_if = "FloatingMetricsPatch::is_empty")]
    pub metrics: FloatingMetricsPatch,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub palette_overrides: BTreeMap<String, [f32; 4]>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ThemeFile {
    #[must_use]
    pub fn new(meta: ThemeMeta) -> Self {
        Self {
            schema_version: CURRENT_THEME_SCHEMA_VERSION,
            meta,
            intents: ThemeIntents::default(),
            overlays: ThemeOverlayPatch::default(),
            metrics: FloatingMetricsPatch::default(),
            palette_overrides: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }

    pub fn from_json_str(input: &str) -> Result<Self, ThemeFileError> {
        serde_json::from_str(input).map_err(|err| ThemeFileError::InvalidJson(err.to_string()))
    }

    pub fn to_json_string_pretty(&self) -> Result<String, ThemeFileError> {
        serde_json::to_string_pretty(self)
            .map_err(|err| ThemeFileError::SerializeFailed(err.to_string()))
    }
}

pub fn from_json_str(input: &str) -> Result<ThemeFile, ThemeFileError> {
    ThemeFile::from_json_str(input)
}

pub fn to_json_string_pretty(file: &ThemeFile) -> Result<String, ThemeFileError> {
    file.to_json_string_pretty()
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ThemeResolveContext {
    pub a11y: AccessibilityContext,
    pub corner_ctx: CornerContext,
    pub dpi_scale: f32,
}

impl ThemeResolveContext {
    #[must_use]
    pub const fn new(
        a11y: AccessibilityContext,
        corner_ctx: CornerContext,
        dpi_scale: f32,
    ) -> Self {
        Self {
            a11y,
            corner_ctx,
            dpi_scale,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTheme {
    pub schema_version: u32,
    pub theme_kind: ThemeKind,
    pub tint_preset: FloatingTintPreset,
    pub requested_style: SurfaceStyle,
    pub clamped_recipe: FloatingSurfaceRecipe,
    pub palette: Palette,
    pub surface: ResolvedFloatingSurface,
    pub metrics: FloatingMetrics,
}

impl ResolvedTheme {
    #[must_use]
    pub fn snapshot(&self) -> ResolvedThemeSnapshot {
        ResolvedThemeSnapshot {
            theme_kind: self.theme_kind,
            palette: self.palette.clone(),
            surface: self.surface,
            metrics: self.metrics,
        }
    }

    #[must_use]
    pub fn to_lut(&self) -> ThemeLut {
        ThemeLut::from_palette(&self.palette)
    }
}

#[must_use]
pub fn parse_token_name(name: &str) -> Option<Token> {
    if name == "NONE" {
        return Some(Token::NONE);
    }
    if let Some(rest) = name.strip_prefix("CUSTOM_")
        && let Ok(offset) = rest.parse::<u8>()
    {
        return Some(Token::custom(offset));
    }
    TOKENS
        .into_iter()
        .chain(FLOATING_GLASS_TOKENS)
        .find(|token| token.name() == Some(name))
}

fn srgb_channel_to_linear(c: f32) -> f32 {
    let clamped = c.clamp(0.0, 1.0);
    if clamped <= 0.04045 {
        clamped / 12.92
    } else {
        ((clamped + 0.055) / 1.055).powf(2.4)
    }
}

fn sanitize_srgb_rgba(rgba: [f32; 4], path: &str, diagnostics: &mut ThemeDiagnostics) -> Color {
    let mut clean = [0.0_f32; 4];
    for (idx, value) in rgba.into_iter().enumerate() {
        if !value.is_finite() {
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Warning,
                DIAG_L0_CLAMPED,
                format!("{path}[{idx}]"),
                "non-finite sRGB channel replaced with 0.000 (allowed 0.000..=1.000)",
                Some("use a finite channel value within 0.0..=1.0".to_owned()),
            ));
            clean[idx] = 0.0;
        } else {
            let clamped = value.clamp(0.0, 1.0);
            if (clamped - value).abs() > CHANNEL_EPSILON {
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Warning,
                    DIAG_L0_CLAMPED,
                    format!("{path}[{idx}]"),
                    format!(
                        "sRGB channel {value:.3} clamped to {clamped:.3} (allowed 0.000..=1.000)"
                    ),
                    Some("keep sRGB color channels within 0.0..=1.0".to_owned()),
                ));
            }
            clean[idx] = clamped;
        }
    }
    Color::new(
        srgb_channel_to_linear(clean[0]),
        srgb_channel_to_linear(clean[1]),
        srgb_channel_to_linear(clean[2]),
        clean[3],
    )
}

#[must_use]
pub fn resolve_theme_file(
    file: &ThemeFile,
    base_theme_set: &ThemeSet,
    ctx: ThemeResolveContext,
) -> (ResolvedTheme, ThemeDiagnostics) {
    let mut diagnostics = ThemeDiagnostics::new();

    if file.schema_version != CURRENT_THEME_SCHEMA_VERSION {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_THEME_FILE_SCHEMA_MISMATCH,
            "schema_version",
            format!(
                "theme file schema_version {} differs from supported version {CURRENT_THEME_SCHEMA_VERSION}",
                file.schema_version
            ),
            Some(format!(
                "migrate theme file to schema_version {CURRENT_THEME_SCHEMA_VERSION} before resolving"
            )),
        ));
    }

    let effective_theme_kind = if matches!(ctx.a11y.theme_kind, ThemeKind::HighContrast) {
        ThemeKind::HighContrast
    } else {
        file.intents
            .theme_kind
            .or(file.meta.base_theme)
            .unwrap_or(ctx.a11y.theme_kind)
    };
    let effective_a11y =
        AccessibilityContext::new(effective_theme_kind, ctx.a11y.system_transparency_enabled);

    let tint_preset = file
        .overlays
        .tint_preset
        .or(file.intents.tint_preset)
        .unwrap_or_default();
    let requested_style = file
        .overlays
        .surface_style
        .or(file.intents.surface_style)
        .unwrap_or_default();
    let spacing_preset = file
        .metrics
        .preset
        .or(file.intents.spacing_preset)
        .unwrap_or_default();

    let mut working_set = base_theme_set
        .clone()
        .with_floating_tint_preset(tint_preset);
    if let Some(accent_srgb) = file.intents.accent_srgb {
        let accent_color = sanitize_srgb_rgba(accent_srgb, "intents.accent_srgb", &mut diagnostics);
        working_set = working_set.with_system_accent(accent_color);
    }

    let mut palette = working_set.palette(effective_theme_kind).clone();
    for (token_name, rgba) in &file.palette_overrides {
        let path = format!("palette_overrides.{token_name}");
        match parse_token_name(token_name) {
            Some(Token::NONE) => {
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Warning,
                    DIAG_THEME_FILE_INVALID_OVERRIDE,
                    path,
                    "Token::NONE is reserved as transparent and cannot be overridden",
                    Some("remove NONE from palette_overrides".to_owned()),
                ));
            }
            Some(token) => {
                let linear = sanitize_srgb_rgba(*rgba, &path, &mut diagnostics);
                palette.set_color(token, linear);
            }
            None => {
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Warning,
                    DIAG_THEME_FILE_UNKNOWN_TOKEN,
                    path,
                    format!("unrecognized palette token name \"{token_name}\""),
                    Some("use a canonical Token::name() identifier or CUSTOM_<0..255>".to_owned()),
                ));
            }
        }
    }

    let mut recipe = tint_preset.recipe(effective_theme_kind);
    if let Some(tab_style) = file.intents.tab_active_style {
        recipe.tab_active_style = tab_style;
    }
    let merged_recipe = file.overlays.apply_to(recipe);
    let metrics_input = file.metrics.to_metrics_input(spacing_preset);

    let validation_input = ThemeValidationInput {
        preset: tint_preset,
        surface_style: requested_style,
        recipe: merged_recipe,
        metrics_input,
        corner_ctx: ctx.corner_ctx,
        dpi_scale: ctx.dpi_scale,
        palette: &palette,
    };
    let validated = resolve_and_validate(&validation_input, effective_a11y);
    diagnostics.extend(validated.diagnostics);

    let resolved = ResolvedTheme {
        schema_version: file.schema_version,
        theme_kind: effective_theme_kind,
        tint_preset,
        requested_style,
        clamped_recipe: validated.clamped_recipe,
        palette,
        surface: validated.surface,
        metrics: validated.metrics,
    };
    (resolved, diagnostics)
}

#[must_use]
pub fn validate_theme_file(
    file: &ThemeFile,
    base_theme_set: &ThemeSet,
    ctx: ThemeResolveContext,
) -> ThemeDiagnostics {
    resolve_theme_file(file, base_theme_set, ctx).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::{DIAG_L1_LOW_OPACITY_LOW_BLUR, DIAG_L2_A11Y_DEGRADED};

    fn default_dark_ctx() -> ThemeResolveContext {
        ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        )
    }

    #[test]
    fn minimal_single_field_sparse_patch_inherits_full_baseline() {
        let json = r#"{
            "schema_version": 1,
            "overlays": {
                "blur_radius": 32.0
            }
        }"#;
        let file = from_json_str(json).expect("minimal sparse patch must deserialize");
        assert_eq!(file.schema_version, CURRENT_THEME_SCHEMA_VERSION);
        assert_eq!(file.overlays.blur_radius, Some(32.0));
        assert_eq!(file.overlays.surface_opacity, None);
        assert!(file.intents.is_empty());
        assert!(file.metrics.is_empty());
        assert!(file.palette_overrides.is_empty());
        assert!(file.extra.is_empty());

        let base_set = ThemeSet::default_set();
        let ctx = default_dark_ctx();
        let (resolved, diagnostics) = resolve_theme_file(&file, &base_set, ctx);

        assert!(
            diagnostics.passed(),
            "unexpected errors: {:?}",
            diagnostics.items
        );
        assert_eq!(diagnostics.warning_count(), 0);
        assert_eq!(resolved.theme_kind, ThemeKind::Dark);
        assert_eq!(resolved.tint_preset, FloatingTintPreset::Obsidian);
        assert_eq!(resolved.requested_style, SurfaceStyle::Acrylic);

        let expected_baseline = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        assert!((resolved.surface.blur_radius - 32.0).abs() < 1e-6);
        assert!((resolved.surface.tint_srgb[3] - expected_baseline.surface_opacity).abs() < 1e-6);
        assert!((resolved.surface.saturation - expected_baseline.saturation).abs() < 1e-6);
        assert!((resolved.surface.border_opacity - expected_baseline.border_opacity).abs() < 1e-6);
        assert_eq!(
            resolved.surface.tab_active_style,
            TabActiveStyle::AdaptiveMonochrome
        );

        let expected_metrics = FloatingMetrics::for_preset(
            FloatingSpacingPreset::Standard,
            CornerContext::default(),
            1.0,
        );
        assert_eq!(resolved.metrics, expected_metrics);
        assert_eq!(resolved.palette, *base_set.palette(ThemeKind::Dark));
        assert_eq!(resolved.to_lut().bytes().len(), crate::LUT_BYTES);
    }

    #[test]
    fn unrecognized_extra_fields_preserve_full_semantic_fidelity_across_json_roundtrip() {
        let input_json = r#"{
            "schema_version": 1,
            "meta": {
                "id": "custom-obsidian",
                "name": "Custom Obsidian",
                "x_meta_tag": ["v2", "experimental"],
                "x_meta_score": 42
            },
            "intents": {
                "theme_kind": "dark",
                "x_future_intent": {
                    "enabled": true,
                    "weight": 0.75
                }
            },
            "overlays": {
                "blur_radius": 28.0,
                "x_future_shader_param": "soft-grain"
            },
            "metrics": {
                "ctrl_h": 34.0,
                "x_future_gap": 14
            },
            "palette_overrides": {
                "PRIMARY": [0.25, 0.55, 1.0, 1.0],
                "CUSTOM_3": [0.9, 0.2, 0.4, 1.0]
            },
            "future_plugin": {
                "nested": [1, "two", { "three": true, "four": null }]
            },
            "agent_signature": "sha256:abcdef0123456789"
        }"#;

        let parsed = from_json_str(input_json).expect("deserialize theme file with extra fields");
        assert!(parsed.extra.contains_key("future_plugin"));
        assert!(parsed.extra.contains_key("agent_signature"));
        assert!(parsed.meta.extra.contains_key("x_meta_tag"));
        assert!(parsed.intents.extra.contains_key("x_future_intent"));
        assert!(parsed.overlays.extra.contains_key("x_future_shader_param"));
        assert!(parsed.metrics.extra.contains_key("x_future_gap"));

        let serialized = to_json_string_pretty(&parsed).expect("serialize theme file pretty");
        let reparsed = from_json_str(&serialized).expect("reparse serialized theme file");
        assert_eq!(reparsed, parsed);

        let original_value: serde_json::Value =
            serde_json::from_str(input_json).expect("parse original JSON Value");
        let roundtrip_value: serde_json::Value =
            serde_json::from_str(&serialized).expect("parse roundtrip JSON Value");
        assert_eq!(roundtrip_value, original_value);
    }

    #[test]
    fn resolve_reuses_l0_l1_l2_validation_pipeline_and_applies_palette_overrides() {
        let mut file = ThemeFile::new(ThemeMeta::new("edge-test", "Edge Test"));
        file.overlays.blur_radius = Some(120.0);
        file.overlays.surface_opacity = Some(0.10);
        file.palette_overrides
            .insert("PRIMARY".to_owned(), [1.0, 0.5, 0.0, 1.0]);
        file.palette_overrides
            .insert("CUSTOM_7".to_owned(), [0.2, 0.8, 0.4, 1.0]);
        file.palette_overrides
            .insert("NO_SUCH_TOKEN".to_owned(), [1.0, 1.0, 1.0, 1.0]);
        file.palette_overrides
            .insert("NONE".to_owned(), [1.0, 0.0, 0.0, 1.0]);

        let base_set = ThemeSet::default_set();
        let (resolved, diagnostics) = resolve_theme_file(&file, &base_set, default_dark_ctx());

        assert_eq!(
            resolved.clamped_recipe.blur_radius,
            crate::FLOATING_BLUR_MAX
        );
        assert_eq!(
            resolved.clamped_recipe.surface_opacity,
            crate::FLOATING_SURFACE_OPACITY_MIN
        );
        assert!(
            diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_L0_CLAMPED && d.path == "overlays.blur_radius")
        );
        assert!(
            diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_FILE_UNKNOWN_TOKEN
                    && d.path == "palette_overrides.NO_SUCH_TOKEN")
        );
        assert!(
            diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_FILE_INVALID_OVERRIDE
                    && d.path == "palette_overrides.NONE")
        );
        assert_eq!(resolved.palette.color(Token::NONE), Color::TRANSPARENT);
        assert!(resolved.palette.color(Token::PRIMARY).r > 0.99);
        assert!(resolved.palette.custom_color(7).g > 0.5);

        let mut low_combo = ThemeFile::new(ThemeMeta::new("low", "Low"));
        low_combo.overlays.surface_opacity = Some(0.40);
        low_combo.overlays.blur_radius = Some(8.0);
        let low_diag = validate_theme_file(&low_combo, &base_set, default_dark_ctx());
        assert!(
            low_diag
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_LOW_OPACITY_LOW_BLUR)
        );

        let hc_ctx = ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::HighContrast, true),
            CornerContext::default(),
            1.0,
        );
        let (hc_resolved, hc_diag) = resolve_theme_file(&low_combo, &base_set, hc_ctx);
        assert_eq!(hc_resolved.theme_kind, ThemeKind::HighContrast);
        assert_eq!(hc_resolved.surface.effective_style, SurfaceStyle::Solid);
        assert_eq!(hc_resolved.surface.blur_radius, 0.0);
        assert_eq!(hc_resolved.surface.tint_srgb[3], 1.0);
        assert!(
            hc_diag
                .items
                .iter()
                .any(|d| d.code == DIAG_L2_A11Y_DEGRADED)
        );
    }

    #[test]
    fn missing_schema_version_or_invalid_json_fails_explicitly() {
        let missing_version = r#"{ "overlays": { "blur_radius": 20.0 } }"#;
        let err = from_json_str(missing_version).expect_err("missing schema_version must error");
        assert!(matches!(err, ThemeFileError::InvalidJson(_)));

        let broken_json = "{ not valid json";
        let err = from_json_str(broken_json).expect_err("broken JSON must error");
        assert!(matches!(err, ThemeFileError::InvalidJson(_)));
    }

    #[test]
    fn resolved_theme_snapshot_integrates_with_dirty_flags_without_layout_dirty_on_visual_patch() {
        let base_set = ThemeSet::default_set();
        let ctx = default_dark_ctx();

        let base_file = ThemeFile::new(ThemeMeta::new("base", "Base"));
        let mut visual_file = base_file.clone();
        visual_file.overlays.blur_radius = Some(30.0);
        visual_file.overlays.surface_opacity = Some(0.68);

        let (base_resolved, _) = resolve_theme_file(&base_file, &base_set, ctx);
        let (visual_resolved, _) = resolve_theme_file(&visual_file, &base_set, ctx);

        let flags =
            crate::diff_resolved_theme(&base_resolved.snapshot(), &visual_resolved.snapshot());
        assert!(flags.needs_visual_uniform());
        assert!(!flags.needs_layout_metrics());
    }
}
