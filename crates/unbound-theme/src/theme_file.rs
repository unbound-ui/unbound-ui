use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use unbound_math::color::Color;

use crate::corner::CornerContext;
use crate::dirty_flags::ResolvedThemeSnapshot;
use crate::floating_metrics::{
    FLOATING_MAX_CTRL_HEIGHT, FLOATING_MAX_SPACING, FLOATING_MIN_CTRL_HEIGHT, FloatingMetrics,
    FloatingMetricsInput, FloatingSpacingPreset,
};
use crate::floating_surface::{
    FLOATING_BLUR_MAX, FLOATING_BLUR_MIN, FLOATING_BORDER_OPACITY_MIN, FLOATING_BORDER_WIDTH_MAX,
    FLOATING_BORDER_WIDTH_MIN, FLOATING_LUMINOSITY_OPACITY_MAX, FLOATING_LUMINOSITY_OPACITY_MIN,
    FLOATING_NOISE_OPACITY_MAX, FLOATING_NOISE_OPACITY_MIN, FLOATING_SATURATION_MAX,
    FLOATING_SATURATION_MIN, FLOATING_SURFACE_OPACITY_MIN, FloatingSurfaceRecipe,
    FloatingTintPreset, ResolvedFloatingSurface, TabActiveStyle,
};
use crate::surface::{ResolvedSurface, SurfaceRole};
use crate::typography::SectionDensity;
use crate::validation::{
    AccessibilityContext, DIAG_L0_CLAMPED, DiagnosticSeverity, ThemeDiagnostic, ThemeDiagnostics,
    ThemeValidationInput, apply_l2_accessibility_degradation_surfaces,
    clamp_floating_surface_recipe_l0, resolve_and_validate, validate_density_l1,
    validate_surface_l1, validate_widget_styles_l1,
};
use crate::{
    AcrylicPreset, FLOATING_GLASS_TOKENS, Palette, SurfaceStyle, TOKENS, ThemeKind, ThemeLut,
    ThemeSet, Token,
};

pub const CURRENT_THEME_SCHEMA_VERSION: u32 = 1;

pub const DIAG_THEME_FILE_SCHEMA_MISMATCH: &str = "THEME_FILE_SCHEMA_MISMATCH";
pub const DIAG_THEME_FILE_UNKNOWN_TOKEN: &str = "THEME_FILE_UNKNOWN_TOKEN";
pub const DIAG_THEME_FILE_INVALID_OVERRIDE: &str = "THEME_FILE_INVALID_OVERRIDE";
pub const DIAG_THEME_FILE_UNKNOWN_WIDGET: &str = "THEME_FILE_UNKNOWN_WIDGET";

const CHANNEL_EPSILON: f32 = 1e-6;
const WIDGET_DIM_MAX: f32 = 512.0;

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
pub struct ThemeSurfacePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint_preset: Option<FloatingTintPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_style: Option<SurfaceStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_token: Option<String>,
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

pub type ThemeOverlayPatch = ThemeSurfacePatch;

impl ThemeSurfacePatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tint_preset.is_none()
            && self.surface_style.is_none()
            && self.fill_token.is_none()
            && self.border_token.is_none()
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
    pub fn merge_over(&self, base: &Self) -> Self {
        let mut extra = base.extra.clone();
        for (k, v) in &self.extra {
            extra.insert(k.clone(), v.clone());
        }
        Self {
            tint_preset: self.tint_preset.or(base.tint_preset),
            surface_style: self.surface_style.or(base.surface_style),
            fill_token: self.fill_token.clone().or_else(|| base.fill_token.clone()),
            border_token: self
                .border_token
                .clone()
                .or_else(|| base.border_token.clone()),
            blur_radius: self.blur_radius.or(base.blur_radius),
            saturation: self.saturation.or(base.saturation),
            surface_opacity: self.surface_opacity.or(base.surface_opacity),
            panel_alpha_delta: self.panel_alpha_delta.or(base.panel_alpha_delta),
            luminosity_opacity: self.luminosity_opacity.or(base.luminosity_opacity),
            noise_opacity: self.noise_opacity.or(base.noise_opacity),
            border_opacity: self.border_opacity.or(base.border_opacity),
            border_width: self.border_width.or(base.border_width),
            shadow_scale: self.shadow_scale.or(base.shadow_scale),
            tab_active_style: self.tab_active_style.or(base.tab_active_style),
            extra,
        }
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
pub struct ThemeSurfacesPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<ThemeSurfacePatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<ThemeSurfacePatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay: Option<ThemeSurfacePatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog: Option<ThemeSurfacePatch>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ThemeSurfacesPatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.card.is_none()
            && self.panel.is_none()
            && self.overlay.is_none()
            && self.dialog.is_none()
            && self.extra.is_empty()
    }

    #[must_use]
    pub const fn get(&self, role: SurfaceRole) -> Option<&ThemeSurfacePatch> {
        match role {
            SurfaceRole::Card => self.card.as_ref(),
            SurfaceRole::Panel => self.panel.as_ref(),
            SurfaceRole::Overlay => self.overlay.as_ref(),
            SurfaceRole::Dialog => self.dialog.as_ref(),
        }
    }

    pub fn get_mut(&mut self, role: SurfaceRole) -> &mut Option<ThemeSurfacePatch> {
        match role {
            SurfaceRole::Card => &mut self.card,
            SurfaceRole::Panel => &mut self.panel,
            SurfaceRole::Overlay => &mut self.overlay,
            SurfaceRole::Dialog => &mut self.dialog,
        }
    }

    pub fn set(&mut self, role: SurfaceRole, patch: Option<ThemeSurfacePatch>) {
        *self.get_mut(role) = patch;
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedSurfaces {
    pub card: ResolvedSurface,
    pub panel: ResolvedSurface,
    pub overlay: ResolvedSurface,
    pub dialog: ResolvedSurface,
}

impl ResolvedSurfaces {
    #[must_use]
    pub const fn get(&self, role: SurfaceRole) -> ResolvedSurface {
        match role {
            SurfaceRole::Card => self.card,
            SurfaceRole::Panel => self.panel,
            SurfaceRole::Overlay => self.overlay,
            SurfaceRole::Dialog => self.dialog,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeWidgetKind {
    Button,
    Checkbox,
    Switch,
    Radio,
    Segmented,
    Progress,
    Card,
    #[serde(alias = "text-input")]
    TextInput,
    Tabs,
    #[serde(alias = "floating-panel")]
    FloatingPanel,
    #[serde(alias = "canvas-toolbar")]
    CanvasToolbar,
    Dialog,
    #[serde(alias = "list-box")]
    ListBox,
    Dropdown,
    Slider,
    #[serde(alias = "navigation-view")]
    NavigationView,
    #[serde(alias = "form-field")]
    FormField,
    #[serde(alias = "context-menu")]
    ContextMenu,
}

impl ThemeWidgetKind {
    pub const COUNT: usize = 18;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Button,
        Self::Checkbox,
        Self::Switch,
        Self::Radio,
        Self::Segmented,
        Self::Progress,
        Self::Card,
        Self::TextInput,
        Self::Tabs,
        Self::FloatingPanel,
        Self::CanvasToolbar,
        Self::Dialog,
        Self::ListBox,
        Self::Dropdown,
        Self::Slider,
        Self::NavigationView,
        Self::FormField,
        Self::ContextMenu,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Button => 0,
            Self::Checkbox => 1,
            Self::Switch => 2,
            Self::Radio => 3,
            Self::Segmented => 4,
            Self::Progress => 5,
            Self::Card => 6,
            Self::TextInput => 7,
            Self::Tabs => 8,
            Self::FloatingPanel => 9,
            Self::CanvasToolbar => 10,
            Self::Dialog => 11,
            Self::ListBox => 12,
            Self::Dropdown => 13,
            Self::Slider => 14,
            Self::NavigationView => 15,
            Self::FormField => 16,
            Self::ContextMenu => 17,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Checkbox => "checkbox",
            Self::Switch => "switch",
            Self::Radio => "radio",
            Self::Segmented => "segmented",
            Self::Progress => "progress",
            Self::Card => "card",
            Self::TextInput => "text_input",
            Self::Tabs => "tabs",
            Self::FloatingPanel => "floating_panel",
            Self::CanvasToolbar => "canvas_toolbar",
            Self::Dialog => "dialog",
            Self::ListBox => "list_box",
            Self::Dropdown => "dropdown",
            Self::Slider => "slider",
            Self::NavigationView => "navigation_view",
            Self::FormField => "form_field",
            Self::ContextMenu => "context_menu",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "button" => Some(Self::Button),
            "checkbox" => Some(Self::Checkbox),
            "switch" => Some(Self::Switch),
            "radio" => Some(Self::Radio),
            "segmented" => Some(Self::Segmented),
            "progress" => Some(Self::Progress),
            "card" => Some(Self::Card),
            "text_input" | "text-input" => Some(Self::TextInput),
            "tabs" => Some(Self::Tabs),
            "floating_panel" | "floating-panel" => Some(Self::FloatingPanel),
            "canvas_toolbar" | "canvas-toolbar" => Some(Self::CanvasToolbar),
            "dialog" => Some(Self::Dialog),
            "list_box" | "list-box" => Some(Self::ListBox),
            "dropdown" => Some(Self::Dropdown),
            "slider" => Some(Self::Slider),
            "navigation_view" | "navigation-view" => Some(Self::NavigationView),
            "form_field" | "form-field" => Some(Self::FormField),
            "context_menu" | "context-menu" => Some(Self::ContextMenu),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeWidgetStylePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_hover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_pressed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_disabled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_checked: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg_hover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg_disabled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_hover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_disabled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_selected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb_disabled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus_ring: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding_x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding_y: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ThemeWidgetStylePatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bg.is_none()
            && self.bg_hover.is_none()
            && self.bg_pressed.is_none()
            && self.bg_disabled.is_none()
            && self.bg_checked.is_none()
            && self.fg.is_none()
            && self.fg_hover.is_none()
            && self.fg_disabled.is_none()
            && self.border.is_none()
            && self.border_hover.is_none()
            && self.border_disabled.is_none()
            && self.border_selected.is_none()
            && self.accent.is_none()
            && self.track.is_none()
            && self.thumb.is_none()
            && self.thumb_on.is_none()
            && self.thumb_disabled.is_none()
            && self.focus_ring.is_none()
            && self.radius.is_none()
            && self.border_width.is_none()
            && self.padding_x.is_none()
            && self.padding_y.is_none()
            && self.height.is_none()
            && self.size.is_none()
            && self.extra.is_empty()
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ResolvedWidgetStylePatch {
    pub bg: Option<Token>,
    pub bg_hover: Option<Token>,
    pub bg_pressed: Option<Token>,
    pub bg_disabled: Option<Token>,
    pub bg_checked: Option<Token>,
    pub fg: Option<Token>,
    pub fg_hover: Option<Token>,
    pub fg_disabled: Option<Token>,
    pub border: Option<Token>,
    pub border_hover: Option<Token>,
    pub border_disabled: Option<Token>,
    pub border_selected: Option<Token>,
    pub accent: Option<Token>,
    pub track: Option<Token>,
    pub thumb: Option<Token>,
    pub thumb_on: Option<Token>,
    pub thumb_disabled: Option<Token>,
    pub focus_ring: Option<Token>,
    pub radius: Option<f32>,
    pub border_width: Option<f32>,
    pub padding_x: Option<f32>,
    pub padding_y: Option<f32>,
    pub height: Option<f32>,
    pub size: Option<f32>,
}

impl ResolvedWidgetStylePatch {
    pub const EMPTY: Self = Self {
        bg: None,
        bg_hover: None,
        bg_pressed: None,
        bg_disabled: None,
        bg_checked: None,
        fg: None,
        fg_hover: None,
        fg_disabled: None,
        border: None,
        border_hover: None,
        border_disabled: None,
        border_selected: None,
        accent: None,
        track: None,
        thumb: None,
        thumb_on: None,
        thumb_disabled: None,
        focus_ring: None,
        radius: None,
        border_width: None,
        padding_x: None,
        padding_y: None,
        height: None,
        size: None,
    };

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.bg.is_none()
            && self.bg_hover.is_none()
            && self.bg_pressed.is_none()
            && self.bg_disabled.is_none()
            && self.bg_checked.is_none()
            && self.fg.is_none()
            && self.fg_hover.is_none()
            && self.fg_disabled.is_none()
            && self.border.is_none()
            && self.border_hover.is_none()
            && self.border_disabled.is_none()
            && self.border_selected.is_none()
            && self.accent.is_none()
            && self.track.is_none()
            && self.thumb.is_none()
            && self.thumb_on.is_none()
            && self.thumb_disabled.is_none()
            && self.focus_ring.is_none()
            && self.radius.is_none()
            && self.border_width.is_none()
            && self.padding_x.is_none()
            && self.padding_y.is_none()
            && self.height.is_none()
            && self.size.is_none()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedWidgetStyles {
    slots: [ResolvedWidgetStylePatch; ThemeWidgetKind::COUNT],
}

impl Default for ResolvedWidgetStyles {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl ResolvedWidgetStyles {
    pub const EMPTY: Self = Self {
        slots: [ResolvedWidgetStylePatch::EMPTY; ThemeWidgetKind::COUNT],
    };

    #[must_use]
    pub const fn new() -> Self {
        Self::EMPTY
    }

    #[must_use]
    pub const fn get(&self, kind: ThemeWidgetKind) -> ResolvedWidgetStylePatch {
        self.slots[kind.index()]
    }

    pub fn set(&mut self, kind: ThemeWidgetKind, patch: ResolvedWidgetStylePatch) {
        self.slots[kind.index()] = patch;
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|slot| slot.is_empty())
    }

    pub fn iter(&self) -> impl Iterator<Item = (ThemeWidgetKind, ResolvedWidgetStylePatch)> + '_ {
        ThemeWidgetKind::ALL
            .into_iter()
            .map(|kind| (kind, self.slots[kind.index()]))
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeDensityPreset {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

impl ThemeDensityPreset {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Comfortable];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Comfortable => "comfortable",
        }
    }

    #[must_use]
    pub const fn to_floating_spacing_preset(self) -> FloatingSpacingPreset {
        match self {
            Self::Compact => FloatingSpacingPreset::Compact,
            Self::Standard => FloatingSpacingPreset::Standard,
            Self::Comfortable => FloatingSpacingPreset::Relaxed,
        }
    }

    #[must_use]
    pub const fn from_floating_spacing_preset(preset: FloatingSpacingPreset) -> Self {
        match preset {
            FloatingSpacingPreset::UltraCompact | FloatingSpacingPreset::Compact => Self::Compact,
            FloatingSpacingPreset::Standard => Self::Standard,
            FloatingSpacingPreset::Relaxed
            | FloatingSpacingPreset::Airy
            | FloatingSpacingPreset::Spacious => Self::Comfortable,
        }
    }

    #[must_use]
    pub const fn section_density(self) -> SectionDensity {
        match self {
            Self::Compact => SectionDensity::Compact,
            Self::Standard => SectionDensity::Balanced,
            Self::Comfortable => SectionDensity::Spacious,
        }
    }

    #[must_use]
    pub const fn baseline(self) -> ResolvedDensity {
        match self {
            Self::Compact => ResolvedDensity {
                preset: Self::Compact,
                spacing_preset: FloatingSpacingPreset::Compact,
                section_density: SectionDensity::Compact,
                control_height: 28.0,
                control_padding_x: 10.0,
                item_gap: 4.0,
                section_gap: 12.0,
                card_padding: 12.0,
            },
            Self::Standard => ResolvedDensity {
                preset: Self::Standard,
                spacing_preset: FloatingSpacingPreset::Standard,
                section_density: SectionDensity::Balanced,
                control_height: 32.0,
                control_padding_x: 12.0,
                item_gap: 4.0,
                section_gap: 16.0,
                card_padding: 16.0,
            },
            Self::Comfortable => ResolvedDensity {
                preset: Self::Comfortable,
                spacing_preset: FloatingSpacingPreset::Relaxed,
                section_density: SectionDensity::Spacious,
                control_height: 36.0,
                control_padding_x: 16.0,
                item_gap: 8.0,
                section_gap: 24.0,
                card_padding: 20.0,
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeDensityPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<ThemeDensityPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing_preset: Option<FloatingSpacingPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_padding_x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_padding: Option<f32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl ThemeDensityPatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.preset.is_none()
            && self.spacing_preset.is_none()
            && self.control_height.is_none()
            && self.control_padding_x.is_none()
            && self.item_gap.is_none()
            && self.section_gap.is_none()
            && self.card_padding.is_none()
            && self.extra.is_empty()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedDensity {
    pub preset: ThemeDensityPreset,
    pub spacing_preset: FloatingSpacingPreset,
    pub section_density: SectionDensity,
    pub control_height: f32,
    pub control_padding_x: f32,
    pub item_gap: f32,
    pub section_gap: f32,
    pub card_padding: f32,
}

impl Default for ResolvedDensity {
    fn default() -> Self {
        ThemeDensityPreset::Standard.baseline()
    }
}

impl ResolvedDensity {
    #[must_use]
    pub const fn for_preset(preset: ThemeDensityPreset) -> Self {
        preset.baseline()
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
    #[serde(default, skip_serializing_if = "ThemeSurfacesPatch::is_empty")]
    pub surfaces: ThemeSurfacesPatch,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub widgets: BTreeMap<String, ThemeWidgetStylePatch>,
    #[serde(default, skip_serializing_if = "ThemeDensityPatch::is_empty")]
    pub density: ThemeDensityPatch,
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
            surfaces: ThemeSurfacesPatch::default(),
            widgets: BTreeMap::new(),
            density: ThemeDensityPatch::default(),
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
    pub surfaces: ResolvedSurfaces,
    pub widgets: ResolvedWidgetStyles,
    pub density: ResolvedDensity,
    pub metrics: FloatingMetrics,
}

impl ResolvedTheme {
    #[must_use]
    pub fn snapshot(&self) -> ResolvedThemeSnapshot {
        ResolvedThemeSnapshot {
            theme_kind: self.theme_kind,
            palette: self.palette.clone(),
            surface: self.surface,
            surfaces: self.surfaces,
            widgets: self.widgets,
            density: self.density,
            metrics: self.metrics,
        }
    }

    #[must_use]
    pub fn to_lut(&self) -> ThemeLut {
        ThemeLut::from_palette(&self.palette)
    }

    #[must_use]
    pub const fn surface_for(&self, role: SurfaceRole) -> ResolvedSurface {
        self.surfaces.get(role)
    }

    #[must_use]
    pub const fn widget_style(&self, kind: ThemeWidgetKind) -> ResolvedWidgetStylePatch {
        self.widgets.get(kind)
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

fn clamp_f32_with_diag(
    value: f32,
    min: f32,
    max: f32,
    fallback: f32,
    path: String,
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
    if (clamped - value).abs() > CHANNEL_EPSILON {
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            path,
            format!("value {value:.3} clamped to {clamped:.3} (allowed {min:.3}..={max:.3})"),
            Some(format!("keep value within {min:.3}..={max:.3}")),
        ));
    }
    clamped
}

fn resolve_optional_token(
    token_name: Option<&str>,
    path: String,
    diagnostics: &mut ThemeDiagnostics,
) -> Option<Token> {
    let name = token_name?;
    match parse_token_name(name) {
        Some(token) => Some(token),
        None => {
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Warning,
                DIAG_THEME_FILE_UNKNOWN_TOKEN,
                path,
                format!("unrecognized token name \"{name}\""),
                Some("use a canonical Token::name() identifier or CUSTOM_<0..255>".to_owned()),
            ));
            None
        }
    }
}

fn apply_surface_token_overrides(
    surface: &mut ResolvedSurface,
    patch: &ThemeSurfacePatch,
    prefix: &str,
    diagnostics: &mut ThemeDiagnostics,
) {
    if let Some(token) = resolve_optional_token(
        patch.fill_token.as_deref(),
        format!("{prefix}.fill_token"),
        diagnostics,
    ) {
        surface.fill_token = token;
    }
    if let Some(token) = resolve_optional_token(
        patch.border_token.as_deref(),
        format!("{prefix}.border_token"),
        diagnostics,
    ) {
        surface.border_token = token;
    }
}

fn resolve_non_floating_role_surface(
    role: SurfaceRole,
    patch: Option<&ThemeSurfacePatch>,
    intents: &ThemeIntents,
    effective_theme_kind: ThemeKind,
    system_transparency_enabled: bool,
    diagnostics: &mut ThemeDiagnostics,
) -> ResolvedSurface {
    let requested_style = patch
        .and_then(|p| p.surface_style)
        .or(intents.surface_style)
        .unwrap_or_default();
    let mut surface = ResolvedSurface::resolve(
        effective_theme_kind,
        requested_style,
        role,
        system_transparency_enabled,
    );
    if let Some(tab_style) = intents.tab_active_style {
        surface.tab_active_style = tab_style;
    }

    if let Some(patch) = patch {
        let prefix = format!("surfaces.{}", role.name());
        apply_surface_token_overrides(&mut surface, patch, &prefix, diagnostics);

        if let Some(preset) = patch.tint_preset {
            let [r, g, b] = preset.tint_srgb8(effective_theme_kind);
            surface.tint_srgb = Some([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                surface.fill_opacity,
            ]);
        }
        if let Some(opacity) = patch.surface_opacity {
            let clamped = clamp_f32_with_diag(
                opacity,
                FLOATING_SURFACE_OPACITY_MIN,
                1.0,
                surface.fill_opacity,
                format!("{prefix}.surface_opacity"),
                diagnostics,
            );
            surface.fill_opacity = clamped;
            if let Some(mut tint) = surface.tint_srgb {
                tint[3] = clamped;
                surface.tint_srgb = Some(tint);
            }
        }
        if let Some(blur) = patch.blur_radius {
            let clamped = clamp_f32_with_diag(
                blur,
                0.0,
                FLOATING_BLUR_MAX,
                0.0,
                format!("{prefix}.blur_radius"),
                diagnostics,
            );
            if clamped > 0.0 && matches!(surface.effective_style, SurfaceStyle::Acrylic) {
                let effective_blur = clamp_f32_with_diag(
                    clamped,
                    FLOATING_BLUR_MIN,
                    FLOATING_BLUR_MAX,
                    FLOATING_BLUR_MIN,
                    format!("{prefix}.blur_radius"),
                    diagnostics,
                );
                surface.blur_radius = effective_blur;
                surface.acrylic_preset = Some(AcrylicPreset::Pane);
            } else {
                surface.blur_radius = 0.0;
                surface.acrylic_preset = None;
            }
        }
        if let Some(sat) = patch.saturation {
            surface.saturation = clamp_f32_with_diag(
                sat,
                FLOATING_SATURATION_MIN,
                FLOATING_SATURATION_MAX,
                1.0,
                format!("{prefix}.saturation"),
                diagnostics,
            );
        }
        if let Some(lum) = patch.luminosity_opacity {
            surface.luminosity_opacity = clamp_f32_with_diag(
                lum,
                FLOATING_LUMINOSITY_OPACITY_MIN,
                FLOATING_LUMINOSITY_OPACITY_MAX,
                0.0,
                format!("{prefix}.luminosity_opacity"),
                diagnostics,
            );
        }
        if let Some(noise) = patch.noise_opacity {
            surface.noise_opacity = clamp_f32_with_diag(
                noise,
                FLOATING_NOISE_OPACITY_MIN,
                FLOATING_NOISE_OPACITY_MAX,
                0.0,
                format!("{prefix}.noise_opacity"),
                diagnostics,
            );
        }
        if let Some(border_opacity) = patch.border_opacity {
            surface.border_opacity = clamp_f32_with_diag(
                border_opacity,
                FLOATING_BORDER_OPACITY_MIN,
                1.0,
                surface.border_opacity,
                format!("{prefix}.border_opacity"),
                diagnostics,
            );
        }
        if let Some(border_width) = patch.border_width {
            surface.border_width = clamp_f32_with_diag(
                border_width,
                FLOATING_BORDER_WIDTH_MIN,
                FLOATING_BORDER_WIDTH_MAX,
                1.0,
                format!("{prefix}.border_width"),
                diagnostics,
            );
        }
        if let Some(shadow_scale) = patch.shadow_scale {
            surface.shadow_scale = if matches!(surface.effective_style, SurfaceStyle::Flat) {
                0.0
            } else {
                clamp_f32_with_diag(
                    shadow_scale,
                    0.0,
                    2.0,
                    1.0,
                    format!("{prefix}.shadow_scale"),
                    diagnostics,
                )
            };
        }
        if let Some(tab_style) = patch.tab_active_style {
            surface.tab_active_style = tab_style;
        }
    }

    surface.apply_a11y_degradation(effective_theme_kind, system_transparency_enabled)
}

fn resolve_widget_styles(
    widgets: &BTreeMap<String, ThemeWidgetStylePatch>,
    diagnostics: &mut ThemeDiagnostics,
) -> ResolvedWidgetStyles {
    let mut resolved = ResolvedWidgetStyles::new();
    for (widget_name, patch) in widgets {
        let Some(kind) = ThemeWidgetKind::parse(widget_name) else {
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Warning,
                DIAG_THEME_FILE_UNKNOWN_WIDGET,
                format!("widgets.{widget_name}"),
                format!("unrecognized widget kind \"{widget_name}\""),
                Some("use a canonical ThemeWidgetKind snake_case identifier".to_owned()),
            ));
            continue;
        };

        let prefix = format!("widgets.{widget_name}");
        let mut out = ResolvedWidgetStylePatch::EMPTY;

        out.bg = resolve_optional_token(patch.bg.as_deref(), format!("{prefix}.bg"), diagnostics);
        out.bg_hover = resolve_optional_token(
            patch.bg_hover.as_deref(),
            format!("{prefix}.bg_hover"),
            diagnostics,
        );
        out.bg_pressed = resolve_optional_token(
            patch.bg_pressed.as_deref(),
            format!("{prefix}.bg_pressed"),
            diagnostics,
        );
        out.bg_disabled = resolve_optional_token(
            patch.bg_disabled.as_deref(),
            format!("{prefix}.bg_disabled"),
            diagnostics,
        );
        out.bg_checked = resolve_optional_token(
            patch.bg_checked.as_deref(),
            format!("{prefix}.bg_checked"),
            diagnostics,
        );
        out.fg = resolve_optional_token(patch.fg.as_deref(), format!("{prefix}.fg"), diagnostics);
        out.fg_hover = resolve_optional_token(
            patch.fg_hover.as_deref(),
            format!("{prefix}.fg_hover"),
            diagnostics,
        );
        out.fg_disabled = resolve_optional_token(
            patch.fg_disabled.as_deref(),
            format!("{prefix}.fg_disabled"),
            diagnostics,
        );
        out.border = resolve_optional_token(
            patch.border.as_deref(),
            format!("{prefix}.border"),
            diagnostics,
        );
        out.border_hover = resolve_optional_token(
            patch.border_hover.as_deref(),
            format!("{prefix}.border_hover"),
            diagnostics,
        );
        out.border_disabled = resolve_optional_token(
            patch.border_disabled.as_deref(),
            format!("{prefix}.border_disabled"),
            diagnostics,
        );
        out.border_selected = resolve_optional_token(
            patch.border_selected.as_deref(),
            format!("{prefix}.border_selected"),
            diagnostics,
        );
        out.accent = resolve_optional_token(
            patch.accent.as_deref(),
            format!("{prefix}.accent"),
            diagnostics,
        );
        out.track = resolve_optional_token(
            patch.track.as_deref(),
            format!("{prefix}.track"),
            diagnostics,
        );
        out.thumb = resolve_optional_token(
            patch.thumb.as_deref(),
            format!("{prefix}.thumb"),
            diagnostics,
        );
        out.thumb_on = resolve_optional_token(
            patch.thumb_on.as_deref(),
            format!("{prefix}.thumb_on"),
            diagnostics,
        );
        out.thumb_disabled = resolve_optional_token(
            patch.thumb_disabled.as_deref(),
            format!("{prefix}.thumb_disabled"),
            diagnostics,
        );
        out.focus_ring = resolve_optional_token(
            patch.focus_ring.as_deref(),
            format!("{prefix}.focus_ring"),
            diagnostics,
        );

        out.radius = patch.radius.map(|v| {
            clamp_f32_with_diag(
                v,
                0.0,
                WIDGET_DIM_MAX,
                0.0,
                format!("{prefix}.radius"),
                diagnostics,
            )
        });
        out.border_width = patch.border_width.map(|v| {
            clamp_f32_with_diag(
                v,
                0.0,
                FLOATING_BORDER_WIDTH_MAX * 4.0,
                1.0,
                format!("{prefix}.border_width"),
                diagnostics,
            )
        });
        out.padding_x = patch.padding_x.map(|v| {
            clamp_f32_with_diag(
                v,
                0.0,
                FLOATING_MAX_SPACING,
                0.0,
                format!("{prefix}.padding_x"),
                diagnostics,
            )
        });
        out.padding_y = patch.padding_y.map(|v| {
            clamp_f32_with_diag(
                v,
                0.0,
                FLOATING_MAX_SPACING,
                0.0,
                format!("{prefix}.padding_y"),
                diagnostics,
            )
        });
        out.height = patch.height.map(|v| {
            clamp_f32_with_diag(
                v,
                0.0,
                WIDGET_DIM_MAX,
                0.0,
                format!("{prefix}.height"),
                diagnostics,
            )
        });
        out.size = patch.size.map(|v| {
            clamp_f32_with_diag(
                v,
                0.0,
                WIDGET_DIM_MAX,
                0.0,
                format!("{prefix}.size"),
                diagnostics,
            )
        });

        resolved.set(kind, out);
    }
    resolved
}

fn resolve_density(
    density: &ThemeDensityPatch,
    metrics: &FloatingMetricsPatch,
    intents: &ThemeIntents,
    diagnostics: &mut ThemeDiagnostics,
) -> (ResolvedDensity, FloatingSpacingPreset) {
    let spacing_preset = density
        .spacing_preset
        .or_else(|| {
            density
                .preset
                .map(ThemeDensityPreset::to_floating_spacing_preset)
        })
        .or(metrics.preset)
        .or(intents.spacing_preset)
        .unwrap_or_default();

    let density_preset = density
        .preset
        .or_else(|| {
            density
                .spacing_preset
                .map(ThemeDensityPreset::from_floating_spacing_preset)
        })
        .or_else(|| {
            metrics
                .preset
                .map(ThemeDensityPreset::from_floating_spacing_preset)
        })
        .or_else(|| {
            intents
                .spacing_preset
                .map(ThemeDensityPreset::from_floating_spacing_preset)
        })
        .unwrap_or_default();

    let baseline = density_preset.baseline();

    let control_height = match density.control_height {
        Some(v) => clamp_f32_with_diag(
            v,
            FLOATING_MIN_CTRL_HEIGHT,
            FLOATING_MAX_CTRL_HEIGHT,
            baseline.control_height,
            "density.control_height".to_owned(),
            diagnostics,
        ),
        None => match metrics.ctrl_h {
            Some(v) if v.is_finite() => v.clamp(FLOATING_MIN_CTRL_HEIGHT, FLOATING_MAX_CTRL_HEIGHT),
            _ => baseline.control_height,
        },
    };

    let control_padding_x = match density.control_padding_x {
        Some(v) => clamp_f32_with_diag(
            v,
            0.0,
            FLOATING_MAX_SPACING,
            baseline.control_padding_x,
            "density.control_padding_x".to_owned(),
            diagnostics,
        ),
        None => match metrics.btn_px {
            Some(v) if v.is_finite() => v.clamp(0.0, FLOATING_MAX_SPACING),
            _ => baseline.control_padding_x,
        },
    };

    let item_gap = match density.item_gap {
        Some(v) => clamp_f32_with_diag(
            v,
            0.0,
            FLOATING_MAX_SPACING,
            baseline.item_gap,
            "density.item_gap".to_owned(),
            diagnostics,
        ),
        None => match metrics.item_gap {
            Some(v) if v.is_finite() => v.clamp(0.0, FLOATING_MAX_SPACING),
            _ => baseline.item_gap,
        },
    };

    let section_gap = match density.section_gap {
        Some(v) => clamp_f32_with_diag(
            v,
            0.0,
            FLOATING_MAX_SPACING,
            baseline.section_gap,
            "density.section_gap".to_owned(),
            diagnostics,
        ),
        None => match metrics.section_gap {
            Some(v) if v.is_finite() => v.clamp(0.0, FLOATING_MAX_SPACING),
            _ => baseline.section_gap,
        },
    };

    let card_padding = match density.card_padding {
        Some(v) => clamp_f32_with_diag(
            v,
            0.0,
            FLOATING_MAX_SPACING,
            baseline.card_padding,
            "density.card_padding".to_owned(),
            diagnostics,
        ),
        None => match metrics.panel_pad {
            Some(v) if v.is_finite() => v.clamp(0.0, FLOATING_MAX_SPACING),
            _ => baseline.card_padding,
        },
    };

    let resolved = ResolvedDensity {
        preset: density_preset,
        spacing_preset,
        section_density: density_preset.section_density(),
        control_height,
        control_padding_x,
        item_gap,
        section_gap,
        card_padding,
    };
    (resolved, spacing_preset)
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

    let effective_overlay_patch = match &file.surfaces.overlay {
        Some(overlay_patch) => overlay_patch.merge_over(&file.overlays),
        None => file.overlays.clone(),
    };

    let tint_preset = effective_overlay_patch
        .tint_preset
        .or(file.intents.tint_preset)
        .unwrap_or_default();
    let requested_style = effective_overlay_patch
        .surface_style
        .or(file.intents.surface_style)
        .unwrap_or_default();

    let (resolved_density, spacing_preset) = resolve_density(
        &file.density,
        &file.metrics,
        &file.intents,
        &mut diagnostics,
    );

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
    let merged_recipe = effective_overlay_patch.apply_to(recipe);
    let mut metrics_input = file.metrics.to_metrics_input(spacing_preset);
    if file.density.preset.is_some() || file.density.spacing_preset.is_some() {
        metrics_input.preset = spacing_preset;
    }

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

    let mut resolved_overlay = ResolvedSurface::from_floating(
        SurfaceRole::Overlay,
        validated.surface,
        effective_theme_kind,
        effective_a11y.system_transparency_enabled,
    );
    let overlay_diag_prefix = if file.surfaces.overlay.is_some() {
        "surfaces.overlay"
    } else {
        "overlays"
    };
    apply_surface_token_overrides(
        &mut resolved_overlay,
        &effective_overlay_patch,
        overlay_diag_prefix,
        &mut diagnostics,
    );
    resolved_overlay = resolved_overlay.apply_a11y_degradation(
        effective_theme_kind,
        effective_a11y.system_transparency_enabled,
    );

    let resolved_panel = if file.surfaces.panel.is_none() && file.surfaces.overlay.is_none() {
        let mut panel_surface = ResolvedSurface::from_floating(
            SurfaceRole::Panel,
            validated.surface,
            effective_theme_kind,
            effective_a11y.system_transparency_enabled,
        );
        apply_surface_token_overrides(
            &mut panel_surface,
            &file.overlays,
            "overlays",
            &mut diagnostics,
        );
        panel_surface.apply_a11y_degradation(
            effective_theme_kind,
            effective_a11y.system_transparency_enabled,
        )
    } else {
        let panel_patch = match &file.surfaces.panel {
            Some(panel_override) => panel_override.merge_over(&file.overlays),
            None => file.overlays.clone(),
        };
        let panel_preset = panel_patch
            .tint_preset
            .or(file.intents.tint_preset)
            .unwrap_or_default();
        let panel_style = panel_patch
            .surface_style
            .or(file.intents.surface_style)
            .unwrap_or_default();
        let mut panel_base = panel_preset.recipe(effective_theme_kind);
        if let Some(tab_style) = file.intents.tab_active_style {
            panel_base.tab_active_style = tab_style;
        }
        let panel_merged = panel_patch.apply_to(panel_base);
        let (panel_clamped, panel_diag) = clamp_floating_surface_recipe_l0(panel_merged);
        if file.surfaces.panel.is_some() {
            for mut item in panel_diag.items {
                if let Some(rest) = item.path.strip_prefix("overlays.") {
                    item.path = format!("surfaces.panel.{rest}");
                }
                diagnostics.push(item);
            }
        }
        let mut panel_surface = ResolvedSurface::resolve_floating(
            effective_theme_kind,
            panel_style,
            SurfaceRole::Panel,
            effective_a11y.system_transparency_enabled,
            panel_preset,
            panel_clamped,
        );
        let panel_diag_prefix = if file.surfaces.panel.is_some() {
            "surfaces.panel"
        } else {
            "overlays"
        };
        apply_surface_token_overrides(
            &mut panel_surface,
            &panel_patch,
            panel_diag_prefix,
            &mut diagnostics,
        );
        panel_surface.apply_a11y_degradation(
            effective_theme_kind,
            effective_a11y.system_transparency_enabled,
        )
    };

    let resolved_card = resolve_non_floating_role_surface(
        SurfaceRole::Card,
        file.surfaces.card.as_ref(),
        &file.intents,
        effective_theme_kind,
        effective_a11y.system_transparency_enabled,
        &mut diagnostics,
    );

    let resolved_dialog = resolve_non_floating_role_surface(
        SurfaceRole::Dialog,
        file.surfaces.dialog.as_ref(),
        &file.intents,
        effective_theme_kind,
        effective_a11y.system_transparency_enabled,
        &mut diagnostics,
    );

    let resolved_widgets = resolve_widget_styles(&file.widgets, &mut diagnostics);

    let resolved_surfaces = apply_l2_accessibility_degradation_surfaces(
        ResolvedSurfaces {
            card: resolved_card,
            panel: resolved_panel,
            overlay: resolved_overlay,
            dialog: resolved_dialog,
        },
        effective_a11y,
        &mut diagnostics,
    );

    validate_surface_l1(resolved_surfaces.card, &palette, &mut diagnostics);
    validate_surface_l1(resolved_surfaces.panel, &palette, &mut diagnostics);
    if file.surfaces.overlay.is_some() {
        validate_surface_l1(resolved_surfaces.overlay, &palette, &mut diagnostics);
    }
    validate_surface_l1(resolved_surfaces.dialog, &palette, &mut diagnostics);
    validate_widget_styles_l1(
        &resolved_widgets,
        &resolved_surfaces,
        &palette,
        &mut diagnostics,
    );
    validate_density_l1(&resolved_density, &mut diagnostics);

    let resolved = ResolvedTheme {
        schema_version: file.schema_version,
        theme_kind: effective_theme_kind,
        tint_preset,
        requested_style,
        clamped_recipe: validated.clamped_recipe,
        palette,
        surface: validated.surface,
        surfaces: resolved_surfaces,
        widgets: resolved_widgets,
        density: resolved_density,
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
        assert!(file.surfaces.is_empty());
        assert!(file.widgets.is_empty());
        assert!(file.density.is_empty());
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

        assert!((resolved.surfaces.overlay.blur_radius - 32.0).abs() < 1e-6);
        assert!((resolved.surfaces.panel.blur_radius - 32.0).abs() < 1e-6);
        assert_eq!(resolved.surfaces.card.fill_token, Token::CARD_BG);
        assert_eq!(resolved.surfaces.dialog.fill_token, Token::ACRYLIC_FALLBACK);
        assert!(resolved.widgets.is_empty());
        assert_eq!(resolved.density, ResolvedDensity::default());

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
        for role in SurfaceRole::ALL {
            let s = hc_resolved.surface_for(role);
            assert_eq!(s.effective_style, SurfaceStyle::Solid);
            assert_eq!(s.blur_radius, 0.0);
            assert_eq!(s.fill_opacity, 1.0);
            assert_eq!(s.acrylic_preset, None);
        }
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

    #[test]
    fn generalized_surfaces_widgets_and_density_deserialize_resolve_and_roundtrip() {
        let json = r#"{
            "schema_version": 1,
            "meta": { "id": "framework-v1", "name": "Framework V1" },
            "surfaces": {
                "card": {
                    "surface_style": "Solid",
                    "fill_token": "SURFACE_RAISED",
                    "border_width": 1.5,
                    "shadow_scale": 0.5
                },
                "panel": {
                    "tint_preset": "cool-slate",
                    "blur_radius": 30.0,
                    "surface_opacity": 0.80
                },
                "overlay": {
                    "tint_preset": "deep-clear",
                    "blur_radius": 22.0,
                    "surface_opacity": 0.62
                },
                "dialog": {
                    "surface_style": "Flat",
                    "border_token": "CARD_BORDER",
                    "border_width": 1.25
                },
                "x_future_surface": { "enabled": true }
            },
            "widgets": {
                "button": {
                    "bg": "PRIMARY",
                    "fg": "ON_PRIMARY",
                    "radius": 8.0,
                    "padding_x": 14.0,
                    "height": 34.0
                },
                "text_input": {
                    "bg": "SURFACE_SUNKEN",
                    "border": "CARD_BORDER",
                    "focus_ring": "PRIMARY",
                    "radius": 6.0
                },
                "dialog": {
                    "bg": "CUSTOM_2",
                    "radius": 12.0
                },
                "list-box": {
                    "border_selected": "PRIMARY",
                    "item_future_key": 7
                },
                "navigation_view": {
                    "accent": "PRIMARY",
                    "padding_y": 6.0
                },
                "form_field": {
                    "fg_disabled": "TEXT_DISABLED",
                    "size": 16.0
                }
            },
            "density": {
                "preset": "compact",
                "control_height": 30.0,
                "section_gap": 14.0,
                "x_future_density": "dense"
            }
        }"#;

        let parsed = from_json_str(json).expect("generalized schema_version=1 must deserialize");
        let serialized = to_json_string_pretty(&parsed).expect("serialize generalized ThemeFile");
        let reparsed = from_json_str(&serialized).expect("reparse serialized ThemeFile");
        assert_eq!(reparsed, parsed);

        let base_set = ThemeSet::default_set();
        let (resolved, diagnostics) = resolve_theme_file(&parsed, &base_set, default_dark_ctx());
        assert!(diagnostics.passed());
        assert_eq!(diagnostics.warning_count(), 0);

        assert_eq!(resolved.surfaces.card.role, SurfaceRole::Card);
        assert_eq!(resolved.surfaces.card.effective_style, SurfaceStyle::Solid);
        assert_eq!(resolved.surfaces.card.fill_token, Token::SURFACE_RAISED);
        assert!((resolved.surfaces.card.border_width - 1.5).abs() < 1e-6);
        assert!((resolved.surfaces.card.shadow_scale - 0.5).abs() < 1e-6);

        assert_eq!(resolved.surfaces.panel.role, SurfaceRole::Panel);
        assert_eq!(
            resolved.surfaces.panel.effective_style,
            SurfaceStyle::Acrylic
        );
        assert!((resolved.surfaces.panel.blur_radius - 30.0).abs() < 1e-6);
        assert_eq!(
            resolved.surfaces.panel.fill_token,
            Token::FLOATING_GLASS_PANEL_TINT
        );

        assert_eq!(resolved.surfaces.overlay.role, SurfaceRole::Overlay);
        assert_eq!(resolved.tint_preset, FloatingTintPreset::DeepClear);
        assert!((resolved.surfaces.overlay.blur_radius - 22.0).abs() < 1e-6);
        assert!((resolved.surface.blur_radius - 22.0).abs() < 1e-6);

        assert_eq!(resolved.surfaces.dialog.role, SurfaceRole::Dialog);
        assert_eq!(resolved.surfaces.dialog.effective_style, SurfaceStyle::Flat);
        assert_eq!(resolved.surfaces.dialog.border_token, Token::CARD_BORDER);
        assert_eq!(resolved.surfaces.dialog.shadow_scale, 0.0);

        let btn = resolved.widget_style(ThemeWidgetKind::Button);
        assert_eq!(btn.bg, Some(Token::PRIMARY));
        assert_eq!(btn.fg, Some(Token::ON_PRIMARY));
        assert_eq!(btn.radius, Some(8.0));
        assert_eq!(btn.padding_x, Some(14.0));
        assert_eq!(btn.height, Some(34.0));

        let dialog_w = resolved.widget_style(ThemeWidgetKind::Dialog);
        assert_eq!(dialog_w.bg, Some(Token::custom(2)));
        assert_eq!(dialog_w.radius, Some(12.0));

        let list_box = resolved.widget_style(ThemeWidgetKind::ListBox);
        assert_eq!(list_box.border_selected, Some(Token::PRIMARY));

        let nav = resolved.widget_style(ThemeWidgetKind::NavigationView);
        assert_eq!(nav.accent, Some(Token::PRIMARY));
        assert_eq!(nav.padding_y, Some(6.0));

        let form = resolved.widget_style(ThemeWidgetKind::FormField);
        assert_eq!(form.fg_disabled, Some(Token::TEXT_DISABLED));
        assert_eq!(form.size, Some(16.0));

        assert_eq!(resolved.density.preset, ThemeDensityPreset::Compact);
        assert_eq!(
            resolved.density.spacing_preset,
            FloatingSpacingPreset::Compact
        );
        assert_eq!(resolved.density.section_density, SectionDensity::Compact);
        assert!((resolved.density.control_height - 30.0).abs() < 1e-6);
        assert!((resolved.density.section_gap - 14.0).abs() < 1e-6);
        assert_eq!(resolved.metrics.preset, FloatingSpacingPreset::Compact);
        assert_eq!(resolved.to_lut().bytes().len(), crate::LUT_BYTES);
    }

    #[test]
    fn legacy_overlays_and_metrics_fallback_when_new_sections_omitted_and_overridden_when_present()
    {
        let base_set = ThemeSet::default_set();
        let ctx = default_dark_ctx();

        let legacy_json = r#"{
            "schema_version": 1,
            "overlays": {
                "tint_preset": "warm-paper",
                "blur_radius": 26.0,
                "surface_opacity": 0.72
            },
            "metrics": {
                "preset": "compact",
                "ctrl_h": 29.0,
                "panel_pad": 11.0
            }
        }"#;
        let legacy_file = from_json_str(legacy_json).expect("legacy file must deserialize");
        let (legacy_resolved, legacy_diag) = resolve_theme_file(&legacy_file, &base_set, ctx);
        assert!(legacy_diag.passed());
        assert_eq!(legacy_resolved.tint_preset, FloatingTintPreset::WarmPaper);
        assert!((legacy_resolved.surfaces.overlay.blur_radius - 26.0).abs() < 1e-6);
        assert!((legacy_resolved.surfaces.panel.blur_radius - 26.0).abs() < 1e-6);
        assert_eq!(legacy_resolved.density.preset, ThemeDensityPreset::Compact);
        assert!((legacy_resolved.density.control_height - 29.0).abs() < 1e-6);
        assert!((legacy_resolved.density.card_padding - 11.0).abs() < 1e-6);

        let mixed_json = r#"{
            "schema_version": 1,
            "overlays": {
                "tint_preset": "warm-paper",
                "blur_radius": 26.0,
                "surface_opacity": 0.72
            },
            "surfaces": {
                "overlay": {
                    "blur_radius": 34.0
                }
            },
            "metrics": {
                "preset": "compact",
                "ctrl_h": 29.0
            },
            "density": {
                "preset": "comfortable",
                "control_height": 38.0
            }
        }"#;
        let mixed_file = from_json_str(mixed_json).expect("mixed file must deserialize");
        let (mixed_resolved, mixed_diag) = resolve_theme_file(&mixed_file, &base_set, ctx);
        assert!(mixed_diag.passed());
        assert_eq!(mixed_resolved.tint_preset, FloatingTintPreset::WarmPaper);
        assert!((mixed_resolved.surfaces.overlay.blur_radius - 34.0).abs() < 1e-6);
        assert!((mixed_resolved.surfaces.overlay.fill_opacity - 0.72).abs() < 1e-6);
        assert!((mixed_resolved.surfaces.panel.blur_radius - 26.0).abs() < 1e-6);
        assert_eq!(
            mixed_resolved.density.preset,
            ThemeDensityPreset::Comfortable
        );
        assert!((mixed_resolved.density.control_height - 38.0).abs() < 1e-6);
        assert_eq!(
            mixed_resolved.metrics.preset,
            FloatingSpacingPreset::Relaxed
        );
    }

    #[test]
    fn unknown_widget_and_unknown_widget_token_emit_warnings_without_failing() {
        let json = r#"{
            "schema_version": 1,
            "widgets": {
                "future_widget": { "bg": "PRIMARY" },
                "button": { "bg": "NO_SUCH_TOKEN", "radius": -5.0 }
            }
        }"#;
        let file = from_json_str(json).expect("unknown widget must deserialize");
        let (resolved, diag) =
            resolve_theme_file(&file, &ThemeSet::default_set(), default_dark_ctx());
        assert!(diag.passed());
        assert!(
            diag.items
                .iter()
                .any(|d| d.code == DIAG_THEME_FILE_UNKNOWN_WIDGET
                    && d.path == "widgets.future_widget")
        );
        assert!(
            diag.items
                .iter()
                .any(|d| d.code == DIAG_THEME_FILE_UNKNOWN_TOKEN && d.path == "widgets.button.bg")
        );
        assert!(
            diag.items
                .iter()
                .any(|d| d.code == DIAG_L0_CLAMPED && d.path == "widgets.button.radius")
        );
        assert_eq!(resolved.widget_style(ThemeWidgetKind::Button).bg, None);
        assert_eq!(
            resolved.widget_style(ThemeWidgetKind::Button).radius,
            Some(0.0)
        );
    }

    #[test]
    fn all_four_surface_roles_hard_degrade_to_solid_under_a11y_gates() {
        let json = r#"{
            "schema_version": 1,
            "surfaces": {
                "card": { "surface_style": "Acrylic", "blur_radius": 20.0, "surface_opacity": 0.65 },
                "panel": { "surface_style": "Acrylic", "blur_radius": 24.0, "surface_opacity": 0.70 },
                "overlay": { "surface_style": "Acrylic", "blur_radius": 28.0, "surface_opacity": 0.60 },
                "dialog": { "surface_style": "Acrylic", "blur_radius": 18.0, "surface_opacity": 0.75 }
            }
        }"#;
        let file = from_json_str(json).expect("deserialize all 4 surfaces");
        let base_set = ThemeSet::default_set();

        for a11y in [
            AccessibilityContext::new(ThemeKind::HighContrast, true),
            AccessibilityContext::new(ThemeKind::Dark, false),
            AccessibilityContext::new(ThemeKind::Light, false),
        ] {
            let ctx = ThemeResolveContext::new(a11y, CornerContext::default(), 1.0);
            let (resolved, _) = resolve_theme_file(&file, &base_set, ctx);
            for role in SurfaceRole::ALL {
                let surface = resolved.surface_for(role);
                assert_eq!(surface.effective_style, SurfaceStyle::Solid);
                assert_eq!(surface.blur_radius, 0.0);
                assert_eq!(surface.fill_opacity, 1.0);
                assert_eq!(surface.acrylic_preset, None);
                assert_eq!(surface.luminosity_opacity, 0.0);
                assert_eq!(surface.noise_opacity, 0.0);
                if matches!(a11y.theme_kind, ThemeKind::HighContrast) {
                    assert!(surface.border_width >= 1.0);
                    assert_eq!(surface.border_opacity, 1.0);
                }
            }
        }
    }

    #[test]
    fn theme_widget_kind_covers_all_eighteen_canonical_kinds() {
        assert_eq!(ThemeWidgetKind::COUNT, 18);
        assert_eq!(ThemeWidgetKind::ALL.len(), 18);
        for (idx, kind) in ThemeWidgetKind::ALL.into_iter().enumerate() {
            assert_eq!(kind.index(), idx);
            assert_eq!(ThemeWidgetKind::parse(kind.name()), Some(kind));
            let json = serde_json::to_string(&kind).expect("serialize ThemeWidgetKind");
            let back: ThemeWidgetKind =
                serde_json::from_str(&json).expect("deserialize ThemeWidgetKind");
            assert_eq!(back, kind);
        }
        assert_eq!(
            ThemeWidgetKind::parse("context-menu"),
            Some(ThemeWidgetKind::ContextMenu)
        );
    }

    #[test]
    fn theme_file_v1_backward_compat_and_context_menu_override() {
        let legacy_json = r#"{
            "schema_version": 1,
            "meta": { "id": "legacy-v1", "name": "Legacy V1" },
            "widgets": {
                "button": { "radius": 6.0 }
            }
        }"#;
        let legacy: ThemeFile = serde_json::from_str(legacy_json)
            .expect("deserialize legacy v1 theme without context_menu");
        let resolve_ctx = ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        );
        let (legacy_resolved, legacy_diags) =
            resolve_theme_file(&legacy, &ThemeSet::default_set(), resolve_ctx);
        assert!(
            !legacy_diags.has_errors(),
            "legacy v1 theme should resolve without errors: {legacy_diags:?}"
        );
        assert!(
            legacy_resolved
                .widget_style(ThemeWidgetKind::ContextMenu)
                .is_empty()
        );

        let override_json = r#"{
            "schema_version": 1,
            "meta": { "id": "ctx-menu-v1", "name": "ContextMenu Override" },
            "widgets": {
                "context_menu": {
                    "bg": "SURFACE_RAISED",
                    "border": "CARD_BORDER",
                    "radius": 12.0,
                    "border_width": 1.5,
                    "padding_x": 14.0,
                    "padding_y": 6.0,
                    "height": 34.0
                }
            }
        }"#;
        let custom: ThemeFile =
            serde_json::from_str(override_json).expect("deserialize v1 theme with context_menu");
        let (resolved, diags) = resolve_theme_file(&custom, &ThemeSet::default_set(), resolve_ctx);
        assert!(
            !diags.has_errors(),
            "context_menu override should validate cleanly: {diags:?}"
        );
        let cm = resolved.widget_style(ThemeWidgetKind::ContextMenu);
        assert_eq!(cm.bg, Some(Token::SURFACE_RAISED));
        assert_eq!(cm.border, Some(Token::CARD_BORDER));
        assert_eq!(cm.radius, Some(12.0));
        assert_eq!(cm.border_width, Some(1.5));
        assert_eq!(cm.padding_x, Some(14.0));
        assert_eq!(cm.padding_y, Some(6.0));
        assert_eq!(cm.height, Some(34.0));
    }
}
