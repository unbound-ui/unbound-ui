use std::time::Instant;

use unbound_app::theme_editor_window::{
    ThemeEditorBridge, ThemeEditorHostEnv, ThemeEditorHostUpdate,
};
use unbound_i18n::Locale;
use unbound_math::Color;
use unbound_theme::{
    DiagnosticSeverity, FLOATING_BLUR_MAX, FLOATING_BLUR_MIN, FLOATING_BORDER_OPACITY_MAX,
    FLOATING_BORDER_OPACITY_MIN, FLOATING_BORDER_WIDTH_MAX, FLOATING_BORDER_WIDTH_MIN,
    FLOATING_LUMINOSITY_OPACITY_MAX, FLOATING_LUMINOSITY_OPACITY_MIN, FLOATING_MAX_CTRL_HEIGHT,
    FLOATING_MAX_DOCK_WIDTH, FLOATING_MAX_PANEL_WIDTH, FLOATING_MAX_SEG_HEIGHT,
    FLOATING_MAX_SPACING, FLOATING_MIN_CTRL_HEIGHT, FLOATING_MIN_DOCK_WIDTH,
    FLOATING_MIN_PANEL_WIDTH, FLOATING_MIN_SEG_HEIGHT, FLOATING_NOISE_OPACITY_MAX,
    FLOATING_NOISE_OPACITY_MIN, FLOATING_PANEL_ALPHA_MAX, FLOATING_SATURATION_MAX,
    FLOATING_SATURATION_MIN, FLOATING_SURFACE_OPACITY_MAX, FLOATING_SURFACE_OPACITY_MIN,
    FloatingMetrics, FloatingSpacingPreset, FloatingSurfaceRecipe, FloatingTintPreset,
    SurfaceStyle, TabActiveStyle, ThemeDiagnostics, ThemeDirtyFlags, ThemeEditorSession, ThemeFile,
    ThemeImportError, ThemeKind, ThemeSafeFix, ThemeSet, Token, parse_token_name,
};

use crate::theme_editor::i18n::{
    ThemeEditorStrings, accent_preset_label_for_locale, host_theme_label_for_locale,
    palette_slot_label_for_locale, preset_label_for_locale, section_title_for_locale,
    spacing_preset_label_for_locale, surface_style_label_for_locale,
    tab_active_style_label_for_locale,
};

pub const SLIDER_SURFACE_OPACITY_MIN: f32 = FLOATING_SURFACE_OPACITY_MIN;
pub const SLIDER_SURFACE_OPACITY_MAX: f32 = FLOATING_SURFACE_OPACITY_MAX;
pub const SLIDER_BLUR_RADIUS_MIN: f32 = FLOATING_BLUR_MIN;
pub const SLIDER_BLUR_RADIUS_MAX: f32 = FLOATING_BLUR_MAX;
pub const SLIDER_SATURATION_MIN: f32 = FLOATING_SATURATION_MIN;
pub const SLIDER_SATURATION_MAX: f32 = FLOATING_SATURATION_MAX;
pub const SLIDER_PANEL_ALPHA_DELTA_MIN: f32 = 0.0;
pub const SLIDER_LUMINOSITY_OPACITY_MIN: f32 = FLOATING_LUMINOSITY_OPACITY_MIN;
pub const SLIDER_LUMINOSITY_OPACITY_MAX: f32 = FLOATING_LUMINOSITY_OPACITY_MAX;
pub const SLIDER_NOISE_OPACITY_MIN: f32 = FLOATING_NOISE_OPACITY_MIN;
pub const SLIDER_NOISE_OPACITY_MAX: f32 = FLOATING_NOISE_OPACITY_MAX;
pub const SLIDER_BORDER_OPACITY_MIN: f32 = FLOATING_BORDER_OPACITY_MIN;
pub const SLIDER_BORDER_OPACITY_MAX: f32 = FLOATING_BORDER_OPACITY_MAX;
pub const SLIDER_BORDER_WIDTH_MIN: f32 = FLOATING_BORDER_WIDTH_MIN;
pub const SLIDER_BORDER_WIDTH_MAX: f32 = FLOATING_BORDER_WIDTH_MAX;
pub const SLIDER_SHADOW_SCALE_MIN: f32 = 0.0;
pub const SLIDER_SHADOW_SCALE_MAX: f32 = 2.0;
pub const SLIDER_SPACING_MIN: f32 = 0.0;
pub const SLIDER_SPACING_MAX: f32 = FLOATING_MAX_SPACING;
pub const SLIDER_CTRL_HEIGHT_MIN: f32 = FLOATING_MIN_CTRL_HEIGHT;
pub const SLIDER_CTRL_HEIGHT_MAX: f32 = FLOATING_MAX_CTRL_HEIGHT;
pub const SLIDER_PANEL_WIDTH_MIN: f32 = FLOATING_MIN_PANEL_WIDTH;
pub const SLIDER_PANEL_WIDTH_MAX: f32 = FLOATING_MAX_PANEL_WIDTH;
pub const SLIDER_DOCK_WIDTH_MIN: f32 = FLOATING_MIN_DOCK_WIDTH;
pub const SLIDER_DOCK_WIDTH_MAX: f32 = FLOATING_MAX_DOCK_WIDTH;
pub const SLIDER_SEG_HEIGHT_MIN: f32 = FLOATING_MIN_SEG_HEIGHT;
pub const SLIDER_SEG_HEIGHT_MAX: f32 = FLOATING_MAX_SEG_HEIGHT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorParseError {
    Empty,
    InvalidHex,
    OutOfRange,
}

fn linear_channel_to_srgb(c: f32) -> f32 {
    let clamped = if c.is_finite() {
        c.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

#[must_use]
pub fn linear_color_to_srgb(color: Color) -> [f32; 4] {
    [
        linear_channel_to_srgb(color.r),
        linear_channel_to_srgb(color.g),
        linear_channel_to_srgb(color.b),
        if color.a.is_finite() {
            color.a.clamp(0.0, 1.0)
        } else {
            1.0
        },
    ]
}

pub fn validate_srgb_rgba(rgba: [f32; 4]) -> Result<[f32; 4], ColorParseError> {
    for channel in rgba {
        if !channel.is_finite() || !(0.0..=1.0).contains(&channel) {
            return Err(ColorParseError::OutOfRange);
        }
    }
    Ok(rgba)
}

pub fn parse_hex_srgb(input: &str) -> Result<[f32; 4], ColorParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ColorParseError::Empty);
    }
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !hex.is_ascii() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ColorParseError::InvalidHex);
    }
    let hex_nibble = |ch: u8| -> Result<u8, ColorParseError> {
        match ch {
            b'0'..=b'9' => Ok(ch - b'0'),
            b'a'..=b'f' => Ok(ch - b'a' + 10),
            b'A'..=b'F' => Ok(ch - b'A' + 10),
            _ => Err(ColorParseError::InvalidHex),
        }
    };
    let parse_nibble = |ch: u8| -> Result<u8, ColorParseError> { Ok(hex_nibble(ch)? * 17) };
    let parse_byte = |hi: u8, lo: u8| -> Result<u8, ColorParseError> {
        Ok((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
    };

    let bytes = hex.as_bytes();
    let (r, g, b, a) = match bytes.len() {
        3 => (
            parse_nibble(bytes[0])?,
            parse_nibble(bytes[1])?,
            parse_nibble(bytes[2])?,
            255_u8,
        ),
        4 => (
            parse_nibble(bytes[0])?,
            parse_nibble(bytes[1])?,
            parse_nibble(bytes[2])?,
            parse_nibble(bytes[3])?,
        ),
        6 => (
            parse_byte(bytes[0], bytes[1])?,
            parse_byte(bytes[2], bytes[3])?,
            parse_byte(bytes[4], bytes[5])?,
            255_u8,
        ),
        8 => (
            parse_byte(bytes[0], bytes[1])?,
            parse_byte(bytes[2], bytes[3])?,
            parse_byte(bytes[4], bytes[5])?,
            parse_byte(bytes[6], bytes[7])?,
        ),
        _ => return Err(ColorParseError::InvalidHex),
    };

    Ok([
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        f32::from(a) / 255.0,
    ])
}

#[must_use]
pub fn format_srgb_hex(rgba: [f32; 4]) -> String {
    let to_u8 = |v: f32| -> u8 {
        if v.is_finite() {
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    };
    let [r, g, b, a] = [
        to_u8(rgba[0]),
        to_u8(rgba[1]),
        to_u8(rgba[2]),
        to_u8(rgba[3]),
    ];
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccentColorPreset {
    FluentBlue,
    Emerald,
    Amber,
    Crimson,
    Violet,
}

impl AccentColorPreset {
    pub const ALL: [Self; 5] = [
        Self::FluentBlue,
        Self::Emerald,
        Self::Amber,
        Self::Crimson,
        Self::Violet,
    ];

    #[must_use]
    pub const fn srgb(self) -> [f32; 4] {
        match self {
            Self::FluentBlue => [0.0 / 255.0, 120.0 / 255.0, 212.0 / 255.0, 1.0],
            Self::Emerald => [16.0 / 255.0, 124.0 / 255.0, 16.0 / 255.0, 1.0],
            Self::Amber => [217.0 / 255.0, 119.0 / 255.0, 6.0 / 255.0, 1.0],
            Self::Crimson => [209.0 / 255.0, 52.0 / 255.0, 56.0 / 255.0, 1.0],
            Self::Violet => [124.0 / 255.0, 58.0 / 255.0, 237.0 / 255.0, 1.0],
        }
    }

    #[must_use]
    pub const fn label_for_locale(self, locale: Locale) -> &'static str {
        accent_preset_label_for_locale(locale, self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaletteOverrideSlot {
    TextPrimary,
    TextSecondary,
    Surface,
    SurfaceRaised,
    CanvasBackdrop,
    FloatingGlassTint,
    Outline,
}

impl PaletteOverrideSlot {
    pub const ALL: [Self; 7] = [
        Self::TextPrimary,
        Self::TextSecondary,
        Self::Surface,
        Self::SurfaceRaised,
        Self::CanvasBackdrop,
        Self::FloatingGlassTint,
        Self::Outline,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::TextPrimary => 0,
            Self::TextSecondary => 1,
            Self::Surface => 2,
            Self::SurfaceRaised => 3,
            Self::CanvasBackdrop => 4,
            Self::FloatingGlassTint => 5,
            Self::Outline => 6,
        }
    }

    #[must_use]
    pub const fn token(self) -> Token {
        match self {
            Self::TextPrimary => Token::TEXT_PRIMARY,
            Self::TextSecondary => Token::TEXT_SECONDARY,
            Self::Surface => Token::SURFACE,
            Self::SurfaceRaised => Token::SURFACE_RAISED,
            Self::CanvasBackdrop => Token::CANVAS_BACKDROP,
            Self::FloatingGlassTint => Token::FLOATING_GLASS_TINT,
            Self::Outline => Token::OUTLINE,
        }
    }

    #[must_use]
    pub const fn token_name(self) -> &'static str {
        match self {
            Self::TextPrimary => "TEXT_PRIMARY",
            Self::TextSecondary => "TEXT_SECONDARY",
            Self::Surface => "SURFACE",
            Self::SurfaceRaised => "SURFACE_RAISED",
            Self::CanvasBackdrop => "CANVAS_BACKDROP",
            Self::FloatingGlassTint => "FLOATING_GLASS_TINT",
            Self::Outline => "OUTLINE",
        }
    }

    #[must_use]
    pub fn from_token_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.token_name() == name)
    }

    #[must_use]
    pub const fn label_for_locale(self, locale: Locale) -> &'static str {
        palette_slot_label_for_locale(locale, self)
    }
}

#[must_use]
pub fn panel_alpha_delta_max_for_opacity(surface_opacity: f32) -> f32 {
    let clamped_opacity = clamp_slider_value(
        surface_opacity,
        SLIDER_SURFACE_OPACITY_MIN,
        SLIDER_SURFACE_OPACITY_MAX,
    );
    (FLOATING_PANEL_ALPHA_MAX - clamped_opacity).max(0.0)
}

#[must_use]
fn clamp_slider_value(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeEditorSection {
    SurfaceAndOpacity,
    BorderAndShadow,
    CornerAndMetrics,
    TabActiveStyle,
    AccentAndPalette,
    ImportExportShare,
}

impl ThemeEditorSection {
    pub const ALL: [Self; 6] = [
        Self::SurfaceAndOpacity,
        Self::BorderAndShadow,
        Self::CornerAndMetrics,
        Self::TabActiveStyle,
        Self::AccentAndPalette,
        Self::ImportExportShare,
    ];

    #[must_use]
    pub const fn title_for_locale(self, locale: Locale) -> &'static str {
        section_title_for_locale(locale, self)
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        self.title_for_locale(Locale::ZhCn)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeEditorNoticeTone {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeEditorNotice {
    pub tone: ThemeEditorNoticeTone,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ThemeEditorAction {
    SelectPreset(FloatingTintPreset),
    Undo,
    Redo,
    ToggleKeepHostActivePreview,
    ToggleDiagnosticsDrawer,
    ApplySafeFix {
        code: String,
        path: String,
    },
    ApplyAllSafeFixes,
    SetSurfaceStyle(SurfaceStyle),
    SetSurfaceOpacity(f32),
    SetBlurRadius(f32),
    SetSaturation(f32),
    SetPanelAlphaDelta(f32),
    SetLuminosityOpacity(f32),
    SetNoiseOpacity(f32),
    SetBorderOpacity(f32),
    SetBorderWidth(f32),
    SetShadowScale(f32),
    SetSpacingPreset(FloatingSpacingPreset),
    SetEdgeInset(f32),
    SetBarPad(f32),
    SetCtrlHeight(f32),
    SetPanelPad(f32),
    SetSectionGap(f32),
    SetPanelWidth(f32),
    SetDockWidth(f32),
    SetSegHeight(f32),
    SetBtnGap(f32),
    SetClusterGap(f32),
    SetTabActiveStyle(TabActiveStyle),
    SetAccentSrgb([f32; 4]),
    ApplyAccentHex(String),
    ApplyAccentHexFromInput,
    ResetAccent,
    SetPaletteOverride {
        token: String,
        rgba: [f32; 4],
    },
    ApplyPaletteOverrideHex {
        slot: PaletteOverrideSlot,
        hex: String,
    },
    ApplyPaletteOverrideHexFromInput(PaletteOverrideSlot),
    ResetPaletteOverride(String),
    ResetAllPaletteOverrides,
    ExportJson,
    CopyShareJson,
    ImportJsonFromBuffer,
    UpdateJsonBuffer(String),
    ResetToSafeDefault,
    Discard,
    Apply,
    RequestClose,
    ConfirmApplyAndClose,
    ConfirmDiscardAndClose,
    CancelClose,
    MinimizeWindow,
    StartWindowDrag,
}

impl ThemeEditorAction {
    #[must_use]
    pub const fn is_slider(&self) -> bool {
        matches!(
            self,
            Self::SetSurfaceOpacity(_)
                | Self::SetBlurRadius(_)
                | Self::SetSaturation(_)
                | Self::SetPanelAlphaDelta(_)
                | Self::SetLuminosityOpacity(_)
                | Self::SetNoiseOpacity(_)
                | Self::SetBorderOpacity(_)
                | Self::SetBorderWidth(_)
                | Self::SetShadowScale(_)
                | Self::SetEdgeInset(_)
                | Self::SetBarPad(_)
                | Self::SetCtrlHeight(_)
                | Self::SetPanelPad(_)
                | Self::SetSectionGap(_)
                | Self::SetPanelWidth(_)
                | Self::SetDockWidth(_)
                | Self::SetSegHeight(_)
                | Self::SetBtnGap(_)
                | Self::SetClusterGap(_)
        )
    }
}

#[must_use]
pub const fn host_theme_label(kind: ThemeKind) -> &'static str {
    host_theme_label_for_locale(Locale::ZhCn, kind)
}

#[must_use]
pub const fn preset_label(preset: FloatingTintPreset) -> &'static str {
    preset_label_for_locale(Locale::ZhCn, preset)
}

#[must_use]
pub const fn surface_style_label(style: SurfaceStyle) -> &'static str {
    surface_style_label_for_locale(Locale::ZhCn, style)
}

#[must_use]
pub const fn spacing_preset_label(preset: FloatingSpacingPreset) -> &'static str {
    spacing_preset_label_for_locale(Locale::ZhCn, preset)
}

#[must_use]
pub const fn tab_active_style_label(style: TabActiveStyle) -> &'static str {
    tab_active_style_label_for_locale(Locale::ZhCn, style)
}

pub struct ThemeEditorController {
    bridge: ThemeEditorBridge,
    session: ThemeEditorSession,
    host_env: ThemeEditorHostEnv,
    host_env_generation: u64,
    diagnostics_drawer_open: bool,
    close_confirm_open: bool,
    json_buffer: String,
    accent_hex_buffer: String,
    palette_hex_buffers: [String; PaletteOverrideSlot::ALL.len()],
    notice: Option<ThemeEditorNotice>,
    clock_origin: Instant,
}

impl ThemeEditorController {
    #[must_use]
    pub fn new(bridge: ThemeEditorBridge) -> Self {
        let host_env = bridge.host_env();
        let host_env_generation = bridge.host_env_generation();
        let initial_file = bridge.initial_file();
        let session = ThemeEditorSession::new(
            initial_file,
            ThemeSet::default_set(),
            host_env.resolve_context(),
        );
        let json_buffer = session.export_draft_json().unwrap_or_default();
        let mut controller = Self {
            bridge,
            session,
            host_env,
            host_env_generation,
            diagnostics_drawer_open: false,
            close_confirm_open: false,
            json_buffer,
            accent_hex_buffer: String::new(),
            palette_hex_buffers: std::array::from_fn(|_| String::new()),
            notice: None,
            clock_origin: Instant::now(),
        };
        controller.sync_color_hex_buffers();
        controller
    }

    pub fn sync_from_bridge(&mut self) -> bool {
        let generation = self.bridge.host_env_generation();
        if generation == self.host_env_generation {
            return false;
        }
        let next_env = self.bridge.host_env();
        self.host_env_generation = generation;
        if self.host_env == next_env {
            return false;
        }
        self.host_env = next_env;
        let _ = self
            .session
            .update_resolve_context(self.host_env.resolve_context());
        self.sync_color_hex_buffers();
        true
    }

    #[must_use]
    pub const fn host_env(&self) -> &ThemeEditorHostEnv {
        &self.host_env
    }

    #[must_use]
    pub const fn locale(&self) -> Locale {
        self.host_env.locale
    }

    #[must_use]
    pub const fn strings(&self) -> ThemeEditorStrings {
        ThemeEditorStrings::for_locale(self.host_env.locale)
    }

    #[must_use]
    pub fn draft(&self) -> &ThemeFile {
        self.session.draft()
    }

    #[must_use]
    pub fn clamped_recipe(&self) -> FloatingSurfaceRecipe {
        self.session.resolved_draft().clamped_recipe
    }

    #[must_use]
    pub fn resolved_metrics(&self) -> FloatingMetrics {
        self.session.resolved_draft().metrics
    }

    #[must_use]
    pub fn current_preset(&self) -> FloatingTintPreset {
        self.session
            .draft()
            .overlays
            .tint_preset
            .or(self.session.draft().intents.tint_preset)
            .unwrap_or(self.session.resolved_draft().tint_preset)
    }

    #[must_use]
    pub fn current_surface_style(&self) -> SurfaceStyle {
        self.session
            .draft()
            .overlays
            .surface_style
            .or(self.session.draft().intents.surface_style)
            .unwrap_or(self.session.resolved_draft().requested_style)
    }

    #[must_use]
    pub fn current_spacing_preset(&self) -> FloatingSpacingPreset {
        self.session
            .draft()
            .metrics
            .preset
            .or(self.session.draft().intents.spacing_preset)
            .unwrap_or(FloatingSpacingPreset::Standard)
    }

    #[must_use]
    pub fn current_tab_active_style(&self) -> TabActiveStyle {
        self.session
            .draft()
            .overlays
            .tab_active_style
            .or(self.session.draft().intents.tab_active_style)
            .unwrap_or(
                self.session
                    .resolved_draft()
                    .clamped_recipe
                    .tab_active_style,
            )
    }

    #[must_use]
    pub fn has_uncommitted_changes(&self) -> bool {
        self.session.has_uncommitted_changes()
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.session.can_redo()
    }

    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.session.undo_len()
    }

    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.session.redo_len()
    }

    #[must_use]
    pub const fn has_active_continuous_edit(&self) -> bool {
        self.session.has_active_continuous_edit()
    }

    #[must_use]
    pub fn panel_alpha_delta_max(&self) -> f32 {
        panel_alpha_delta_max_for_opacity(self.clamped_recipe().surface_opacity)
    }

    #[must_use]
    pub fn diagnostics(&self) -> &ThemeDiagnostics {
        self.session.diagnostics()
    }

    pub fn commit_continuous_edit(&mut self) -> bool {
        if !self.session.has_active_continuous_edit() {
            return false;
        }
        self.session.commit_continuous_edit();
        true
    }

    #[must_use]
    pub fn keep_host_active_preview(&self) -> bool {
        self.bridge.keep_host_active_preview()
    }

    #[must_use]
    pub const fn diagnostics_drawer_open(&self) -> bool {
        self.diagnostics_drawer_open
    }

    #[must_use]
    pub const fn close_confirm_open(&self) -> bool {
        self.close_confirm_open
    }

    #[must_use]
    pub fn json_buffer(&self) -> &str {
        &self.json_buffer
    }

    #[must_use]
    pub fn accent_hex_buffer(&self) -> &str {
        &self.accent_hex_buffer
    }

    #[must_use]
    pub fn palette_hex_buffer(&self, slot: PaletteOverrideSlot) -> &str {
        &self.palette_hex_buffers[slot.index()]
    }

    #[must_use]
    pub fn has_accent_override(&self) -> bool {
        self.session.draft().intents.accent_srgb.is_some()
    }

    #[must_use]
    pub fn resolved_accent_srgb(&self) -> [f32; 4] {
        self.session.draft().intents.accent_srgb.unwrap_or_else(|| {
            linear_color_to_srgb(self.session.resolved_draft().palette.color(Token::ACCENT))
        })
    }

    #[must_use]
    pub fn has_palette_override(&self, token_name: &str) -> bool {
        self.session
            .draft()
            .palette_overrides
            .contains_key(token_name)
    }

    #[must_use]
    pub fn has_any_palette_overrides(&self) -> bool {
        !self.session.draft().palette_overrides.is_empty()
    }

    #[must_use]
    pub fn resolved_slot_srgb(&self, slot: PaletteOverrideSlot) -> [f32; 4] {
        self.session
            .draft()
            .palette_overrides
            .get(slot.token_name())
            .copied()
            .unwrap_or_else(|| {
                linear_color_to_srgb(self.session.resolved_draft().palette.color(slot.token()))
            })
    }

    fn sync_color_hex_buffers(&mut self) {
        self.accent_hex_buffer = format_srgb_hex(self.resolved_accent_srgb());
        for slot in PaletteOverrideSlot::ALL {
            self.palette_hex_buffers[slot.index()] = format_srgb_hex(self.resolved_slot_srgb(slot));
        }
    }

    #[must_use]
    pub fn notice(&self) -> Option<&ThemeEditorNotice> {
        self.notice.as_ref()
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.session
            .diagnostics()
            .items
            .iter()
            .filter(|d| {
                matches!(
                    d.severity,
                    DiagnosticSeverity::Warning | DiagnosticSeverity::Error
                )
            })
            .count()
    }

    #[must_use]
    pub fn safe_fixes(&self) -> Vec<ThemeSafeFix> {
        self.session.available_safe_fixes()
    }

    fn set_notice(&mut self, tone: ThemeEditorNoticeTone, message: String) {
        self.notice = Some(ThemeEditorNotice { tone, message });
    }

    fn publish_draft(&mut self, dirty_flags: ThemeDirtyFlags, committed_file: Option<ThemeFile>) {
        let resolved = self.session.resolved_draft().clone();
        self.bridge.publish_host_update(ThemeEditorHostUpdate {
            resolved,
            dirty_flags,
            committed_file,
        });
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn edit_slider_coalesced(
        &mut self,
        coalesce_key: &'static str,
        now_ms: u64,
        edit: impl FnOnce(&mut ThemeFile),
    ) -> bool {
        let outcome = self
            .session
            .edit_draft_coalesced(coalesce_key, now_ms, edit);
        if outcome.changed {
            self.publish_draft(outcome.dirty_flags, None);
        }
        outcome.changed
    }

    pub fn handle_action(&mut self, action: ThemeEditorAction) -> bool {
        let now_ms = self.now_ms();
        self.handle_action_at(action, now_ms)
    }

    pub fn handle_action_at(&mut self, action: ThemeEditorAction, now_ms: u64) -> bool {
        if !action.is_slider()
            && !matches!(
                action,
                ThemeEditorAction::MinimizeWindow | ThemeEditorAction::StartWindowDrag
            )
        {
            self.session.commit_continuous_edit();
        }
        match action {
            ThemeEditorAction::SelectPreset(preset) => {
                let outcome = self.session.reset_to_preset(preset);
                self.sync_color_hex_buffers();
                self.publish_draft(outcome.dirty_flags, None);
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    strings.notice_preset_switched(preset),
                );
                true
            }
            ThemeEditorAction::Undo => {
                if !self.session.can_undo() {
                    return false;
                }
                let outcome = self.session.undo();
                self.sync_color_hex_buffers();
                self.publish_draft(outcome.dirty_flags, None);
                true
            }
            ThemeEditorAction::Redo => {
                if !self.session.can_redo() {
                    return false;
                }
                let outcome = self.session.redo();
                self.sync_color_hex_buffers();
                self.publish_draft(outcome.dirty_flags, None);
                true
            }
            ThemeEditorAction::ToggleKeepHostActivePreview => {
                let next = !self.bridge.keep_host_active_preview();
                self.bridge.set_keep_host_active_preview(next);
                true
            }
            ThemeEditorAction::ToggleDiagnosticsDrawer => {
                self.diagnostics_drawer_open = !self.diagnostics_drawer_open;
                true
            }
            ThemeEditorAction::ApplySafeFix { code, path } => {
                let outcome = self.session.apply_safe_fix(&code, &path);
                if outcome.changed {
                    self.sync_color_hex_buffers();
                    self.publish_draft(outcome.dirty_flags, None);
                    let strings = self.strings();
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        strings.notice_safe_fix_applied.to_owned(),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::ApplyAllSafeFixes => {
                let outcome = self.session.apply_all_safe_fixes();
                if outcome.changed {
                    self.sync_color_hex_buffers();
                    self.publish_draft(outcome.dirty_flags, None);
                    let strings = self.strings();
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        strings.notice_all_safe_fixes_applied.to_owned(),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::SetSurfaceStyle(style) => {
                let outcome = self.session.edit_draft(|f| {
                    f.intents.surface_style = Some(style);
                    f.overlays.surface_style = Some(style);
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetSurfaceOpacity(value) => {
                let clamped = clamp_slider_value(
                    value,
                    SLIDER_SURFACE_OPACITY_MIN,
                    SLIDER_SURFACE_OPACITY_MAX,
                );
                let max_delta = panel_alpha_delta_max_for_opacity(clamped);
                let current_delta = self.clamped_recipe().panel_alpha_delta;
                self.edit_slider_coalesced("overlays.surface_opacity", now_ms, |f| {
                    f.overlays.surface_opacity = Some(clamped);
                    if f.overlays.panel_alpha_delta.unwrap_or(current_delta) > max_delta {
                        f.overlays.panel_alpha_delta = Some(max_delta);
                    }
                })
            }
            ThemeEditorAction::SetBlurRadius(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_BLUR_RADIUS_MIN, SLIDER_BLUR_RADIUS_MAX);
                self.edit_slider_coalesced("overlays.blur_radius", now_ms, |f| {
                    f.overlays.blur_radius = Some(clamped);
                })
            }
            ThemeEditorAction::SetSaturation(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_SATURATION_MIN, SLIDER_SATURATION_MAX);
                self.edit_slider_coalesced("overlays.saturation", now_ms, |f| {
                    f.overlays.saturation = Some(clamped);
                })
            }
            ThemeEditorAction::SetPanelAlphaDelta(value) => {
                let max_delta = self.panel_alpha_delta_max();
                let clamped = clamp_slider_value(value, SLIDER_PANEL_ALPHA_DELTA_MIN, max_delta);
                self.edit_slider_coalesced("overlays.panel_alpha_delta", now_ms, |f| {
                    f.overlays.panel_alpha_delta = Some(clamped);
                })
            }
            ThemeEditorAction::SetLuminosityOpacity(value) => {
                let clamped = clamp_slider_value(
                    value,
                    SLIDER_LUMINOSITY_OPACITY_MIN,
                    SLIDER_LUMINOSITY_OPACITY_MAX,
                );
                self.edit_slider_coalesced("overlays.luminosity_opacity", now_ms, |f| {
                    f.overlays.luminosity_opacity = Some(clamped);
                })
            }
            ThemeEditorAction::SetNoiseOpacity(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_NOISE_OPACITY_MIN, SLIDER_NOISE_OPACITY_MAX);
                self.edit_slider_coalesced("overlays.noise_opacity", now_ms, |f| {
                    f.overlays.noise_opacity = Some(clamped);
                })
            }
            ThemeEditorAction::SetBorderOpacity(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_BORDER_OPACITY_MIN, SLIDER_BORDER_OPACITY_MAX);
                self.edit_slider_coalesced("overlays.border_opacity", now_ms, |f| {
                    f.overlays.border_opacity = Some(clamped);
                })
            }
            ThemeEditorAction::SetBorderWidth(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_BORDER_WIDTH_MIN, SLIDER_BORDER_WIDTH_MAX);
                self.edit_slider_coalesced("overlays.border_width", now_ms, |f| {
                    f.overlays.border_width = Some(clamped);
                })
            }
            ThemeEditorAction::SetShadowScale(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_SHADOW_SCALE_MIN, SLIDER_SHADOW_SCALE_MAX);
                self.edit_slider_coalesced("overlays.shadow_scale", now_ms, |f| {
                    f.overlays.shadow_scale = Some(clamped);
                })
            }
            ThemeEditorAction::SetSpacingPreset(preset) => {
                let outcome = self.session.edit_draft(|f| {
                    f.intents.spacing_preset = Some(preset);
                    f.metrics.preset = Some(preset);
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetEdgeInset(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.edge_inset", now_ms, |f| {
                    f.metrics.edge_inset = Some(clamped);
                })
            }
            ThemeEditorAction::SetBarPad(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.bar_pad", now_ms, |f| {
                    f.metrics.bar_pad = Some(clamped);
                })
            }
            ThemeEditorAction::SetCtrlHeight(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_CTRL_HEIGHT_MIN, SLIDER_CTRL_HEIGHT_MAX);
                self.edit_slider_coalesced("metrics.ctrl_h", now_ms, |f| {
                    f.metrics.ctrl_h = Some(clamped);
                })
            }
            ThemeEditorAction::SetPanelPad(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.panel_pad", now_ms, |f| {
                    f.metrics.panel_pad = Some(clamped);
                })
            }
            ThemeEditorAction::SetSectionGap(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.section_gap", now_ms, |f| {
                    f.metrics.section_gap = Some(clamped);
                })
            }
            ThemeEditorAction::SetPanelWidth(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_PANEL_WIDTH_MIN, SLIDER_PANEL_WIDTH_MAX);
                self.edit_slider_coalesced("metrics.panel_w", now_ms, |f| {
                    f.metrics.panel_w = Some(clamped);
                })
            }
            ThemeEditorAction::SetDockWidth(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_DOCK_WIDTH_MIN, SLIDER_DOCK_WIDTH_MAX);
                self.edit_slider_coalesced("metrics.dock_w", now_ms, |f| {
                    f.metrics.dock_w = Some(clamped);
                })
            }
            ThemeEditorAction::SetSegHeight(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_SEG_HEIGHT_MIN, SLIDER_SEG_HEIGHT_MAX);
                self.edit_slider_coalesced("metrics.seg_h", now_ms, |f| {
                    f.metrics.seg_h = Some(clamped);
                })
            }
            ThemeEditorAction::SetBtnGap(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.btn_gap", now_ms, |f| {
                    f.metrics.btn_gap = Some(clamped);
                })
            }
            ThemeEditorAction::SetClusterGap(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.cluster_gap", now_ms, |f| {
                    f.metrics.cluster_gap = Some(clamped);
                })
            }
            ThemeEditorAction::SetTabActiveStyle(style) => {
                let outcome = self.session.edit_draft(|f| {
                    f.intents.tab_active_style = Some(style);
                    f.overlays.tab_active_style = Some(style);
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetAccentSrgb(rgba) => {
                let strings = self.strings();
                let valid = match validate_srgb_rgba(rgba) {
                    Ok(v) => v,
                    Err(_) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_color_out_of_range.to_owned(),
                        );
                        return false;
                    }
                };
                let outcome = self.session.edit_draft(|f| {
                    f.intents.accent_srgb = Some(valid);
                });
                self.sync_color_hex_buffers();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        strings.notice_accent_updated(&format_srgb_hex(valid)),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::ApplyAccentHex(hex) => {
                let strings = self.strings();
                let rgba = match parse_hex_srgb(&hex) {
                    Ok(v) => v,
                    Err(_) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_invalid_hex_color(hex.trim()),
                        );
                        return false;
                    }
                };
                let outcome = self.session.edit_draft(|f| {
                    f.intents.accent_srgb = Some(rgba);
                });
                self.sync_color_hex_buffers();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                }
                self.set_notice(
                    ThemeEditorNoticeTone::Success,
                    strings.notice_accent_updated(&format_srgb_hex(rgba)),
                );
                outcome.changed
            }
            ThemeEditorAction::ApplyAccentHexFromInput => {
                let hex = self.accent_hex_buffer.clone();
                self.handle_action_at(ThemeEditorAction::ApplyAccentHex(hex), now_ms)
            }
            ThemeEditorAction::ResetAccent => {
                if self.session.draft().intents.accent_srgb.is_none() {
                    return false;
                }
                let outcome = self.session.edit_draft(|f| {
                    f.intents.accent_srgb = None;
                });
                self.sync_color_hex_buffers();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    let strings = self.strings();
                    self.set_notice(
                        ThemeEditorNoticeTone::Info,
                        strings.notice_accent_reset.to_owned(),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::SetPaletteOverride { token, rgba } => {
                let strings = self.strings();
                let token_trimmed = token.trim();
                match parse_token_name(token_trimmed) {
                    Some(Token::NONE) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_palette_reserved_none.to_owned(),
                        );
                        return false;
                    }
                    None => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_unknown_palette_token(token_trimmed),
                        );
                        return false;
                    }
                    Some(_) => {}
                }
                let valid = match validate_srgb_rgba(rgba) {
                    Ok(v) => v,
                    Err(_) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_color_out_of_range.to_owned(),
                        );
                        return false;
                    }
                };
                let token_key = token_trimmed.to_owned();
                let outcome = self.session.edit_draft(|f| {
                    f.palette_overrides.insert(token_key.clone(), valid);
                });
                self.sync_color_hex_buffers();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    let hex = format_srgb_hex(valid);
                    let msg = match PaletteOverrideSlot::from_token_name(&token_key) {
                        Some(slot) => strings.notice_palette_override_updated(slot, &hex),
                        None => strings.notice_palette_override_updated_token(&token_key, &hex),
                    };
                    self.set_notice(ThemeEditorNoticeTone::Success, msg);
                }
                outcome.changed
            }
            ThemeEditorAction::ApplyPaletteOverrideHex { slot, hex } => {
                let strings = self.strings();
                let rgba = match parse_hex_srgb(&hex) {
                    Ok(v) => v,
                    Err(_) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_invalid_hex_color(hex.trim()),
                        );
                        return false;
                    }
                };
                let outcome = self.session.edit_draft(|f| {
                    f.palette_overrides
                        .insert(slot.token_name().to_owned(), rgba);
                });
                self.sync_color_hex_buffers();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                }
                self.set_notice(
                    ThemeEditorNoticeTone::Success,
                    strings.notice_palette_override_updated(slot, &format_srgb_hex(rgba)),
                );
                outcome.changed
            }
            ThemeEditorAction::ApplyPaletteOverrideHexFromInput(slot) => {
                let hex = self.palette_hex_buffers[slot.index()].clone();
                self.handle_action_at(
                    ThemeEditorAction::ApplyPaletteOverrideHex { slot, hex },
                    now_ms,
                )
            }
            ThemeEditorAction::ResetPaletteOverride(token) => {
                let token_trimmed = token.trim();
                if !self
                    .session
                    .draft()
                    .palette_overrides
                    .contains_key(token_trimmed)
                {
                    return false;
                }
                let outcome = self.session.edit_draft(|f| {
                    f.palette_overrides.remove(token_trimmed);
                });
                self.sync_color_hex_buffers();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    let strings = self.strings();
                    self.set_notice(
                        ThemeEditorNoticeTone::Info,
                        strings.notice_palette_override_reset(token_trimmed),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::ResetAllPaletteOverrides => {
                if self.session.draft().palette_overrides.is_empty() {
                    return false;
                }
                let outcome = self.session.edit_draft(|f| {
                    f.palette_overrides.clear();
                });
                self.sync_color_hex_buffers();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    let strings = self.strings();
                    self.set_notice(
                        ThemeEditorNoticeTone::Info,
                        strings.notice_palette_overrides_cleared.to_owned(),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::ExportJson => {
                let strings = self.strings();
                match self.session.export_draft_json() {
                    Ok(json) => {
                        self.json_buffer = json;
                        self.set_notice(
                            ThemeEditorNoticeTone::Success,
                            strings.notice_exported.to_owned(),
                        );
                        true
                    }
                    Err(err) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_export_failed(&err.to_string()),
                        );
                        true
                    }
                }
            }
            ThemeEditorAction::CopyShareJson => {
                let strings = self.strings();
                match self.session.export_draft_json() {
                    Ok(json) => {
                        self.json_buffer = json;
                        self.set_notice(
                            ThemeEditorNoticeTone::Success,
                            strings.notice_share_ready.to_owned(),
                        );
                        true
                    }
                    Err(err) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_share_failed(&err.to_string()),
                        );
                        true
                    }
                }
            }
            ThemeEditorAction::ImportJsonFromBuffer => {
                let buf = self.json_buffer.clone();
                self.import_json(&buf)
            }
            ThemeEditorAction::UpdateJsonBuffer(text) => {
                if self.json_buffer == text {
                    return false;
                }
                self.json_buffer = text;
                true
            }
            ThemeEditorAction::ResetToSafeDefault => {
                let outcome = self.session.reset_to_safe_default();
                self.sync_color_hex_buffers();
                self.publish_draft(outcome.dirty_flags, None);
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    strings.notice_reset_default.to_owned(),
                );
                true
            }
            ThemeEditorAction::Discard => {
                let outcome = self.session.discard();
                self.sync_color_hex_buffers();
                self.publish_draft(outcome.dirty_flags, None);
                self.close_confirm_open = false;
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    strings.notice_discarded.to_owned(),
                );
                true
            }
            ThemeEditorAction::Apply => {
                let commit = self.session.apply();
                self.publish_draft(ThemeDirtyFlags::ALL, Some(commit.committed));
                self.close_confirm_open = false;
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Success,
                    strings.notice_applied.to_owned(),
                );
                true
            }
            ThemeEditorAction::RequestClose => {
                if self.session.has_uncommitted_changes() {
                    self.close_confirm_open = true;
                    true
                } else {
                    self.close_confirm_open = false;
                    false
                }
            }
            ThemeEditorAction::ConfirmApplyAndClose => {
                let commit = self.session.apply();
                self.publish_draft(ThemeDirtyFlags::ALL, Some(commit.committed));
                self.close_confirm_open = false;
                true
            }
            ThemeEditorAction::ConfirmDiscardAndClose => {
                let outcome = self.session.discard();
                self.publish_draft(outcome.dirty_flags, None);
                self.close_confirm_open = false;
                true
            }
            ThemeEditorAction::CancelClose => {
                if !self.close_confirm_open {
                    return false;
                }
                self.close_confirm_open = false;
                true
            }
            ThemeEditorAction::MinimizeWindow | ThemeEditorAction::StartWindowDrag => false,
        }
    }

    pub fn copy_share_json_to_clipboard(
        &mut self,
        write_clipboard: impl FnOnce(&str) -> Result<(), String>,
    ) -> bool {
        self.session.commit_continuous_edit();
        let strings = self.strings();
        match self.session.export_draft_json() {
            Ok(json) => {
                self.json_buffer = json.clone();
                match write_clipboard(&json) {
                    Ok(()) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Success,
                            strings.notice_share_copied.to_owned(),
                        );
                    }
                    Err(err) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Warning,
                            strings.notice_share_clipboard_fallback(&err),
                        );
                    }
                }
                true
            }
            Err(err) => {
                self.set_notice(
                    ThemeEditorNoticeTone::Error,
                    strings.notice_share_failed(&err.to_string()),
                );
                true
            }
        }
    }

    pub fn import_json(&mut self, json: &str) -> bool {
        self.session.commit_continuous_edit();
        let strings = self.strings();
        match self.session.import_json_str(json) {
            Ok(imported) => {
                self.sync_color_hex_buffers();
                self.publish_draft(imported.edit.dirty_flags, None);
                if let Ok(pretty) = self.session.export_draft_json() {
                    self.json_buffer = pretty;
                }
                let warn_count = self.warning_count();
                if warn_count > 0 {
                    self.set_notice(
                        ThemeEditorNoticeTone::Warning,
                        strings.notice_imported_with_warnings(warn_count),
                    );
                } else {
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        strings.notice_imported.to_owned(),
                    );
                }
                true
            }
            Err(ThemeImportError::InvalidJson(msg)) => {
                self.set_notice(
                    ThemeEditorNoticeTone::Error,
                    strings.notice_import_invalid_json(&msg),
                );
                false
            }
            Err(ThemeImportError::UnsupportedSchemaVersion {
                found,
                max_supported,
            }) => {
                self.set_notice(
                    ThemeEditorNoticeTone::Error,
                    strings.notice_import_unsupported_version(found, max_supported),
                );
                false
            }
        }
    }
}
