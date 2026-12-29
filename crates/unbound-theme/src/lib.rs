pub mod cascade;
pub mod corner;
pub mod date_time_format;
pub mod dirty_flags;
pub mod editor_session;
pub mod floating_metrics;
pub mod floating_surface;
pub mod locale;
pub mod migration;
pub mod outline;
pub mod presets;
pub mod settings_model;
pub mod snapping;
pub mod store;
pub mod surface;
pub mod theme_file;
pub mod transition;
pub mod typography;
pub mod validation;
pub mod win11;
pub mod zoom;

pub use cascade::{
    MAX_FONT_SIZE_PX, MAX_RADIUS_PX, MAX_SPACING_PX, MIN_FONT_SIZE_PX, ResolvedStyleTokens,
    StyleCascade, StyleLayer, StyleTokenLayer, sanitize_font_size_token, sanitize_opacity_token,
    sanitize_radius_token, sanitize_spacing_token,
};
pub use corner::{
    CornerContext, CornerOverride, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings,
    ResolvedCorner, WindowCornerTier, concentric_inner_radii, concentric_inner_radius,
    concentric_inner_radius_from_gap,
};
pub use date_time_format::{
    CalendarDate, DateComponentOrder, DateFormatPreference, DateTimeFormatSettings,
    DateTimeFormatter, DateTimeParts, DateTimeRegionPolicy, ParsedRfc3339, ResolvedDateTimeFormat,
    SecondsOverride, SystemDateTimeFormat, TimeClockPreference, TimeSecondsPreference, WallTime,
    Weekday, am_pm_labels, global_date_time_format, global_date_time_format_fingerprint,
    is_global_date_time_format_initialized, month_long_name, month_short_name, parse_iso8601_date,
    parse_rfc3339, set_global_date_time_format, weekday_long_name, weekday_short_name,
};
pub use dirty_flags::{ResolvedThemeSnapshot, ThemeDirtyFlags, diff_resolved_theme};
pub use editor_session::{
    DEFAULT_EDITOR_HISTORY_LIMIT, DEFAULT_SLIDER_COALESCE_WINDOW_MS, ThemeCommitSnapshot,
    ThemeEditOutcome, ThemeEditorSession, ThemeImportError, ThemeImportOutcome, ThemeSafeFix,
    ThemeSafeFixAction, sanitize_theme_file_for_import,
};
pub use floating_metrics::{
    FLOATING_MAX_CTRL_HEIGHT, FLOATING_MAX_DOCK_WIDTH, FLOATING_MAX_DPI_SCALE,
    FLOATING_MAX_PANEL_WIDTH, FLOATING_MAX_SEG_HEIGHT, FLOATING_MAX_SPACING,
    FLOATING_MIN_CTRL_HEIGHT, FLOATING_MIN_DOCK_WIDTH, FLOATING_MIN_DPI_SCALE,
    FLOATING_MIN_HIT_TARGET_HEIGHT, FLOATING_MIN_PANEL_WIDTH, FLOATING_MIN_SEG_HEIGHT,
    FloatingMetrics, FloatingMetricsInput, FloatingSpacingPreset,
};
pub use floating_surface::{
    FLOATING_BLUR_MAX, FLOATING_BLUR_MIN, FLOATING_BORDER_OPACITY_MAX, FLOATING_BORDER_OPACITY_MIN,
    FLOATING_BORDER_WIDTH_MAX, FLOATING_BORDER_WIDTH_MIN, FLOATING_LUMINOSITY_OPACITY_MAX,
    FLOATING_LUMINOSITY_OPACITY_MIN, FLOATING_NOISE_OPACITY_MAX, FLOATING_NOISE_OPACITY_MIN,
    FLOATING_PANEL_ALPHA_DELTA_DEFAULT, FLOATING_PANEL_ALPHA_MAX, FLOATING_SATURATION_MAX,
    FLOATING_SATURATION_MIN, FLOATING_SURFACE_OPACITY_MAX, FLOATING_SURFACE_OPACITY_MIN,
    FloatingSurfaceRecipe, FloatingTintPreset, ResolvedFloatingSurface, TabActiveStyle,
    TabActiveTokens, apply_floating_glass_tokens,
};
pub use locale::{AUTO_LOCALE_TAG, Locale, global_locale, set_global_locale};
pub use migration::{
    DIAG_THEME_MIGRATION_STEP_APPLIED, MigrationStep, ThemeMigrationError, ThemeMigrationOutcome,
    ThemeMigrator, migrate_and_parse_theme_file, migrate_theme_json, migrate_theme_json_str,
};
pub use outline::{
    DEFAULT_FOCUS_RING_INNER_BASE_WIDTH, DEFAULT_FOCUS_RING_OUTER_BASE_WIDTH,
    DEFAULT_OUTLINE_OUTSET_GAP, DEFAULT_OUTLINE_PRIMARY_WIDTH, FOCUS_RING_SCALE_REFERENCE_WIDTH,
    LIGHT_FOCUS_OUTLINE_WIDTH_RATIO, MAX_OUTLINE_OUTSET_GAP, MAX_OUTLINE_PRIMARY_WIDTH,
    MIN_OUTLINE_OUTSET_GAP, MIN_OUTLINE_PRIMARY_WIDTH, OutlineMetrics, OutlineSettings,
};
pub use presets::{
    AccentBrand, CANONICAL_SCALE_STEPS, ProductPreset, snap_ui_scale, step_ui_scale,
};
pub use settings_model::{
    BACKGROUND_SETTINGS_SCHEMA_VERSION, BackdropPreference, BackgroundContentKind, BackgroundFit,
    BackgroundMode, BackgroundSettings, BackgroundSource, DEFAULT_BACKGROUND_BLUR_STRENGTH,
    DEFAULT_BACKGROUND_SCRIM_STRENGTH, DEFAULT_LIVE_MOTION_DENSITY, DEFAULT_LIVE_MOTION_PRESET_ID,
    DEFAULT_LOADING_FEEDBACK_DELAY_MS, DEFAULT_LOADING_FEEDBACK_MIN_VISIBLE_MS,
    DEFAULT_SLIDESHOW_INTERVAL_SECS, DEFAULT_SOLID_BACKGROUND_COLOR, DEFAULT_TAB_FIXED_WIDTH,
    DEFAULT_TAB_MAX_WIDTH, DEFAULT_TAB_MIN_WIDTH, FontSettings, LIVE_MOTION_PRESET_IDS,
    LegacyFlatBackgroundSettings, LiveMotionDimension, LiveMotionSettings, LoadingFeedbackPolicy,
    LoadingFeedbackSettings, MAX_ANIMATION_SPEED, MAX_BACKGROUND_BLUR_RADIUS, MAX_FONT_SCALE,
    MAX_LIVE_MOTION_DENSITY, MAX_LIVE_MOTION_SPEED, MAX_LOADING_FEEDBACK_MS, MAX_RECENT_PICTURES,
    MAX_TAB_FIXED_WIDTH, MIN_FONT_SCALE, MIN_LIVE_MOTION_DENSITY, MIN_LIVE_MOTION_SPEED,
    MIN_TAB_FIXED_WIDTH, MotionCategorySettings, MotionCategorySettingsMap, MotionSettings,
    PageBackgroundMode, ReducedMotionMode, TabSizingSettings, TabWidthModePreference,
    ThemePreference, WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE, background_blur_radius,
    clamp_live_motion_density, compute_readability_scrim, compute_readability_scrim_for_surface,
    live_motion_preset_supports_3d, normalize_live_motion_preset_id,
    resolve_effective_backdrop_preference, resolve_effective_backdrop_preference_layered,
    resolve_page_transparent_background,
};
pub use snapping::{edge_screen, edge_screen_snapped, jitter, snap_error, snap_screen};
pub use store::{
    DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION, DIAG_THEME_HYDRATE_FALLBACK_INVALID_JSON,
    DIAG_THEME_HYDRATE_FALLBACK_MIGRATION_ERROR, ThemeDryRunOutcome, ThemeRevision, ThemeStore,
    ThemeStoreError, ThemeStoreSnapshot, ThemeUpdateOutcome, safe_theme_file,
};
pub use surface::{
    OverlayElevationTier, ResolvedSurface, SurfaceOverride, SurfaceRecipe, SurfaceRole,
    SurfaceStyle,
};
pub use theme_file::{
    CURRENT_THEME_SCHEMA_VERSION, DIAG_THEME_FILE_INVALID_OVERRIDE,
    DIAG_THEME_FILE_SCHEMA_MISMATCH, DIAG_THEME_FILE_UNKNOWN_TOKEN, DIAG_THEME_FILE_UNKNOWN_WIDGET,
    FloatingMetricsPatch, ResolvedDensity, ResolvedSurfaces, ResolvedTheme,
    ResolvedWidgetStylePatch, ResolvedWidgetStyles, ThemeDensityPatch, ThemeDensityPreset,
    ThemeFile, ThemeFileError, ThemeIntents, ThemeMeta, ThemeOverlayPatch, ThemeResolveContext,
    ThemeSurfacePatch, ThemeSurfacesPatch, ThemeWidgetKind, ThemeWidgetStylePatch, from_json_str,
    parse_token_name, resolve_theme_file, to_json_string_pretty, validate_theme_file,
};
pub use transition::{
    DEFAULT_THEME_TRANSITION_DURATION_SECS, ThemeTransition, ThemeTransitionConfig,
    ease_out_cubic_bezier, interpolate_color_oklab,
};
pub use typography::SectionDensity;
pub use validation::{
    ADR_0127_DARK_MAX_CHROMA_U8, ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA,
    ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA, AccessibilityContext, DIAG_L0_CLAMPED,
    DIAG_L1_DARK_HIGH_SAT_MUDDY, DIAG_L1_LOW_OPACITY_LOW_BLUR, DIAG_L1_METRICS_WRAP_OVERFLOW,
    DIAG_L1_SURFACE_TEXT_CONTRAST, DIAG_L1_SURFACE_UI_CONTRAST, DIAG_L1_TAB_ACTIVE_CONTRAST,
    DIAG_L1_TEXT_CONTRAST, DIAG_L1_TRANSLUCENT_VISIBILITY, DIAG_L1_UI_CONTRAST,
    DIAG_L1_WIDGET_CONTRAST, DIAG_L1_WIDGET_HIT_TARGET, DIAG_L2_A11Y_DEGRADED, DiagnosticSeverity,
    L0_WIDGET_BORDER_WIDTH_MAX, L0_WIDGET_DIM_MAX, L1_CRITICAL_INDICATOR_SIZE_PX,
    L1_CRITICAL_WIDGET_HIT_TARGET_PX, L1_LOW_BLUR_THRESHOLD, L1_LOW_OPACITY_THRESHOLD,
    L1_MIN_DOCK_INNER_WIDTH, L1_MIN_INDICATOR_SIZE_PX, L1_MIN_PANEL_INNER_WIDTH,
    L1_MIN_WIDGET_HIT_TARGET_PX, ThemeDiagnostic, ThemeDiagnostics, ThemeValidationInput,
    ValidatedThemeResolution, WCAG_TEXT_CONTRAST_MIN, WCAG_UI_CONTRAST_MIN,
    apply_l2_accessibility_degradation, apply_l2_accessibility_degradation_surface,
    apply_l2_accessibility_degradation_surfaces, clamp_density_l0,
    clamp_floating_surface_recipe_l0, clamp_resolved_surface_l0, clamp_widget_styles_l0,
    resolve_and_validate, validate_density_l1, validate_floating_metrics, validate_only,
    validate_resolved_theme_generalized, validate_surface_l1, validate_surfaces_l1,
    validate_widget_styles_l1, wcag_contrast_ratio,
};
pub use win11::Win11AccentPalette;
pub use zoom::{MAX_APP_ZOOM, MIN_APP_ZOOM, ZoomLayers};

use serde::{Deserialize, Serialize};
use unbound_math::color::Color;

pub const MAX_TOKENS: usize = 512;

pub const LUT_BYTES: usize = MAX_TOKENS * 8;

pub const FRAMEWORK_STANDARD_START: usize = 0;

pub const FRAMEWORK_STANDARD_END: usize = 164;

pub const FRAMEWORK_RESERVED_START: usize = 165;

pub const FRAMEWORK_RESERVED_END: usize = 255;

pub const FRAMEWORK_RESERVED_COUNT: usize = FRAMEWORK_RESERVED_END - FRAMEWORK_RESERVED_START + 1;

pub const CUSTOM_TOKEN_START: usize = 256;

pub const CUSTOM_TOKEN_END: usize = 511;

pub const CUSTOM_TOKEN_COUNT: usize = CUSTOM_TOKEN_END - CUSTOM_TOKEN_START + 1;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Token(u16);

impl Token {
    #[must_use]
    pub const fn new(raw: u16) -> Self {
        Self(if (raw as usize) < MAX_TOKENS {
            raw
        } else {
            MAX_TOKENS as u16 - 1
        })
    }

    #[must_use]
    pub const fn custom(offset: u8) -> Self {
        Self(CUSTOM_TOKEN_START as u16 + offset as u16)
    }

    #[must_use]
    pub const fn is_custom(self) -> bool {
        (self.0 as usize) >= CUSTOM_TOKEN_START && (self.0 as usize) <= CUSTOM_TOKEN_END
    }

    #[must_use]
    pub const fn custom_offset(self) -> Option<u8> {
        if self.is_custom() {
            Some((self.0 as usize - CUSTOM_TOKEN_START) as u8)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }

    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    pub const NONE: Self = Self(0);
    pub const SHADOW: Self = Self(1);
    pub const SURFACE: Self = Self(2);
    pub const SURFACE_RAISED: Self = Self(3);
    pub const SURFACE_SUNKEN: Self = Self(4);
    pub const PRIMARY: Self = Self(5);
    pub const ON_PRIMARY: Self = Self(6);
    pub const ACCENT: Self = Self(7);
    pub const ON_ACCENT: Self = Self(8);
    pub const OUTLINE: Self = Self(9);
    pub const OUTLINE_STRONG: Self = Self(10);
    pub const ON_SURFACE: Self = Self(11);
    pub const ON_SURFACE_MUTED: Self = Self(12);
    pub const ERROR: Self = Self(13);
    pub const ON_ERROR: Self = Self(14);
    pub const WARNING: Self = Self(15);
    pub const SUCCESS: Self = Self(16);
    pub const SELECTION: Self = Self(17);
    pub const ON_SELECTION: Self = Self(18);
    pub const HOVER: Self = Self(19);
    pub const PRESSED: Self = Self(20);
    pub const DISABLED: Self = Self(21);
    pub const ON_DISABLED: Self = Self(22);
    pub const GRID: Self = Self(23);
    pub const CANVAS_BACKDROP: Self = Self(24);
    pub const CANVAS_NODE: Self = Self(25);
    pub const CANVAS_NODE_SELECTED: Self = Self(26);
    pub const SNAP_GUIDE: Self = Self(27);
    pub const TEXT_PRIMARY: Self = Self(28);
    pub const TEXT_SECONDARY: Self = Self(29);
    pub const TEXT_DISABLED: Self = Self(30);
    pub const SCRIM: Self = Self(31);

    pub const PRIMARY_HOVER: Self = Self(32);
    pub const PRIMARY_PRESSED: Self = Self(33);
    pub const PRIMARY_SOFT: Self = Self(34);
    pub const SECONDARY_SOFT: Self = Self(35);
    pub const SUCCESS_SOFT: Self = Self(36);
    pub const WARNING_SOFT: Self = Self(37);
    pub const ERROR_SOFT: Self = Self(38);
    pub const FOCUS_RING: Self = Self(39);
    pub const CONTROL_TRACK: Self = Self(40);
    pub const CONTROL_THUMB: Self = Self(41);
    pub const CONTROL_HOVER: Self = Self(42);
    pub const HEADER_BG: Self = Self(43);
    pub const NAV_BG: Self = Self(44);
    pub const NAV_HOVER: Self = Self(45);
    pub const NAV_SELECTED: Self = Self(46);
    pub const DIVIDER: Self = Self(47);
    pub const CODE_BG: Self = Self(48);
    pub const CODE_TEXT: Self = Self(49);
    pub const OVERLAY_BG: Self = Self(50);
    pub const HERO_START: Self = Self(51);
    pub const HERO_END: Self = Self(52);
    pub const ON_HERO: Self = Self(53);
    pub const HERO_SCRIM: Self = Self(54);
    pub const HUD_BG: Self = Self(55);
    pub const HUD_TEXT: Self = Self(56);
    pub const ACCENT_SOFT: Self = Self(57);
    pub const GRID_DOT: Self = Self(58);
    pub const NAV_TEXT: Self = Self(59);
    pub const NAV_TEXT_MUTED: Self = Self(60);
    pub const SECONDARY: Self = Self(61);
    pub const CARD_BG: Self = Self(62);
    pub const CARD_BORDER: Self = Self(63);
    pub const NAV_CONTENT_BG: Self = Self(98);
    pub const NAV_CONTENT_STROKE: Self = Self(99);
    pub const CONTROL_STROKE_SUBTLE: Self = Self(100);

    pub const CONTROL_DISABLED_BG: Self = Self(64);
    pub const CONTROL_DISABLED_BORDER: Self = Self(65);
    pub const CONTROL_DISABLED_THUMB: Self = Self(66);
    pub const INDETERMINATE_FILL: Self = Self(67);
    pub const INPUT_BG: Self = Self(68);
    pub const INPUT_BORDER_HOVER: Self = Self(69);
    pub const INPUT_BORDER_ERROR: Self = Self(70);
    pub const INPUT_BORDER_WARNING: Self = Self(71);
    pub const PREEDIT_UNDERLINE: Self = Self(72);
    pub const SUBMENU_ARROW: Self = Self(73);

    pub const ACCENT_SWATCH_0: Self = Self(74);
    pub const ACCENT_SWATCH_1: Self = Self(75);
    pub const ACCENT_SWATCH_2: Self = Self(76);
    pub const ACCENT_SWATCH_3: Self = Self(77);
    pub const ACCENT_SWATCH_4: Self = Self(78);
    pub const ACCENT_SWATCH_5: Self = Self(79);
    pub const ACCENT_SWATCH_6: Self = Self(80);
    pub const ACCENT_SWATCH_7: Self = Self(81);
    pub const ACCENT_SWATCH_8: Self = Self(82);
    pub const ACCENT_SWATCH_9: Self = Self(83);

    #[must_use]
    pub const fn accent_swatch(index: usize) -> Self {
        match index {
            0 => Self::ACCENT_SWATCH_0,
            1 => Self::ACCENT_SWATCH_1,
            2 => Self::ACCENT_SWATCH_2,
            3 => Self::ACCENT_SWATCH_3,
            4 => Self::ACCENT_SWATCH_4,
            5 => Self::ACCENT_SWATCH_5,
            6 => Self::ACCENT_SWATCH_6,
            7 => Self::ACCENT_SWATCH_7,
            8 => Self::ACCENT_SWATCH_8,
            _ => Self::ACCENT_SWATCH_9,
        }
    }

    pub const CONTROL_FILL: Self = Self(84);

    pub const CONTROL_STROKE: Self = Self(85);

    pub const CONTROL_TRACK_STROKE: Self = Self(86);

    pub const CONTROL_THUMB_ON: Self = Self(87);

    pub const SWITCH_THUMB_OFF: Self = Self(88);

    pub const CONTROL_ALT_FILL_SECONDARY: Self = Self(89);
    pub const CONTROL_ALT_FILL_DISABLED: Self = Self(90);
    pub const CONTROL_STRONG_STROKE_DISABLED: Self = Self(91);
    pub const SLIDER_TRACK_DISABLED: Self = Self(92);
    pub const SLIDER_FILL_DISABLED: Self = Self(93);
    pub const SLIDER_THUMB_DISABLED: Self = Self(94);

    pub const CONTROL_STROKE_SECONDARY: Self = Self(95);

    pub const CONTROL_STROKE_STRONG: Self = Self(96);

    pub const SLIDER_THUMB_DISK: Self = Self(97);

    pub const WORKSPACE_SURFACE: Self = Self(101);
    pub const STATUS_BAR_SURFACE: Self = Self(102);
    pub const PILL_INPUT_FILL: Self = Self(103);
    pub const ITEM_SELECTED_BG: Self = Self(104);
    pub const ITEM_SELECTED_BORDER: Self = Self(105);

    pub const WORKSPACE_NESTED_BG_1: Self = Self(106);
    pub const WORKSPACE_NESTED_BG_2: Self = Self(107);
    pub const WORKSPACE_NESTED_BG_3: Self = Self(108);
    pub const WORKSPACE_NESTED_BORDER_1: Self = Self(109);
    pub const WORKSPACE_NESTED_BORDER_2: Self = Self(110);
    pub const WORKSPACE_NESTED_BORDER_3: Self = Self(111);
    pub const WORKSPACE_PANE_FOCUS_BORDER: Self = Self(112);
    pub const ACRYLIC_TINT_TRANSIENT: Self = Self(113);
    pub const ACRYLIC_FALLBACK: Self = Self(114);
    pub const FLYOUT_STROKE: Self = Self(115);
    pub const CAPTION_CLOSE_HOVER: Self = Self(116);
    pub const CAPTION_CLOSE_PRESSED: Self = Self(117);
    pub const ON_CAPTION_CLOSE: Self = Self(118);
    pub const INFO: Self = Self(119);
    pub const INFO_SOFT: Self = Self(120);
    pub const EXPANDER_CONTENT_BG: Self = Self(121);
    pub const CHROME_SURFACE: Self = Self(122);
    pub const CARD_BORDER_HOVER: Self = Self(123);
    pub const CARD_BORDER_HOVER_TOP: Self = Self(124);
    pub const CARD_BORDER_HOVER_BOTTOM: Self = Self(125);

    pub const ANSI_BLACK: Self = Self(128);
    pub const ANSI_RED: Self = Self(129);
    pub const ANSI_GREEN: Self = Self(130);
    pub const ANSI_YELLOW: Self = Self(131);
    pub const ANSI_BLUE: Self = Self(132);
    pub const ANSI_MAGENTA: Self = Self(133);
    pub const ANSI_CYAN: Self = Self(134);
    pub const ANSI_WHITE: Self = Self(135);
    pub const ANSI_BRIGHT_BLACK: Self = Self(136);
    pub const ANSI_BRIGHT_RED: Self = Self(137);
    pub const ANSI_BRIGHT_GREEN: Self = Self(138);
    pub const ANSI_BRIGHT_YELLOW: Self = Self(139);
    pub const ANSI_BRIGHT_BLUE: Self = Self(140);
    pub const ANSI_BRIGHT_MAGENTA: Self = Self(141);
    pub const ANSI_BRIGHT_CYAN: Self = Self(142);
    pub const ANSI_BRIGHT_WHITE: Self = Self(143);

    pub const ICON_PRIMARY: Self = Self(144);
    pub const ICON_SECONDARY: Self = Self(145);
    pub const ICON_ACCENT: Self = Self(146);
    pub const ICON_ACCENT_SOFT: Self = Self(147);
    pub const FOCUS_RING_INNER: Self = Self(148);
    pub const SETTINGS_CARD_DIVIDER: Self = Self(149);
    pub const CARD_BG_HOVER: Self = Self(150);
    pub const CARD_BG_PRESSED: Self = Self(151);
    pub const SCROLLBAR_THUMB: Self = Self(152);
    pub const CONTROL_PRESSED: Self = Self(153);
    pub const SKELETON_BASE: Self = Self(154);
    pub const SKELETON_SHIMMER: Self = Self(155);
    pub const SURFACE_TOP_HIGHLIGHT: Self = Self(156);

    pub const DAG_LANE_0: Self = Self(157);
    pub const DAG_LANE_1: Self = Self(158);
    pub const DAG_LANE_2: Self = Self(159);
    pub const DAG_LANE_3: Self = Self(160);
    pub const DAG_LANE_4: Self = Self(161);
    pub const DAG_LANE_5: Self = Self(162);
    pub const DAG_LANE_6: Self = Self(163);
    pub const DAG_LANE_7: Self = Self(164);

    pub const FLOATING_GLASS_TINT: Self = Self(165);
    pub const FLOATING_GLASS_PANEL_TINT: Self = Self(166);
    pub const FLOATING_GLASS_BORDER: Self = Self(167);
    pub const FLOATING_GLASS_SUBTLE_DIVIDER: Self = Self(168);
    pub const TAB_ACTIVE_FILL_ADAPTIVE: Self = Self(169);
    pub const TAB_ACTIVE_TEXT_ADAPTIVE: Self = Self(170);
    pub const TAB_ACTIVE_FILL_ACCENT_SOFT: Self = Self(171);
    pub const TAB_ACTIVE_BORDER_ACCENT_SOFT: Self = Self(172);

    #[must_use]
    pub const fn dag_lane(index: usize) -> Self {
        match index % 8 {
            0 => Self::DAG_LANE_0,
            1 => Self::DAG_LANE_1,
            2 => Self::DAG_LANE_2,
            3 => Self::DAG_LANE_3,
            4 => Self::DAG_LANE_4,
            5 => Self::DAG_LANE_5,
            6 => Self::DAG_LANE_6,
            _ => Self::DAG_LANE_7,
        }
    }

    #[must_use]
    pub const fn ansi16(idx: u8) -> Self {
        Self(Self::ANSI_BLACK.0 + (idx & 0x0F) as u16)
    }

    #[must_use]
    pub const fn workspace_nested_bg(depth: usize) -> Self {
        match depth {
            0 => Self::WORKSPACE_SURFACE,
            1 => Self::WORKSPACE_NESTED_BG_1,
            2 => Self::WORKSPACE_NESTED_BG_2,
            _ => Self::WORKSPACE_NESTED_BG_3,
        }
    }

    #[must_use]
    pub const fn workspace_nested_border(depth: usize) -> Self {
        match depth {
            0 => Self::DIVIDER,
            1 => Self::WORKSPACE_NESTED_BORDER_1,
            2 => Self::WORKSPACE_NESTED_BORDER_2,
            _ => Self::WORKSPACE_NESTED_BORDER_3,
        }
    }

    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Self::NONE => Some("NONE"),
            Self::SHADOW => Some("SHADOW"),
            Self::SURFACE => Some("SURFACE"),
            Self::SURFACE_RAISED => Some("SURFACE_RAISED"),
            Self::SURFACE_SUNKEN => Some("SURFACE_SUNKEN"),
            Self::PRIMARY => Some("PRIMARY"),
            Self::ON_PRIMARY => Some("ON_PRIMARY"),
            Self::ACCENT => Some("ACCENT"),
            Self::ON_ACCENT => Some("ON_ACCENT"),
            Self::OUTLINE => Some("OUTLINE"),
            Self::OUTLINE_STRONG => Some("OUTLINE_STRONG"),
            Self::ON_SURFACE => Some("ON_SURFACE"),
            Self::ON_SURFACE_MUTED => Some("ON_SURFACE_MUTED"),
            Self::ERROR => Some("ERROR"),
            Self::ON_ERROR => Some("ON_ERROR"),
            Self::WARNING => Some("WARNING"),
            Self::SUCCESS => Some("SUCCESS"),
            Self::SELECTION => Some("SELECTION"),
            Self::ON_SELECTION => Some("ON_SELECTION"),
            Self::HOVER => Some("HOVER"),
            Self::PRESSED => Some("PRESSED"),
            Self::DISABLED => Some("DISABLED"),
            Self::ON_DISABLED => Some("ON_DISABLED"),
            Self::GRID => Some("GRID"),
            Self::CANVAS_BACKDROP => Some("CANVAS_BACKDROP"),
            Self::CANVAS_NODE => Some("CANVAS_NODE"),
            Self::CANVAS_NODE_SELECTED => Some("CANVAS_NODE_SELECTED"),
            Self::SNAP_GUIDE => Some("SNAP_GUIDE"),
            Self::TEXT_PRIMARY => Some("TEXT_PRIMARY"),
            Self::TEXT_SECONDARY => Some("TEXT_SECONDARY"),
            Self::TEXT_DISABLED => Some("TEXT_DISABLED"),
            Self::SCRIM => Some("SCRIM"),
            Self::PRIMARY_HOVER => Some("PRIMARY_HOVER"),
            Self::PRIMARY_PRESSED => Some("PRIMARY_PRESSED"),
            Self::PRIMARY_SOFT => Some("PRIMARY_SOFT"),
            Self::SECONDARY_SOFT => Some("SECONDARY_SOFT"),
            Self::SUCCESS_SOFT => Some("SUCCESS_SOFT"),
            Self::WARNING_SOFT => Some("WARNING_SOFT"),
            Self::ERROR_SOFT => Some("ERROR_SOFT"),
            Self::FOCUS_RING => Some("FOCUS_RING"),
            Self::CONTROL_TRACK => Some("CONTROL_TRACK"),
            Self::CONTROL_THUMB => Some("CONTROL_THUMB"),
            Self::CONTROL_HOVER => Some("CONTROL_HOVER"),
            Self::HEADER_BG => Some("HEADER_BG"),
            Self::NAV_BG => Some("NAV_BG"),
            Self::NAV_HOVER => Some("NAV_HOVER"),
            Self::NAV_SELECTED => Some("NAV_SELECTED"),
            Self::DIVIDER => Some("DIVIDER"),
            Self::CODE_BG => Some("CODE_BG"),
            Self::CODE_TEXT => Some("CODE_TEXT"),
            Self::OVERLAY_BG => Some("OVERLAY_BG"),
            Self::HERO_START => Some("HERO_START"),
            Self::HERO_END => Some("HERO_END"),
            Self::ON_HERO => Some("ON_HERO"),
            Self::HERO_SCRIM => Some("HERO_SCRIM"),
            Self::HUD_BG => Some("HUD_BG"),
            Self::HUD_TEXT => Some("HUD_TEXT"),
            Self::ACCENT_SOFT => Some("ACCENT_SOFT"),
            Self::GRID_DOT => Some("GRID_DOT"),
            Self::NAV_TEXT => Some("NAV_TEXT"),
            Self::NAV_TEXT_MUTED => Some("NAV_TEXT_MUTED"),
            Self::SECONDARY => Some("SECONDARY"),
            Self::CARD_BG => Some("CARD_BG"),
            Self::CARD_BORDER => Some("CARD_BORDER"),
            Self::CONTROL_DISABLED_BG => Some("CONTROL_DISABLED_BG"),
            Self::CONTROL_DISABLED_BORDER => Some("CONTROL_DISABLED_BORDER"),
            Self::CONTROL_DISABLED_THUMB => Some("CONTROL_DISABLED_THUMB"),
            Self::INDETERMINATE_FILL => Some("INDETERMINATE_FILL"),
            Self::INPUT_BG => Some("INPUT_BG"),
            Self::INPUT_BORDER_HOVER => Some("INPUT_BORDER_HOVER"),
            Self::INPUT_BORDER_ERROR => Some("INPUT_BORDER_ERROR"),
            Self::INPUT_BORDER_WARNING => Some("INPUT_BORDER_WARNING"),
            Self::PREEDIT_UNDERLINE => Some("PREEDIT_UNDERLINE"),
            Self::SUBMENU_ARROW => Some("SUBMENU_ARROW"),
            Self::ACCENT_SWATCH_0 => Some("ACCENT_SWATCH_0"),
            Self::ACCENT_SWATCH_1 => Some("ACCENT_SWATCH_1"),
            Self::ACCENT_SWATCH_2 => Some("ACCENT_SWATCH_2"),
            Self::ACCENT_SWATCH_3 => Some("ACCENT_SWATCH_3"),
            Self::ACCENT_SWATCH_4 => Some("ACCENT_SWATCH_4"),
            Self::ACCENT_SWATCH_5 => Some("ACCENT_SWATCH_5"),
            Self::ACCENT_SWATCH_6 => Some("ACCENT_SWATCH_6"),
            Self::ACCENT_SWATCH_7 => Some("ACCENT_SWATCH_7"),
            Self::ACCENT_SWATCH_8 => Some("ACCENT_SWATCH_8"),
            Self::ACCENT_SWATCH_9 => Some("ACCENT_SWATCH_9"),
            Self::CONTROL_FILL => Some("CONTROL_FILL"),
            Self::CONTROL_STROKE => Some("CONTROL_STROKE"),
            Self::CONTROL_TRACK_STROKE => Some("CONTROL_TRACK_STROKE"),
            Self::CONTROL_THUMB_ON => Some("CONTROL_THUMB_ON"),
            Self::SWITCH_THUMB_OFF => Some("SWITCH_THUMB_OFF"),
            Self::CONTROL_ALT_FILL_SECONDARY => Some("CONTROL_ALT_FILL_SECONDARY"),
            Self::CONTROL_ALT_FILL_DISABLED => Some("CONTROL_ALT_FILL_DISABLED"),
            Self::CONTROL_STRONG_STROKE_DISABLED => Some("CONTROL_STRONG_STROKE_DISABLED"),
            Self::SLIDER_TRACK_DISABLED => Some("SLIDER_TRACK_DISABLED"),
            Self::SLIDER_FILL_DISABLED => Some("SLIDER_FILL_DISABLED"),
            Self::SLIDER_THUMB_DISABLED => Some("SLIDER_THUMB_DISABLED"),
            Self::CONTROL_STROKE_SECONDARY => Some("CONTROL_STROKE_SECONDARY"),
            Self::CONTROL_STROKE_STRONG => Some("CONTROL_STROKE_STRONG"),
            Self::SLIDER_THUMB_DISK => Some("SLIDER_THUMB_DISK"),
            Self::NAV_CONTENT_BG => Some("NAV_CONTENT_BG"),
            Self::NAV_CONTENT_STROKE => Some("NAV_CONTENT_STROKE"),
            Self::CONTROL_STROKE_SUBTLE => Some("CONTROL_STROKE_SUBTLE"),
            Self::WORKSPACE_SURFACE => Some("WORKSPACE_SURFACE"),
            Self::STATUS_BAR_SURFACE => Some("STATUS_BAR_SURFACE"),
            Self::PILL_INPUT_FILL => Some("PILL_INPUT_FILL"),
            Self::ITEM_SELECTED_BG => Some("ITEM_SELECTED_BG"),
            Self::ITEM_SELECTED_BORDER => Some("ITEM_SELECTED_BORDER"),
            Self::WORKSPACE_NESTED_BG_1 => Some("WORKSPACE_NESTED_BG_1"),
            Self::WORKSPACE_NESTED_BG_2 => Some("WORKSPACE_NESTED_BG_2"),
            Self::WORKSPACE_NESTED_BG_3 => Some("WORKSPACE_NESTED_BG_3"),
            Self::WORKSPACE_NESTED_BORDER_1 => Some("WORKSPACE_NESTED_BORDER_1"),
            Self::WORKSPACE_NESTED_BORDER_2 => Some("WORKSPACE_NESTED_BORDER_2"),
            Self::WORKSPACE_NESTED_BORDER_3 => Some("WORKSPACE_NESTED_BORDER_3"),
            Self::WORKSPACE_PANE_FOCUS_BORDER => Some("WORKSPACE_PANE_FOCUS_BORDER"),
            Self::ACRYLIC_TINT_TRANSIENT => Some("ACRYLIC_TINT_TRANSIENT"),
            Self::ACRYLIC_FALLBACK => Some("ACRYLIC_FALLBACK"),
            Self::FLYOUT_STROKE => Some("FLYOUT_STROKE"),
            Self::CAPTION_CLOSE_HOVER => Some("CAPTION_CLOSE_HOVER"),
            Self::CAPTION_CLOSE_PRESSED => Some("CAPTION_CLOSE_PRESSED"),
            Self::ON_CAPTION_CLOSE => Some("ON_CAPTION_CLOSE"),
            Self::INFO => Some("INFO"),
            Self::INFO_SOFT => Some("INFO_SOFT"),
            Self::EXPANDER_CONTENT_BG => Some("EXPANDER_CONTENT_BG"),
            Self::CHROME_SURFACE => Some("CHROME_SURFACE"),
            Self::CARD_BORDER_HOVER => Some("CARD_BORDER_HOVER"),
            Self::CARD_BORDER_HOVER_TOP => Some("CARD_BORDER_HOVER_TOP"),
            Self::CARD_BORDER_HOVER_BOTTOM => Some("CARD_BORDER_HOVER_BOTTOM"),
            Self::ANSI_BLACK => Some("ANSI_BLACK"),
            Self::ANSI_RED => Some("ANSI_RED"),
            Self::ANSI_GREEN => Some("ANSI_GREEN"),
            Self::ANSI_YELLOW => Some("ANSI_YELLOW"),
            Self::ANSI_BLUE => Some("ANSI_BLUE"),
            Self::ANSI_MAGENTA => Some("ANSI_MAGENTA"),
            Self::ANSI_CYAN => Some("ANSI_CYAN"),
            Self::ANSI_WHITE => Some("ANSI_WHITE"),
            Self::ANSI_BRIGHT_BLACK => Some("ANSI_BRIGHT_BLACK"),
            Self::ANSI_BRIGHT_RED => Some("ANSI_BRIGHT_RED"),
            Self::ANSI_BRIGHT_GREEN => Some("ANSI_BRIGHT_GREEN"),
            Self::ANSI_BRIGHT_YELLOW => Some("ANSI_BRIGHT_YELLOW"),
            Self::ANSI_BRIGHT_BLUE => Some("ANSI_BRIGHT_BLUE"),
            Self::ANSI_BRIGHT_MAGENTA => Some("ANSI_BRIGHT_MAGENTA"),
            Self::ANSI_BRIGHT_CYAN => Some("ANSI_BRIGHT_CYAN"),
            Self::ANSI_BRIGHT_WHITE => Some("ANSI_BRIGHT_WHITE"),
            Self::ICON_PRIMARY => Some("ICON_PRIMARY"),
            Self::ICON_SECONDARY => Some("ICON_SECONDARY"),
            Self::ICON_ACCENT => Some("ICON_ACCENT"),
            Self::ICON_ACCENT_SOFT => Some("ICON_ACCENT_SOFT"),
            Self::SCROLLBAR_THUMB => Some("SCROLLBAR_THUMB"),
            Self::FOCUS_RING_INNER => Some("FOCUS_RING_INNER"),
            Self::SETTINGS_CARD_DIVIDER => Some("SETTINGS_CARD_DIVIDER"),
            Self::CARD_BG_HOVER => Some("CARD_BG_HOVER"),
            Self::CARD_BG_PRESSED => Some("CARD_BG_PRESSED"),
            Self::CONTROL_PRESSED => Some("CONTROL_PRESSED"),
            Self::SKELETON_BASE => Some("SKELETON_BASE"),
            Self::SKELETON_SHIMMER => Some("SKELETON_SHIMMER"),
            Self::SURFACE_TOP_HIGHLIGHT => Some("SURFACE_TOP_HIGHLIGHT"),
            Self::DAG_LANE_0 => Some("DAG_LANE_0"),
            Self::DAG_LANE_1 => Some("DAG_LANE_1"),
            Self::DAG_LANE_2 => Some("DAG_LANE_2"),
            Self::DAG_LANE_3 => Some("DAG_LANE_3"),
            Self::DAG_LANE_4 => Some("DAG_LANE_4"),
            Self::DAG_LANE_5 => Some("DAG_LANE_5"),
            Self::DAG_LANE_6 => Some("DAG_LANE_6"),
            Self::DAG_LANE_7 => Some("DAG_LANE_7"),
            Self::FLOATING_GLASS_TINT => Some("FLOATING_GLASS_TINT"),
            Self::FLOATING_GLASS_PANEL_TINT => Some("FLOATING_GLASS_PANEL_TINT"),
            Self::FLOATING_GLASS_BORDER => Some("FLOATING_GLASS_BORDER"),
            Self::FLOATING_GLASS_SUBTLE_DIVIDER => Some("FLOATING_GLASS_SUBTLE_DIVIDER"),
            Self::TAB_ACTIVE_FILL_ADAPTIVE => Some("TAB_ACTIVE_FILL_ADAPTIVE"),
            Self::TAB_ACTIVE_TEXT_ADAPTIVE => Some("TAB_ACTIVE_TEXT_ADAPTIVE"),
            Self::TAB_ACTIVE_FILL_ACCENT_SOFT => Some("TAB_ACTIVE_FILL_ACCENT_SOFT"),
            Self::TAB_ACTIVE_BORDER_ACCENT_SOFT => Some("TAB_ACTIVE_BORDER_ACCENT_SOFT"),
            _ => None,
        }
    }
}

pub const TOKENS: [Token; 162] = [
    Token::SURFACE,
    Token::SURFACE_RAISED,
    Token::SURFACE_SUNKEN,
    Token::ON_SURFACE,
    Token::ON_SURFACE_MUTED,
    Token::PRIMARY,
    Token::ON_PRIMARY,
    Token::ACCENT,
    Token::ON_ACCENT,
    Token::OUTLINE,
    Token::OUTLINE_STRONG,
    Token::SHADOW,
    Token::ERROR,
    Token::ON_ERROR,
    Token::WARNING,
    Token::SUCCESS,
    Token::SELECTION,
    Token::ON_SELECTION,
    Token::HOVER,
    Token::PRESSED,
    Token::DISABLED,
    Token::ON_DISABLED,
    Token::GRID,
    Token::CANVAS_BACKDROP,
    Token::CANVAS_NODE,
    Token::CANVAS_NODE_SELECTED,
    Token::SNAP_GUIDE,
    Token::TEXT_PRIMARY,
    Token::TEXT_SECONDARY,
    Token::TEXT_DISABLED,
    Token::SCRIM,
    Token::PRIMARY_HOVER,
    Token::PRIMARY_PRESSED,
    Token::PRIMARY_SOFT,
    Token::SECONDARY_SOFT,
    Token::SUCCESS_SOFT,
    Token::WARNING_SOFT,
    Token::ERROR_SOFT,
    Token::FOCUS_RING,
    Token::CONTROL_TRACK,
    Token::CONTROL_THUMB,
    Token::CONTROL_HOVER,
    Token::HEADER_BG,
    Token::NAV_BG,
    Token::NAV_HOVER,
    Token::NAV_SELECTED,
    Token::DIVIDER,
    Token::CODE_BG,
    Token::CODE_TEXT,
    Token::OVERLAY_BG,
    Token::HERO_START,
    Token::HERO_END,
    Token::ON_HERO,
    Token::HERO_SCRIM,
    Token::HUD_BG,
    Token::HUD_TEXT,
    Token::ACCENT_SOFT,
    Token::GRID_DOT,
    Token::NAV_TEXT,
    Token::NAV_TEXT_MUTED,
    Token::SECONDARY,
    Token::CARD_BG,
    Token::CARD_BORDER,
    Token::NAV_CONTENT_BG,
    Token::NAV_CONTENT_STROKE,
    Token::CONTROL_STROKE_SUBTLE,
    Token::CONTROL_DISABLED_BG,
    Token::CONTROL_DISABLED_BORDER,
    Token::CONTROL_DISABLED_THUMB,
    Token::INDETERMINATE_FILL,
    Token::INPUT_BG,
    Token::INPUT_BORDER_HOVER,
    Token::INPUT_BORDER_ERROR,
    Token::INPUT_BORDER_WARNING,
    Token::PREEDIT_UNDERLINE,
    Token::SUBMENU_ARROW,
    Token::ACCENT_SWATCH_0,
    Token::ACCENT_SWATCH_1,
    Token::ACCENT_SWATCH_2,
    Token::ACCENT_SWATCH_3,
    Token::ACCENT_SWATCH_4,
    Token::ACCENT_SWATCH_5,
    Token::ACCENT_SWATCH_6,
    Token::ACCENT_SWATCH_7,
    Token::ACCENT_SWATCH_8,
    Token::ACCENT_SWATCH_9,
    Token::CONTROL_FILL,
    Token::CONTROL_STROKE,
    Token::CONTROL_TRACK_STROKE,
    Token::CONTROL_THUMB_ON,
    Token::SWITCH_THUMB_OFF,
    Token::CONTROL_ALT_FILL_SECONDARY,
    Token::CONTROL_ALT_FILL_DISABLED,
    Token::CONTROL_STRONG_STROKE_DISABLED,
    Token::SLIDER_TRACK_DISABLED,
    Token::SLIDER_FILL_DISABLED,
    Token::SLIDER_THUMB_DISABLED,
    Token::CONTROL_STROKE_SECONDARY,
    Token::CONTROL_STROKE_STRONG,
    Token::SLIDER_THUMB_DISK,
    Token::WORKSPACE_SURFACE,
    Token::STATUS_BAR_SURFACE,
    Token::PILL_INPUT_FILL,
    Token::ITEM_SELECTED_BG,
    Token::ITEM_SELECTED_BORDER,
    Token::WORKSPACE_NESTED_BG_1,
    Token::WORKSPACE_NESTED_BG_2,
    Token::WORKSPACE_NESTED_BG_3,
    Token::WORKSPACE_NESTED_BORDER_1,
    Token::WORKSPACE_NESTED_BORDER_2,
    Token::WORKSPACE_NESTED_BORDER_3,
    Token::WORKSPACE_PANE_FOCUS_BORDER,
    Token::ACRYLIC_TINT_TRANSIENT,
    Token::ACRYLIC_FALLBACK,
    Token::FLYOUT_STROKE,
    Token::CAPTION_CLOSE_HOVER,
    Token::CAPTION_CLOSE_PRESSED,
    Token::ON_CAPTION_CLOSE,
    Token::INFO,
    Token::INFO_SOFT,
    Token::EXPANDER_CONTENT_BG,
    Token::CHROME_SURFACE,
    Token::CARD_BORDER_HOVER,
    Token::CARD_BORDER_HOVER_TOP,
    Token::CARD_BORDER_HOVER_BOTTOM,
    Token::ANSI_BLACK,
    Token::ANSI_RED,
    Token::ANSI_GREEN,
    Token::ANSI_YELLOW,
    Token::ANSI_BLUE,
    Token::ANSI_MAGENTA,
    Token::ANSI_CYAN,
    Token::ANSI_WHITE,
    Token::ANSI_BRIGHT_BLACK,
    Token::ANSI_BRIGHT_RED,
    Token::ANSI_BRIGHT_GREEN,
    Token::ANSI_BRIGHT_YELLOW,
    Token::ANSI_BRIGHT_BLUE,
    Token::ANSI_BRIGHT_MAGENTA,
    Token::ANSI_BRIGHT_CYAN,
    Token::ANSI_BRIGHT_WHITE,
    Token::ICON_PRIMARY,
    Token::ICON_SECONDARY,
    Token::ICON_ACCENT,
    Token::ICON_ACCENT_SOFT,
    Token::FOCUS_RING_INNER,
    Token::SETTINGS_CARD_DIVIDER,
    Token::CARD_BG_HOVER,
    Token::CARD_BG_PRESSED,
    Token::SCROLLBAR_THUMB,
    Token::CONTROL_PRESSED,
    Token::SKELETON_BASE,
    Token::SKELETON_SHIMMER,
    Token::SURFACE_TOP_HIGHLIGHT,
    Token::DAG_LANE_0,
    Token::DAG_LANE_1,
    Token::DAG_LANE_2,
    Token::DAG_LANE_3,
    Token::DAG_LANE_4,
    Token::DAG_LANE_5,
    Token::DAG_LANE_6,
    Token::DAG_LANE_7,
];

pub const FLOATING_GLASS_TOKENS: [Token; 8] = [
    Token::FLOATING_GLASS_TINT,
    Token::FLOATING_GLASS_PANEL_TINT,
    Token::FLOATING_GLASS_BORDER,
    Token::FLOATING_GLASS_SUBTLE_DIVIDER,
    Token::TAB_ACTIVE_FILL_ADAPTIVE,
    Token::TAB_ACTIVE_TEXT_ADAPTIVE,
    Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
    Token::TAB_ACTIVE_BORDER_ACCENT_SOFT,
];

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeKind {
    Light,
    Dark,
    HighContrast,
}

impl ThemeKind {
    pub const ALL: [ThemeKind; 3] = [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            ThemeKind::Light => "light",
            ThemeKind::Dark => "dark",
            ThemeKind::HighContrast => "high-contrast",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    kind: ThemeKind,
    entries: Vec<Color>,
}

#[must_use]
pub fn sanitize_token_color(color: Color) -> Color {
    #[inline]
    fn clean_rgb(v: f32) -> f32 {
        if v.is_finite() {
            let clamped = v.clamp(0.0, 65504.0);
            if clamped == 0.0 { 0.0 } else { clamped }
        } else {
            0.0
        }
    }
    #[inline]
    fn clean_alpha(v: f32) -> f32 {
        if v.is_finite() {
            let clamped = v.clamp(0.0, 1.0);
            if clamped == 0.0 { 0.0 } else { clamped }
        } else {
            0.0
        }
    }
    Color::new(
        clean_rgb(color.r),
        clean_rgb(color.g),
        clean_rgb(color.b),
        clean_alpha(color.a),
    )
}

impl Palette {
    #[must_use]
    pub fn new(kind: ThemeKind, colors: &[(Token, Color)]) -> Self {
        let mut entries = vec![Color::TRANSPARENT; MAX_TOKENS];
        for (token, color) in colors {
            if *token == Token::NONE {
                entries[Token::NONE.index()] = Color::TRANSPARENT;
            } else {
                entries[token.index()] = sanitize_token_color(*color);
            }
        }
        Self { kind, entries }
    }

    #[must_use]
    pub const fn kind(&self) -> ThemeKind {
        self.kind
    }

    #[must_use]
    pub fn color(&self, token: Token) -> Color {
        self.entries[token.index()]
    }

    pub fn set_color(&mut self, token: Token, color: Color) {
        if token == Token::NONE {
            self.entries[Token::NONE.index()] = Color::TRANSPARENT;
        } else {
            self.entries[token.index()] = sanitize_token_color(color);
        }
    }

    pub fn set_custom_color(&mut self, offset: u8, color: Color) {
        self.entries[Token::custom(offset).index()] = sanitize_token_color(color);
    }

    #[must_use]
    pub fn custom_color(&self, offset: u8) -> Color {
        self.entries[Token::custom(offset).index()]
    }

    #[must_use]
    pub fn with_color(mut self, token: Token, color: Color) -> Self {
        self.set_color(token, color);
        self
    }

    #[must_use]
    pub fn with_custom_color(mut self, offset: u8, color: Color) -> Self {
        self.set_custom_color(offset, color);
        self
    }

    #[must_use]
    pub fn entries(&self) -> &[Color] {
        &self.entries
    }

    #[must_use]
    pub fn with_transparent_mica_calibration(&self, transparent_backdrop: bool) -> Self {
        let mut calibrated = self.clone();
        if transparent_backdrop && matches!(calibrated.kind, ThemeKind::Light | ThemeKind::Dark) {
            crate::win11::apply_transparent_mica_srgb_calibration(
                calibrated.kind,
                &mut calibrated.entries,
            );
        }
        calibrated
    }

    #[must_use]
    pub fn from_srgb8(kind: ThemeKind, colors: &[(Token, [u8; 4])]) -> Self {
        let mut entries = vec![Color::TRANSPARENT; MAX_TOKENS];
        for (token, rgba) in colors {
            if *token == Token::NONE {
                entries[Token::NONE.index()] = Color::TRANSPARENT;
            } else {
                entries[token.index()] = Color::from_srgb8(rgba[0], rgba[1], rgba[2], rgba[3]);
            }
        }
        Self { kind, entries }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomPaletteSet {
    pub light: Palette,
    pub dark: Palette,
    pub high_contrast: Option<Palette>,
}

impl CustomPaletteSet {
    #[must_use]
    pub fn new(light: Palette, dark: Palette) -> Self {
        Self {
            light,
            dark,
            high_contrast: None,
        }
    }

    #[must_use]
    pub fn with_high_contrast(mut self, high_contrast: Palette) -> Self {
        self.high_contrast = Some(high_contrast);
        self
    }

    #[must_use]
    pub fn resolve_theme_set(&self, fallback_high_contrast: &Palette) -> ThemeSet {
        ThemeSet::from_palettes(
            self.light.clone(),
            self.dark.clone(),
            self.high_contrast
                .clone()
                .unwrap_or_else(|| fallback_high_contrast.clone()),
        )
    }

    #[must_use]
    pub fn resolve_palette<'a>(
        &'a self,
        kind: ThemeKind,
        fallback_high_contrast: &'a Palette,
    ) -> &'a Palette {
        match kind {
            ThemeKind::Light => &self.light,
            ThemeKind::Dark => &self.dark,
            ThemeKind::HighContrast => self
                .high_contrast
                .as_ref()
                .unwrap_or(fallback_high_contrast),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThemeSet {
    light: Palette,
    dark: Palette,
    high_contrast: Palette,
}

impl ThemeSet {
    #[must_use]
    pub fn from_palettes(light: Palette, dark: Palette, high_contrast: Palette) -> Self {
        Self {
            light,
            dark,
            high_contrast,
        }
    }

    #[must_use]
    pub fn standard() -> Self {
        Self::standard_ref().clone()
    }

    pub(crate) fn standard_ref() -> &'static Self {
        static STANDARD: std::sync::OnceLock<ThemeSet> = std::sync::OnceLock::new();
        STANDARD.get_or_init(Self::build_standard)
    }

    fn build_standard() -> Self {
        let mut light = Palette::new(
            ThemeKind::Light,
            &[
                (Token::SURFACE, Color::from_srgb8(255, 255, 255, 255)),
                (Token::SURFACE_RAISED, Color::from_srgb8(248, 249, 251, 255)),
                (Token::SURFACE_SUNKEN, Color::from_srgb8(238, 240, 244, 255)),
                (Token::ON_SURFACE, Color::from_srgb8(20, 22, 26, 255)),
                (
                    Token::ON_SURFACE_MUTED,
                    Color::from_srgb8(96, 101, 110, 255),
                ),
                (Token::PRIMARY, Color::from_srgb8(38, 110, 255, 255)),
                (Token::ON_PRIMARY, Color::from_srgb8(255, 255, 255, 255)),
                (Token::ACCENT, Color::from_srgb8(255, 106, 61, 255)),
                (Token::ON_ACCENT, Color::from_srgb8(255, 255, 255, 255)),
                (Token::OUTLINE, Color::from_srgb8(206, 210, 218, 255)),
                (Token::OUTLINE_STRONG, Color::from_srgb8(140, 146, 158, 255)),
                (Token::SHADOW, Color::from_srgb8(0, 0, 0, 64)),
                (Token::ERROR, Color::from_srgb8(206, 47, 47, 255)),
                (Token::ON_ERROR, Color::from_srgb8(255, 255, 255, 255)),
                (Token::WARNING, Color::from_srgb8(214, 137, 16, 255)),
                (Token::SUCCESS, Color::from_srgb8(35, 148, 78, 255)),
                (Token::SELECTION, Color::from_srgb8(38, 110, 255, 64)),
                (Token::ON_SELECTION, Color::from_srgb8(12, 16, 24, 255)),
                (Token::HOVER, Color::from_srgb8(20, 22, 26, 16)),
                (Token::PRESSED, Color::from_srgb8(20, 22, 26, 32)),
                (Token::DISABLED, Color::from_srgb8(20, 22, 26, 24)),
                (Token::ON_DISABLED, Color::from_srgb8(96, 101, 110, 96)),
                (Token::GRID, Color::from_srgb8(206, 210, 218, 128)),
                (
                    Token::CANVAS_BACKDROP,
                    Color::from_srgb8(246, 247, 250, 255),
                ),
                (Token::CANVAS_NODE, Color::from_srgb8(255, 255, 255, 255)),
                (
                    Token::CANVAS_NODE_SELECTED,
                    Color::from_srgb8(38, 110, 255, 255),
                ),
                (Token::SNAP_GUIDE, Color::from_srgb8(255, 45, 85, 255)),
                (Token::TEXT_PRIMARY, Color::from_srgb8(20, 22, 26, 255)),
                (Token::TEXT_SECONDARY, Color::from_srgb8(96, 101, 110, 255)),
                (Token::TEXT_DISABLED, Color::from_srgb8(120, 125, 133, 128)),
                (Token::SCRIM, Color::from_srgb8(0, 0, 0, 96)),
                (Token::PRIMARY_HOVER, Color::from_srgb8(58, 126, 255, 255)),
                (Token::PRIMARY_PRESSED, Color::from_srgb8(22, 88, 224, 255)),
                (Token::PRIMARY_SOFT, Color::from_srgb8(232, 238, 254, 255)),
                (Token::SECONDARY_SOFT, Color::from_srgb8(240, 234, 254, 255)),
                (Token::SUCCESS_SOFT, Color::from_srgb8(228, 246, 236, 255)),
                (Token::WARNING_SOFT, Color::from_srgb8(252, 242, 223, 255)),
                (Token::ERROR_SOFT, Color::from_srgb8(253, 233, 234, 255)),
                (Token::FOCUS_RING, Color::from_srgb8(0, 0, 0, 0xE4)),
                (
                    Token::FOCUS_RING_INNER,
                    Color::from_srgb8(255, 255, 255, 0xB3),
                ),
                (Token::CONTROL_TRACK, Color::from_srgb8(228, 231, 239, 255)),
                (Token::CONTROL_THUMB, Color::from_srgb8(255, 255, 255, 255)),
                (Token::CONTROL_HOVER, Color::from_srgb8(236, 239, 246, 255)),
                (
                    Token::CONTROL_PRESSED,
                    Color::from_srgb8(226, 230, 238, 255),
                ),
                (Token::HEADER_BG, Color::from_srgb8(255, 255, 255, 0)),
                (Token::NAV_BG, Color::from_srgb8(247, 248, 251, 255)),
                (Token::NAV_HOVER, Color::from_srgb8(236, 238, 244, 255)),
                (Token::NAV_SELECTED, Color::from_srgb8(228, 235, 253, 255)),
                (Token::DIVIDER, Color::from_srgb8(234, 236, 242, 255)),
                (
                    Token::SETTINGS_CARD_DIVIDER,
                    Color::from_srgb8(229, 229, 229, 255),
                ),
                (Token::CODE_BG, Color::from_srgb8(28, 32, 41, 255)),
                (Token::CODE_TEXT, Color::from_srgb8(215, 220, 234, 255)),
                (Token::OVERLAY_BG, Color::from_srgb8(255, 255, 255, 255)),
                (Token::HERO_START, Color::from_srgb8(59, 110, 246, 255)),
                (Token::HERO_END, Color::from_srgb8(138, 92, 246, 255)),
                (Token::ON_HERO, Color::from_srgb8(255, 255, 255, 255)),
                (Token::HERO_SCRIM, Color::from_srgb8(15, 18, 28, 200)),
                (Token::HUD_BG, Color::from_srgb8(255, 255, 255, 246)),
                (Token::HUD_TEXT, Color::from_srgb8(28, 30, 38, 255)),
                (Token::ACCENT_SOFT, Color::from_srgb8(255, 240, 232, 255)),
                (Token::GRID_DOT, Color::from_srgb8(216, 220, 232, 255)),
                (Token::NAV_TEXT, Color::from_srgb8(42, 47, 58, 255)),
                (Token::NAV_TEXT_MUTED, Color::from_srgb8(122, 128, 144, 255)),
                (Token::SECONDARY, Color::from_srgb8(124, 106, 240, 255)),
                (Token::CARD_BG, Color::from_srgb8(255, 255, 255, 255)),
                (Token::CARD_BG_HOVER, Color::from_srgb8(246, 247, 250, 255)),
                (
                    Token::CARD_BG_PRESSED,
                    Color::from_srgb8(238, 240, 246, 255),
                ),
                (Token::CARD_BORDER, Color::from_srgb8(228, 230, 238, 255)),
                (Token::NAV_CONTENT_BG, Color::from_srgb8(250, 250, 250, 255)),
                (
                    Token::NAV_CONTENT_STROKE,
                    Color::from_srgb8(229, 229, 229, 255),
                ),
                (Token::CONTROL_STROKE_SUBTLE, Color::from_srgb8(0, 0, 0, 15)),
                (
                    Token::WORKSPACE_SURFACE,
                    Color::from_srgb8(255, 255, 255, 255),
                ),
                (
                    Token::STATUS_BAR_SURFACE,
                    Color::from_srgb8(243, 243, 243, 255),
                ),
                (
                    Token::PILL_INPUT_FILL,
                    Color::from_srgb8(245, 246, 249, 230),
                ),
                (Token::ITEM_SELECTED_BG, Color::from_srgb8(0, 0, 0, 18)),
                (
                    Token::ITEM_SELECTED_BORDER,
                    Color::from_srgb8(140, 140, 140, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BG_1,
                    Color::from_srgb8(247, 248, 250, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BG_2,
                    Color::from_srgb8(239, 241, 245, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BG_3,
                    Color::from_srgb8(231, 234, 240, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BORDER_1,
                    Color::from_srgb8(216, 220, 228, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BORDER_2,
                    Color::from_srgb8(194, 200, 212, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BORDER_3,
                    Color::from_srgb8(170, 178, 194, 255),
                ),
                (
                    Token::WORKSPACE_PANE_FOCUS_BORDER,
                    Color::from_srgb8(38, 110, 255, 160),
                ),
                (
                    Token::ACRYLIC_TINT_TRANSIENT,
                    Color::from_srgb8(252, 252, 252, 255),
                ),
                (
                    Token::ACRYLIC_FALLBACK,
                    Color::from_srgb8(249, 249, 249, 255),
                ),
                (Token::FLYOUT_STROKE, Color::from_srgb8(0, 0, 0, 15)),
                (
                    Token::SURFACE_TOP_HIGHLIGHT,
                    Color::from_srgb8(255, 255, 255, 178),
                ),
                (
                    Token::CAPTION_CLOSE_HOVER,
                    Color::from_srgb8(196, 43, 28, 255),
                ),
                (
                    Token::CAPTION_CLOSE_PRESSED,
                    Color::from_srgb8(178, 42, 26, 255),
                ),
                (
                    Token::ON_CAPTION_CLOSE,
                    Color::from_srgb8(255, 255, 255, 255),
                ),
                (Token::INFO, Color::from_srgb8(0, 95, 184, 255)),
                (Token::INFO_SOFT, Color::from_srgb8(232, 240, 254, 255)),
                (
                    Token::EXPANDER_CONTENT_BG,
                    Color::from_srgb8(248, 249, 251, 255),
                ),
                (Token::CHROME_SURFACE, Color::from_srgb8(255, 255, 255, 179)),
                (
                    Token::CARD_BORDER_HOVER,
                    Color::from_srgb8(228, 230, 238, 255),
                ),
                (
                    Token::CARD_BORDER_HOVER_TOP,
                    Color::from_srgb8(228, 230, 238, 255),
                ),
                (
                    Token::CARD_BORDER_HOVER_BOTTOM,
                    Color::from_srgb8(196, 200, 212, 255),
                ),
                (
                    Token::CONTROL_DISABLED_BG,
                    Color::from_srgb8(241, 242, 246, 255),
                ),
                (
                    Token::CONTROL_DISABLED_BORDER,
                    Color::from_srgb8(213, 216, 224, 255),
                ),
                (
                    Token::CONTROL_DISABLED_THUMB,
                    Color::from_srgb8(196, 200, 210, 255),
                ),
                (
                    Token::INDETERMINATE_FILL,
                    Color::from_srgb8(38, 110, 255, 255),
                ),
                (Token::INPUT_BG, Color::WHITE),
                (Token::CONTROL_FILL, Color::WHITE),
                (Token::CONTROL_STROKE, Color::from_srgb8(212, 216, 226, 255)),
                (
                    Token::CONTROL_STROKE_SECONDARY,
                    Color::from_srgb8(192, 196, 208, 255),
                ),
                (
                    Token::CONTROL_STROKE_STRONG,
                    Color::from_srgb8(134, 138, 150, 255),
                ),
                (
                    Token::CONTROL_TRACK_STROKE,
                    Color::from_srgb8(138, 138, 138, 255),
                ),
                (
                    Token::SCROLLBAR_THUMB,
                    Color::from_srgb8(134, 134, 134, 255),
                ),
                (Token::CONTROL_THUMB_ON, Color::WHITE),
                (Token::SWITCH_THUMB_OFF, Color::from_srgb8(0, 0, 0, 158)),
                (
                    Token::CONTROL_ALT_FILL_SECONDARY,
                    Color::from_srgb8(237, 237, 237, 255),
                ),
                (
                    Token::CONTROL_ALT_FILL_DISABLED,
                    Color::from_srgb8(240, 240, 240, 255),
                ),
                (
                    Token::CONTROL_STRONG_STROKE_DISABLED,
                    Color::from_srgb8(161, 161, 161, 255),
                ),
                (
                    Token::SLIDER_TRACK_DISABLED,
                    Color::from_srgb8(166, 166, 166, 255),
                ),
                (
                    Token::SLIDER_FILL_DISABLED,
                    Color::from_srgb8(130, 130, 130, 255),
                ),
                (
                    Token::SLIDER_THUMB_DISABLED,
                    Color::from_srgb8(200, 200, 200, 255),
                ),
                (Token::SLIDER_THUMB_DISK, Color::WHITE),
                (
                    Token::INPUT_BORDER_HOVER,
                    Color::from_srgb8(154, 163, 181, 255),
                ),
                (
                    Token::INPUT_BORDER_ERROR,
                    Color::from_srgb8(229, 72, 77, 255),
                ),
                (
                    Token::INPUT_BORDER_WARNING,
                    Color::from_srgb8(217, 119, 6, 255),
                ),
                (
                    Token::PREEDIT_UNDERLINE,
                    Color::from_srgb8(38, 110, 255, 255),
                ),
                (Token::SUBMENU_ARROW, Color::from_srgb8(107, 114, 128, 255)),
                (Token::ANSI_BLACK, Color::from_srgb8(31, 31, 31, 255)),
                (Token::ANSI_RED, Color::from_srgb8(197, 15, 31, 255)),
                (Token::ANSI_GREEN, Color::from_srgb8(19, 161, 14, 255)),
                (Token::ANSI_YELLOW, Color::from_srgb8(154, 103, 0, 255)),
                (Token::ANSI_BLUE, Color::from_srgb8(0, 55, 218, 255)),
                (Token::ANSI_MAGENTA, Color::from_srgb8(136, 23, 152, 255)),
                (Token::ANSI_CYAN, Color::from_srgb8(10, 123, 131, 255)),
                (Token::ANSI_WHITE, Color::from_srgb8(89, 89, 89, 255)),
                (
                    Token::ANSI_BRIGHT_BLACK,
                    Color::from_srgb8(110, 110, 110, 255),
                ),
                (Token::ANSI_BRIGHT_RED, Color::from_srgb8(209, 52, 56, 255)),
                (
                    Token::ANSI_BRIGHT_GREEN,
                    Color::from_srgb8(14, 122, 13, 255),
                ),
                (
                    Token::ANSI_BRIGHT_YELLOW,
                    Color::from_srgb8(138, 87, 0, 255),
                ),
                (Token::ANSI_BRIGHT_BLUE, Color::from_srgb8(0, 95, 184, 255)),
                (
                    Token::ANSI_BRIGHT_MAGENTA,
                    Color::from_srgb8(154, 46, 166, 255),
                ),
                (Token::ANSI_BRIGHT_CYAN, Color::from_srgb8(0, 110, 117, 255)),
                (Token::ANSI_BRIGHT_WHITE, Color::from_srgb8(17, 17, 17, 255)),
                (Token::ICON_PRIMARY, Color::from_srgb8(31, 35, 42, 255)),
                (Token::ICON_SECONDARY, Color::from_srgb8(102, 108, 120, 255)),
                (Token::ICON_ACCENT, Color::from_srgb8(38, 110, 255, 255)),
                (Token::ICON_ACCENT_SOFT, Color::from_srgb8(38, 110, 255, 56)),
                (Token::SKELETON_BASE, Color::from_srgb8(230, 230, 230, 255)),
                (
                    Token::SKELETON_SHIMMER,
                    Color::from_srgb8(245, 245, 245, 255),
                ),
                (Token::DAG_LANE_0, Color::from_srgb8(0, 103, 192, 255)),
                (Token::DAG_LANE_1, Color::from_srgb8(0, 122, 118, 255)),
                (Token::DAG_LANE_2, Color::from_srgb8(176, 92, 0, 255)),
                (Token::DAG_LANE_3, Color::from_srgb8(128, 68, 178, 255)),
                (Token::DAG_LANE_4, Color::from_srgb8(22, 126, 62, 255)),
                (Token::DAG_LANE_5, Color::from_srgb8(186, 45, 98, 255)),
                (Token::DAG_LANE_6, Color::from_srgb8(68, 84, 186, 255)),
                (Token::DAG_LANE_7, Color::from_srgb8(194, 65, 36, 255)),
            ],
        );

        let mut dark = Palette::new(
            ThemeKind::Dark,
            &[
                (Token::SURFACE, Color::from_srgb8(18, 18, 22, 255)),
                (Token::SURFACE_RAISED, Color::from_srgb8(28, 29, 35, 255)),
                (Token::SURFACE_SUNKEN, Color::from_srgb8(13, 14, 18, 255)),
                (Token::ON_SURFACE, Color::from_srgb8(238, 240, 246, 255)),
                (
                    Token::ON_SURFACE_MUTED,
                    Color::from_srgb8(152, 158, 172, 255),
                ),
                (Token::PRIMARY, Color::from_srgb8(59, 130, 246, 255)),
                (Token::ON_PRIMARY, Color::from_srgb8(255, 255, 255, 255)),
                (Token::ACCENT, Color::from_srgb8(255, 148, 104, 255)),
                (Token::ON_ACCENT, Color::from_srgb8(34, 14, 4, 255)),
                (Token::OUTLINE, Color::from_srgb8(46, 49, 58, 255)),
                (Token::OUTLINE_STRONG, Color::from_srgb8(82, 88, 102, 255)),
                (Token::SHADOW, Color::from_srgb8(0, 0, 0, 175)),
                (Token::ERROR, Color::from_srgb8(248, 113, 113, 255)),
                (Token::ON_ERROR, Color::from_srgb8(40, 8, 8, 255)),
                (Token::WARNING, Color::from_srgb8(251, 191, 36, 255)),
                (Token::SUCCESS, Color::from_srgb8(74, 222, 128, 255)),
                (Token::SELECTION, Color::from_srgb8(59, 130, 246, 64)),
                (Token::ON_SELECTION, Color::from_srgb8(240, 245, 255, 255)),
                (Token::HOVER, Color::from_srgb8(238, 240, 246, 18)),
                (Token::PRESSED, Color::from_srgb8(238, 240, 246, 36)),
                (Token::DISABLED, Color::from_srgb8(238, 240, 246, 28)),
                (Token::ON_DISABLED, Color::from_srgb8(152, 158, 172, 96)),
                (Token::GRID, Color::from_srgb8(46, 49, 58, 160)),
                (Token::CANVAS_BACKDROP, Color::from_srgb8(12, 13, 16, 255)),
                (Token::CANVAS_NODE, Color::from_srgb8(30, 32, 39, 255)),
                (
                    Token::CANVAS_NODE_SELECTED,
                    Color::from_srgb8(59, 130, 246, 255),
                ),
                (Token::SNAP_GUIDE, Color::from_srgb8(255, 92, 122, 255)),
                (Token::TEXT_PRIMARY, Color::from_srgb8(238, 240, 246, 255)),
                (Token::TEXT_SECONDARY, Color::from_srgb8(152, 158, 172, 255)),
                (Token::TEXT_DISABLED, Color::from_srgb8(112, 118, 130, 128)),
                (Token::SCRIM, Color::from_srgb8(0, 0, 0, 185)),
                (Token::PRIMARY_HOVER, Color::from_srgb8(96, 165, 250, 255)),
                (Token::PRIMARY_PRESSED, Color::from_srgb8(37, 99, 235, 255)),
                (Token::PRIMARY_SOFT, Color::from_srgb8(30, 48, 86, 255)),
                (Token::SECONDARY_SOFT, Color::from_srgb8(46, 37, 66, 255)),
                (Token::SUCCESS_SOFT, Color::from_srgb8(22, 56, 38, 255)),
                (Token::WARNING_SOFT, Color::from_srgb8(62, 46, 20, 255)),
                (Token::ERROR_SOFT, Color::from_srgb8(66, 28, 32, 255)),
                (Token::FOCUS_RING, Color::from_srgb8(255, 255, 255, 255)),
                (Token::FOCUS_RING_INNER, Color::from_srgb8(0, 0, 0, 0xB3)),
                (Token::CONTROL_TRACK, Color::from_srgb8(42, 45, 54, 255)),
                (Token::CONTROL_THUMB, Color::from_srgb8(238, 240, 246, 255)),
                (Token::CONTROL_HOVER, Color::from_srgb8(38, 41, 50, 255)),
                (Token::CONTROL_PRESSED, Color::from_srgb8(24, 26, 32, 255)),
                (Token::HEADER_BG, Color::from_srgb8(18, 18, 22, 0)),
                (Token::NAV_BG, Color::from_srgb8(22, 22, 27, 255)),
                (Token::NAV_HOVER, Color::from_srgb8(34, 36, 44, 255)),
                (Token::NAV_SELECTED, Color::from_srgb8(34, 52, 84, 255)),
                (Token::DIVIDER, Color::from_srgb8(36, 38, 46, 255)),
                (
                    Token::SETTINGS_CARD_DIVIDER,
                    Color::from_srgb8(29, 29, 29, 255),
                ),
                (Token::CODE_BG, Color::from_srgb8(13, 14, 18, 255)),
                (Token::CODE_TEXT, Color::from_srgb8(212, 218, 232, 255)),
                (Token::OVERLAY_BG, Color::from_srgb8(26, 27, 33, 255)),
                (Token::HERO_START, Color::from_srgb8(59, 130, 246, 255)),
                (Token::HERO_END, Color::from_srgb8(139, 92, 246, 255)),
                (Token::ON_HERO, Color::from_srgb8(255, 255, 255, 255)),
                (Token::HERO_SCRIM, Color::from_srgb8(8, 10, 16, 200)),
                (Token::HUD_BG, Color::from_srgb8(12, 13, 17, 235)),
                (Token::HUD_TEXT, Color::from_srgb8(228, 233, 243, 255)),
                (Token::ACCENT_SOFT, Color::from_srgb8(58, 42, 34, 255)),
                (Token::GRID_DOT, Color::from_srgb8(46, 49, 58, 255)),
                (Token::NAV_TEXT, Color::from_srgb8(234, 237, 245, 255)),
                (Token::NAV_TEXT_MUTED, Color::from_srgb8(142, 148, 164, 255)),
                (Token::SECONDARY, Color::from_srgb8(160, 130, 255, 255)),
                (Token::CARD_BG, Color::from_srgb8(26, 27, 33, 255)),
                (Token::CARD_BG_HOVER, Color::from_srgb8(34, 36, 44, 255)),
                (Token::CARD_BG_PRESSED, Color::from_srgb8(22, 23, 28, 255)),
                (Token::CARD_BORDER, Color::from_srgb8(44, 47, 56, 255)),
                (Token::NAV_CONTENT_BG, Color::from_srgb8(30, 31, 37, 255)),
                (
                    Token::NAV_CONTENT_STROKE,
                    Color::from_srgb8(29, 29, 29, 255),
                ),
                (
                    Token::CONTROL_STROKE_SUBTLE,
                    Color::from_srgb8(255, 255, 255, 18),
                ),
                (Token::WORKSPACE_SURFACE, Color::from_srgb8(25, 25, 25, 255)),
                (
                    Token::STATUS_BAR_SURFACE,
                    Color::from_srgb8(28, 28, 28, 255),
                ),
                (Token::PILL_INPUT_FILL, Color::from_srgb8(44, 43, 51, 230)),
                (
                    Token::ITEM_SELECTED_BG,
                    Color::from_srgb8(255, 255, 255, 28),
                ),
                (
                    Token::ITEM_SELECTED_BORDER,
                    Color::from_srgb8(200, 200, 200, 160),
                ),
                (
                    Token::WORKSPACE_NESTED_BG_1,
                    Color::from_srgb8(31, 32, 36, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BG_2,
                    Color::from_srgb8(38, 40, 46, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BG_3,
                    Color::from_srgb8(46, 48, 56, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BORDER_1,
                    Color::from_srgb8(54, 57, 66, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BORDER_2,
                    Color::from_srgb8(70, 74, 86, 255),
                ),
                (
                    Token::WORKSPACE_NESTED_BORDER_3,
                    Color::from_srgb8(88, 94, 110, 255),
                ),
                (
                    Token::WORKSPACE_PANE_FOCUS_BORDER,
                    Color::from_srgb8(96, 165, 250, 170),
                ),
                (
                    Token::ACRYLIC_TINT_TRANSIENT,
                    Color::from_srgb8(44, 44, 44, 255),
                ),
                (Token::ACRYLIC_FALLBACK, Color::from_srgb8(44, 44, 44, 255)),
                (Token::FLYOUT_STROKE, Color::from_srgb8(255, 255, 255, 24)),
                (
                    Token::SURFACE_TOP_HIGHLIGHT,
                    Color::from_srgb8(255, 255, 255, crate::win11::veil(20)),
                ),
                (
                    Token::CAPTION_CLOSE_HOVER,
                    Color::from_srgb8(196, 43, 28, 255),
                ),
                (
                    Token::CAPTION_CLOSE_PRESSED,
                    Color::from_srgb8(178, 42, 26, 255),
                ),
                (
                    Token::ON_CAPTION_CLOSE,
                    Color::from_srgb8(255, 255, 255, 255),
                ),
                (Token::INFO, Color::from_srgb8(96, 205, 255, 255)),
                (Token::INFO_SOFT, Color::from_srgb8(30, 48, 86, 255)),
                (
                    Token::EXPANDER_CONTENT_BG,
                    Color::from_srgb8(22, 23, 29, 255),
                ),
                (
                    Token::CHROME_SURFACE,
                    Color::from_srgb8(255, 255, 255, crate::win11::veil(20)),
                ),
                (Token::CARD_BORDER_HOVER, Color::from_srgb8(58, 62, 74, 255)),
                (
                    Token::CARD_BORDER_HOVER_TOP,
                    Color::from_srgb8(68, 72, 86, 255),
                ),
                (
                    Token::CARD_BORDER_HOVER_BOTTOM,
                    Color::from_srgb8(58, 62, 74, 255),
                ),
                (
                    Token::CONTROL_DISABLED_BG,
                    Color::from_srgb8(34, 36, 43, 255),
                ),
                (
                    Token::CONTROL_DISABLED_BORDER,
                    Color::from_srgb8(58, 61, 70, 255),
                ),
                (
                    Token::CONTROL_DISABLED_THUMB,
                    Color::from_srgb8(90, 94, 105, 255),
                ),
                (
                    Token::INDETERMINATE_FILL,
                    Color::from_srgb8(59, 130, 246, 255),
                ),
                (Token::INPUT_BG, Color::from_srgb8(20, 21, 26, 255)),
                (Token::CONTROL_FILL, Color::from_srgb8(20, 21, 26, 255)),
                (Token::CONTROL_STROKE, Color::from_srgb8(46, 49, 58, 255)),
                (
                    Token::CONTROL_STROKE_SECONDARY,
                    Color::from_srgb8(28, 30, 38, 255),
                ),
                (
                    Token::CONTROL_STROKE_STRONG,
                    Color::from_srgb8(20, 22, 28, 255),
                ),
                (
                    Token::CONTROL_TRACK_STROKE,
                    Color::from_srgb8(138, 138, 138, 255),
                ),
                (
                    Token::SCROLLBAR_THUMB,
                    Color::from_srgb8(255, 255, 255, 139),
                ),
                (Token::CONTROL_THUMB_ON, Color::BLACK),
                (
                    Token::SWITCH_THUMB_OFF,
                    Color::from_srgb8(255, 255, 255, 197),
                ),
                (
                    Token::CONTROL_ALT_FILL_SECONDARY,
                    Color::from_srgb8(29, 29, 29, 255),
                ),
                (
                    Token::CONTROL_ALT_FILL_DISABLED,
                    Color::from_srgb8(36, 36, 36, 255),
                ),
                (
                    Token::CONTROL_STRONG_STROKE_DISABLED,
                    Color::from_srgb8(115, 115, 115, 255),
                ),
                (
                    Token::SLIDER_TRACK_DISABLED,
                    Color::from_srgb8(87, 87, 87, 255),
                ),
                (
                    Token::SLIDER_FILL_DISABLED,
                    Color::from_srgb8(113, 113, 113, 255),
                ),
                (
                    Token::SLIDER_THUMB_DISABLED,
                    Color::from_srgb8(98, 98, 98, 255),
                ),
                (Token::SLIDER_THUMB_DISK, Color::from_srgb8(69, 69, 69, 255)),
                (
                    Token::INPUT_BORDER_HOVER,
                    Color::from_srgb8(96, 104, 122, 255),
                ),
                (
                    Token::INPUT_BORDER_ERROR,
                    Color::from_srgb8(248, 113, 113, 255),
                ),
                (
                    Token::INPUT_BORDER_WARNING,
                    Color::from_srgb8(251, 191, 36, 255),
                ),
                (
                    Token::PREEDIT_UNDERLINE,
                    Color::from_srgb8(59, 130, 246, 255),
                ),
                (Token::SUBMENU_ARROW, Color::from_srgb8(152, 158, 172, 255)),
                (Token::ANSI_BLACK, Color::from_srgb8(118, 118, 118, 255)),
                (Token::ANSI_RED, Color::from_srgb8(231, 72, 86, 255)),
                (Token::ANSI_GREEN, Color::from_srgb8(22, 198, 12, 255)),
                (Token::ANSI_YELLOW, Color::from_srgb8(249, 241, 165, 255)),
                (Token::ANSI_BLUE, Color::from_srgb8(59, 120, 255, 255)),
                (Token::ANSI_MAGENTA, Color::from_srgb8(180, 0, 158, 255)),
                (Token::ANSI_CYAN, Color::from_srgb8(97, 214, 214, 255)),
                (Token::ANSI_WHITE, Color::from_srgb8(204, 204, 204, 255)),
                (
                    Token::ANSI_BRIGHT_BLACK,
                    Color::from_srgb8(140, 140, 140, 255),
                ),
                (
                    Token::ANSI_BRIGHT_RED,
                    Color::from_srgb8(255, 107, 122, 255),
                ),
                (
                    Token::ANSI_BRIGHT_GREEN,
                    Color::from_srgb8(78, 201, 78, 255),
                ),
                (
                    Token::ANSI_BRIGHT_YELLOW,
                    Color::from_srgb8(252, 225, 0, 255),
                ),
                (
                    Token::ANSI_BRIGHT_BLUE,
                    Color::from_srgb8(96, 205, 255, 255),
                ),
                (
                    Token::ANSI_BRIGHT_MAGENTA,
                    Color::from_srgb8(216, 132, 232, 255),
                ),
                (
                    Token::ANSI_BRIGHT_CYAN,
                    Color::from_srgb8(122, 232, 232, 255),
                ),
                (
                    Token::ANSI_BRIGHT_WHITE,
                    Color::from_srgb8(242, 242, 242, 255),
                ),
                (Token::ICON_PRIMARY, Color::from_srgb8(238, 240, 246, 255)),
                (Token::ICON_SECONDARY, Color::from_srgb8(152, 158, 172, 255)),
                (Token::ICON_ACCENT, Color::from_srgb8(147, 197, 253, 255)),
                (Token::ICON_ACCENT_SOFT, Color::from_srgb8(96, 165, 250, 72)),
                (Token::SKELETON_BASE, Color::from_srgb8(46, 46, 46, 255)),
                (Token::SKELETON_SHIMMER, Color::from_srgb8(62, 62, 62, 255)),
                (Token::DAG_LANE_0, Color::from_srgb8(102, 178, 255, 255)),
                (Token::DAG_LANE_1, Color::from_srgb8(78, 206, 196, 255)),
                (Token::DAG_LANE_2, Color::from_srgb8(240, 172, 84, 255)),
                (Token::DAG_LANE_3, Color::from_srgb8(192, 146, 242, 255)),
                (Token::DAG_LANE_4, Color::from_srgb8(104, 206, 136, 255)),
                (Token::DAG_LANE_5, Color::from_srgb8(242, 128, 168, 255)),
                (Token::DAG_LANE_6, Color::from_srgb8(144, 164, 248, 255)),
                (Token::DAG_LANE_7, Color::from_srgb8(244, 142, 110, 255)),
            ],
        );

        let mut high_contrast_entries: Vec<(Token, Color)> = vec![
            (Token::SURFACE, Color::BLACK),
            (Token::SURFACE_RAISED, Color::BLACK),
            (Token::SURFACE_SUNKEN, Color::BLACK),
            (Token::ON_SURFACE, Color::WHITE),
            (Token::ON_SURFACE_MUTED, Color::WHITE),
            (Token::PRIMARY, Color::from_srgb8(255, 230, 0, 255)),
            (Token::ON_PRIMARY, Color::BLACK),
            (Token::ACCENT, Color::from_srgb8(0, 230, 255, 255)),
            (Token::ON_ACCENT, Color::BLACK),
            (Token::OUTLINE, Color::WHITE),
            (Token::OUTLINE_STRONG, Color::WHITE),
            (Token::SHADOW, Color::BLACK),
            (Token::ERROR, Color::from_srgb8(255, 80, 80, 255)),
            (Token::ON_ERROR, Color::BLACK),
            (Token::WARNING, Color::from_srgb8(255, 200, 0, 255)),
            (Token::SUCCESS, Color::from_srgb8(0, 255, 128, 255)),
            (Token::SELECTION, Color::from_srgb8(255, 230, 0, 255)),
            (Token::ON_SELECTION, Color::BLACK),
            (Token::HOVER, Color::from_srgb8(255, 255, 255, 48)),
            (Token::PRESSED, Color::from_srgb8(255, 255, 255, 96)),
            (Token::DISABLED, Color::from_srgb8(255, 255, 255, 64)),
            (Token::ON_DISABLED, Color::from_srgb8(255, 255, 255, 128)),
            (Token::GRID, Color::WHITE),
            (Token::CANVAS_BACKDROP, Color::BLACK),
            (Token::CANVAS_NODE, Color::from_srgb8(16, 16, 16, 255)),
            (
                Token::CANVAS_NODE_SELECTED,
                Color::from_srgb8(255, 230, 0, 255),
            ),
            (Token::SNAP_GUIDE, Color::from_srgb8(255, 0, 128, 255)),
            (Token::TEXT_PRIMARY, Color::WHITE),
            (Token::TEXT_SECONDARY, Color::WHITE),
            (Token::TEXT_DISABLED, Color::from_srgb8(255, 255, 255, 160)),
            (Token::SCRIM, Color::BLACK),
            (Token::PRIMARY_HOVER, Color::from_srgb8(255, 245, 120, 255)),
            (Token::PRIMARY_PRESSED, Color::from_srgb8(200, 190, 0, 255)),
            (Token::PRIMARY_SOFT, Color::from_srgb8(60, 58, 0, 255)),
            (Token::SECONDARY_SOFT, Color::from_srgb8(0, 58, 66, 255)),
            (Token::SUCCESS_SOFT, Color::from_srgb8(0, 60, 32, 255)),
            (Token::WARNING_SOFT, Color::from_srgb8(60, 48, 0, 255)),
            (Token::ERROR_SOFT, Color::from_srgb8(66, 16, 16, 255)),
            (Token::FOCUS_RING, Color::from_srgb8(255, 230, 0, 255)),
            (Token::FOCUS_RING_INNER, Color::BLACK),
            (Token::CONTROL_TRACK, Color::from_srgb8(48, 48, 48, 255)),
            (Token::CONTROL_THUMB, Color::WHITE),
            (Token::CONTROL_HOVER, Color::from_srgb8(64, 64, 64, 255)),
            (Token::CONTROL_PRESSED, Color::from_srgb8(48, 48, 48, 255)),
            (Token::HEADER_BG, Color::BLACK),
            (Token::NAV_BG, Color::BLACK),
            (Token::NAV_HOVER, Color::from_srgb8(40, 40, 40, 255)),
            (Token::NAV_SELECTED, Color::from_srgb8(255, 230, 0, 255)),
            (Token::DIVIDER, Color::WHITE),
            (Token::SETTINGS_CARD_DIVIDER, Color::WHITE),
            (Token::CODE_BG, Color::BLACK),
            (Token::CODE_TEXT, Color::WHITE),
            (Token::OVERLAY_BG, Color::BLACK),
            (Token::HERO_START, Color::from_srgb8(0, 120, 255, 255)),
            (Token::HERO_END, Color::from_srgb8(120, 0, 255, 255)),
            (Token::ON_HERO, Color::BLACK),
            (Token::HERO_SCRIM, Color::BLACK),
            (Token::HUD_BG, Color::BLACK),
            (Token::HUD_TEXT, Color::WHITE),
            (Token::ACCENT_SOFT, Color::from_srgb8(60, 32, 16, 255)),
            (Token::GRID_DOT, Color::from_srgb8(64, 64, 64, 255)),
            (Token::NAV_TEXT, Color::WHITE),
            (Token::NAV_TEXT_MUTED, Color::from_srgb8(200, 200, 200, 255)),
            (Token::SECONDARY, Color::from_srgb8(200, 180, 255, 255)),
            (Token::CARD_BG, Color::BLACK),
            (Token::CARD_BG_HOVER, Color::from_srgb8(36, 36, 36, 255)),
            (Token::CARD_BG_PRESSED, Color::from_srgb8(56, 56, 56, 255)),
            (Token::CARD_BORDER, Color::WHITE),
            (Token::NAV_CONTENT_BG, Color::BLACK),
            (Token::NAV_CONTENT_STROKE, Color::WHITE),
            (Token::CONTROL_STROKE_SUBTLE, Color::WHITE),
            (Token::WORKSPACE_SURFACE, Color::BLACK),
            (Token::STATUS_BAR_SURFACE, Color::BLACK),
            (Token::PILL_INPUT_FILL, Color::BLACK),
            (Token::ITEM_SELECTED_BG, Color::from_srgb8(255, 230, 0, 255)),
            (Token::ITEM_SELECTED_BORDER, Color::WHITE),
            (
                Token::WORKSPACE_NESTED_BG_1,
                Color::from_srgb8(12, 12, 12, 255),
            ),
            (
                Token::WORKSPACE_NESTED_BG_2,
                Color::from_srgb8(24, 24, 24, 255),
            ),
            (
                Token::WORKSPACE_NESTED_BG_3,
                Color::from_srgb8(36, 36, 36, 255),
            ),
            (Token::WORKSPACE_NESTED_BORDER_1, Color::WHITE),
            (
                Token::WORKSPACE_NESTED_BORDER_2,
                Color::from_srgb8(0, 230, 255, 255),
            ),
            (
                Token::WORKSPACE_NESTED_BORDER_3,
                Color::from_srgb8(255, 230, 0, 255),
            ),
            (
                Token::WORKSPACE_PANE_FOCUS_BORDER,
                Color::from_srgb8(255, 230, 0, 255),
            ),
            (Token::ACRYLIC_TINT_TRANSIENT, Color::BLACK),
            (Token::ACRYLIC_FALLBACK, Color::BLACK),
            (Token::FLYOUT_STROKE, Color::WHITE),
            (Token::SURFACE_TOP_HIGHLIGHT, Color::TRANSPARENT),
            (
                Token::CAPTION_CLOSE_HOVER,
                Color::from_srgb8(196, 43, 28, 255),
            ),
            (
                Token::CAPTION_CLOSE_PRESSED,
                Color::from_srgb8(160, 28, 18, 255),
            ),
            (Token::ON_CAPTION_CLOSE, Color::WHITE),
            (Token::INFO, Color::from_srgb8(0, 230, 255, 255)),
            (Token::INFO_SOFT, Color::from_srgb8(0, 48, 60, 255)),
            (Token::EXPANDER_CONTENT_BG, Color::BLACK),
            (Token::CHROME_SURFACE, Color::BLACK),
            (Token::CARD_BORDER_HOVER, Color::WHITE),
            (Token::CARD_BORDER_HOVER_TOP, Color::WHITE),
            (Token::CARD_BORDER_HOVER_BOTTOM, Color::WHITE),
            (
                Token::CONTROL_DISABLED_BG,
                Color::from_srgb8(32, 32, 32, 255),
            ),
            (Token::CONTROL_DISABLED_BORDER, Color::WHITE),
            (Token::CONTROL_DISABLED_THUMB, Color::WHITE),
            (
                Token::INDETERMINATE_FILL,
                Color::from_srgb8(255, 230, 0, 255),
            ),
            (Token::INPUT_BG, Color::BLACK),
            (Token::CONTROL_FILL, Color::BLACK),
            (Token::CONTROL_STROKE, Color::WHITE),
            (Token::CONTROL_STROKE_SECONDARY, Color::WHITE),
            (Token::CONTROL_STROKE_STRONG, Color::WHITE),
            (
                Token::CONTROL_TRACK_STROKE,
                Color::from_srgb8(138, 138, 138, 255),
            ),
            (
                Token::SCROLLBAR_THUMB,
                Color::from_srgb8(255, 255, 255, 255),
            ),
            (Token::CONTROL_THUMB_ON, Color::BLACK),
            (Token::SWITCH_THUMB_OFF, Color::WHITE),
            (
                Token::CONTROL_ALT_FILL_SECONDARY,
                Color::from_srgb8(0, 0, 0, 255),
            ),
            (
                Token::CONTROL_ALT_FILL_DISABLED,
                Color::from_srgb8(32, 32, 32, 255),
            ),
            (Token::CONTROL_STRONG_STROKE_DISABLED, Color::WHITE),
            (
                Token::SLIDER_TRACK_DISABLED,
                Color::from_srgb8(128, 128, 128, 255),
            ),
            (Token::SLIDER_FILL_DISABLED, Color::WHITE),
            (Token::SLIDER_THUMB_DISABLED, Color::WHITE),
            (Token::SLIDER_THUMB_DISK, Color::WHITE),
            (
                Token::INPUT_BORDER_HOVER,
                Color::from_srgb8(255, 230, 0, 255),
            ),
            (
                Token::INPUT_BORDER_ERROR,
                Color::from_srgb8(255, 80, 80, 255),
            ),
            (
                Token::INPUT_BORDER_WARNING,
                Color::from_srgb8(255, 230, 0, 255),
            ),
            (
                Token::PREEDIT_UNDERLINE,
                Color::from_srgb8(255, 230, 0, 255),
            ),
            (Token::SUBMENU_ARROW, Color::WHITE),
            (Token::ANSI_BLACK, Color::from_srgb8(160, 160, 160, 255)),
            (Token::ANSI_RED, Color::from_srgb8(255, 80, 80, 255)),
            (Token::ANSI_GREEN, Color::from_srgb8(0, 255, 128, 255)),
            (Token::ANSI_YELLOW, Color::from_srgb8(255, 230, 0, 255)),
            (Token::ANSI_BLUE, Color::from_srgb8(80, 180, 255, 255)),
            (Token::ANSI_MAGENTA, Color::from_srgb8(255, 100, 255, 255)),
            (Token::ANSI_CYAN, Color::from_srgb8(0, 230, 255, 255)),
            (Token::ANSI_WHITE, Color::WHITE),
            (
                Token::ANSI_BRIGHT_BLACK,
                Color::from_srgb8(192, 192, 192, 255),
            ),
            (
                Token::ANSI_BRIGHT_RED,
                Color::from_srgb8(255, 120, 120, 255),
            ),
            (
                Token::ANSI_BRIGHT_GREEN,
                Color::from_srgb8(120, 255, 160, 255),
            ),
            (
                Token::ANSI_BRIGHT_YELLOW,
                Color::from_srgb8(255, 245, 120, 255),
            ),
            (
                Token::ANSI_BRIGHT_BLUE,
                Color::from_srgb8(130, 210, 255, 255),
            ),
            (
                Token::ANSI_BRIGHT_MAGENTA,
                Color::from_srgb8(255, 160, 255, 255),
            ),
            (
                Token::ANSI_BRIGHT_CYAN,
                Color::from_srgb8(120, 250, 255, 255),
            ),
            (Token::ANSI_BRIGHT_WHITE, Color::WHITE),
            (Token::ICON_PRIMARY, Color::WHITE),
            (Token::ICON_SECONDARY, Color::from_srgb8(224, 224, 224, 255)),
            (Token::ICON_ACCENT, Color::from_srgb8(0, 230, 255, 255)),
            (Token::ICON_ACCENT_SOFT, Color::from_srgb8(0, 96, 120, 255)),
            (Token::SKELETON_BASE, Color::from_srgb8(38, 38, 38, 255)),
            (Token::SKELETON_SHIMMER, Color::from_srgb8(72, 72, 72, 255)),
            (Token::DAG_LANE_0, Color::from_srgb8(80, 212, 255, 255)),
            (Token::DAG_LANE_1, Color::from_srgb8(64, 240, 216, 255)),
            (Token::DAG_LANE_2, Color::from_srgb8(255, 214, 64, 255)),
            (Token::DAG_LANE_3, Color::from_srgb8(216, 164, 255, 255)),
            (Token::DAG_LANE_4, Color::from_srgb8(112, 242, 136, 255)),
            (Token::DAG_LANE_5, Color::from_srgb8(255, 138, 196, 255)),
            (Token::DAG_LANE_6, Color::from_srgb8(168, 196, 255, 255)),
            (Token::DAG_LANE_7, Color::from_srgb8(255, 164, 112, 255)),
        ];
        for (idx, brand) in AccentBrand::ALL.iter().enumerate() {
            high_contrast_entries.push((Token::accent_swatch(idx), brand.light_ramp().0));
        }
        let mut high_contrast = Palette::new(ThemeKind::HighContrast, &high_contrast_entries);
        apply_floating_glass_tokens(&mut light, FloatingTintPreset::default());
        apply_floating_glass_tokens(&mut dark, FloatingTintPreset::default());
        apply_floating_glass_tokens(&mut high_contrast, FloatingTintPreset::default());

        Self {
            light,
            dark,
            high_contrast,
        }
    }

    #[must_use]
    pub fn default_set() -> Self {
        Self::for_product(crate::ProductPreset::Win11, crate::AccentBrand::Blue)
    }

    #[must_use]
    pub fn with_transparent_mica_calibration(&self, transparent_backdrop: bool) -> Self {
        if !transparent_backdrop {
            return self.clone();
        }
        Self {
            light: self.light.with_transparent_mica_calibration(true),
            dark: self.dark.with_transparent_mica_calibration(true),
            high_contrast: self.high_contrast.clone(),
        }
    }

    #[must_use]
    pub fn palette(&self, kind: ThemeKind) -> &Palette {
        match kind {
            ThemeKind::Light => &self.light,
            ThemeKind::Dark => &self.dark,
            ThemeKind::HighContrast => &self.high_contrast,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeLut {
    entries: Vec<[u16; 4]>,
    bytes: Vec<u8>,
}

impl ThemeLut {
    #[must_use]
    pub fn from_palette(palette: &Palette) -> Self {
        let entries: Vec<[u16; 4]> = palette
            .entries()
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let safe = if idx == Token::NONE.index() {
                    Color::TRANSPARENT
                } else {
                    sanitize_token_color(*c)
                };
                safe.to_rgba16f()
            })
            .collect();
        let mut bytes = Vec::with_capacity(LUT_BYTES);
        for entry in &entries {
            for channel in entry {
                bytes.extend_from_slice(&channel.to_le_bytes());
            }
        }
        Self { entries, bytes }
    }

    #[must_use]
    pub(crate) fn from_raw(entries: Vec<[u16; 4]>, bytes: Vec<u8>) -> Self {
        Self { entries, bytes }
    }

    pub(crate) fn update_from_colors(&mut self, colors: &[Color; MAX_TOKENS]) {
        if self.entries.len() != MAX_TOKENS {
            self.entries.resize(MAX_TOKENS, [0; 4]);
        }
        if self.bytes.len() != LUT_BYTES {
            self.bytes.resize(LUT_BYTES, 0);
        }
        for (idx, color) in colors.iter().enumerate() {
            let c = if idx == Token::NONE.index() {
                Color::TRANSPARENT
            } else {
                sanitize_token_color(*color)
            };
            let packed = c.to_rgba16f();
            self.entries[idx] = packed;
            let base = idx * 8;
            for (ch_idx, ch) in packed.iter().enumerate() {
                let le = ch.to_le_bytes();
                let off = base + ch_idx * 2;
                self.bytes[off] = le[0];
                self.bytes[off + 1] = le[1];
            }
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[[u16; 4]] {
        &self.entries
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn color(&self, token: Token) -> Color {
        let e = self.entries[token.index()];
        Color::new(
            unbound_math::f16_to_f32(e[0]),
            unbound_math::f16_to_f32(e[1]),
            unbound_math::f16_to_f32(e[2]),
            unbound_math::f16_to_f32(e[3]),
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SwitchOutcome {
    pub bytes_uploaded: u32,
    pub relayout_required: bool,
    pub instance_reupload_required: bool,
    pub changed: bool,
}

#[derive(Clone, Debug)]
pub struct ThemeState {
    set: ThemeSet,
    current: ThemeKind,
    lut: ThemeLut,
    switches: u64,
    outline: OutlineSettings,
}

impl Default for ThemeState {
    fn default() -> Self {
        Self::new(ThemeSet::default_set(), ThemeKind::Light)
    }
}

impl ThemeState {
    #[must_use]
    pub fn new(set: ThemeSet, kind: ThemeKind) -> Self {
        let lut = ThemeLut::from_palette(set.palette(kind));
        Self {
            set,
            current: kind,
            lut,
            switches: 0,
            outline: OutlineSettings::default(),
        }
    }

    #[must_use]
    pub const fn current(&self) -> ThemeKind {
        self.current
    }

    #[must_use]
    pub fn active_palette(&self) -> &Palette {
        self.set.palette(self.current)
    }

    #[must_use]
    pub fn palette(&self, kind: ThemeKind) -> &Palette {
        self.set.palette(kind)
    }

    #[must_use]
    pub const fn lut(&self) -> &ThemeLut {
        &self.lut
    }

    #[must_use]
    pub const fn switch_count(&self) -> u64 {
        self.switches
    }

    pub fn switch(&mut self, kind: ThemeKind) -> SwitchOutcome {
        if kind == self.current {
            return SwitchOutcome {
                bytes_uploaded: 0,
                relayout_required: false,
                instance_reupload_required: false,
                changed: false,
            };
        }
        self.lut = ThemeLut::from_palette(self.set.palette(kind));
        self.current = kind;
        self.switches += 1;
        SwitchOutcome {
            bytes_uploaded: LUT_BYTES as u32,
            relayout_required: false,
            instance_reupload_required: false,
            changed: true,
        }
    }

    pub fn toggle_light_dark(&mut self) -> SwitchOutcome {
        match self.current {
            ThemeKind::Light => self.switch(ThemeKind::Dark),
            ThemeKind::Dark => self.switch(ThemeKind::Light),
            ThemeKind::HighContrast => SwitchOutcome {
                bytes_uploaded: 0,
                relayout_required: false,
                instance_reupload_required: false,
                changed: false,
            },
        }
    }

    #[must_use]
    pub const fn outline_settings(&self) -> OutlineSettings {
        self.outline
    }

    pub fn set_outline_settings(&mut self, settings: OutlineSettings) -> bool {
        let sanitized = settings.sanitized();
        if self.outline == sanitized {
            return false;
        }
        self.outline = sanitized;
        true
    }

    #[must_use]
    pub fn outline_metrics(&self) -> OutlineMetrics {
        self.outline.metrics()
    }

    #[must_use]
    pub fn selection_outline_width(&self) -> f32 {
        self.outline.metrics().selection_outline_width
    }

    #[must_use]
    pub fn light_focus_outline_width(&self) -> f32 {
        self.outline.metrics().light_focus_outline_width
    }

    #[must_use]
    pub fn outline_outset_gap(&self) -> f32 {
        self.outline.metrics().outset_gap
    }

    #[must_use]
    pub fn focus_ring_scale(&self) -> f32 {
        self.outline.metrics().focus_ring_scale
    }

    #[must_use]
    pub fn focus_ring_widths(&self) -> (f32, f32) {
        let m = self.outline.metrics();
        (m.focus_ring_outer_width, m.focus_ring_inner_width)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AcrylicPreset {
    #[default]
    Transient,
    Pane,
    Solid,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AcrylicRecipe {
    pub blur: f32,
    pub tint_color: [f32; 4],
    pub luminosity_opacity: f32,
    pub noise_opacity: f32,
    pub saturation: f32,
}

impl AcrylicPreset {
    #[must_use]
    pub const fn default_blur(self) -> f32 {
        match self {
            Self::Transient => 20.0,
            Self::Pane => 26.0,
            Self::Solid => 0.0,
        }
    }
}

impl AcrylicRecipe {
    #[must_use]
    pub fn resolve(
        kind: ThemeKind,
        preset: AcrylicPreset,
        tint_token_color: Color,
        transparency_enabled: bool,
    ) -> Option<Self> {
        if !transparency_enabled || matches!(kind, ThemeKind::HighContrast) {
            return None;
        }
        let is_light = matches!(kind, ThemeKind::Light);
        let to_srgb = |c: f32| -> f32 {
            if !c.is_finite() {
                return 0.0;
            }
            let clamped = c.clamp(0.0, 1.0);
            if clamped <= 0.003_130_8 {
                clamped * 12.92
            } else {
                1.055 * clamped.powf(1.0 / 2.4) - 0.055
            }
        };
        let rgb = [
            to_srgb(tint_token_color.r),
            to_srgb(tint_token_color.g),
            to_srgb(tint_token_color.b),
        ];
        match preset {
            AcrylicPreset::Solid => None,
            AcrylicPreset::Transient => {
                if is_light {
                    Some(Self {
                        blur: 20.0,
                        tint_color: [rgb[0], rgb[1], rgb[2], 0.16],
                        luminosity_opacity: 0.52,
                        noise_opacity: 0.014,
                        saturation: 1.05,
                    })
                } else {
                    Some(Self {
                        blur: 20.0,
                        tint_color: [rgb[0], rgb[1], rgb[2], 0.28],
                        luminosity_opacity: 0.58,
                        noise_opacity: 0.008,
                        saturation: 0.85,
                    })
                }
            }
            AcrylicPreset::Pane => {
                if is_light {
                    Some(Self {
                        blur: 26.0,
                        tint_color: [rgb[0], rgb[1], rgb[2], 0.24],
                        luminosity_opacity: 0.84,
                        noise_opacity: 0.014,
                        saturation: 1.10,
                    })
                } else {
                    Some(Self {
                        blur: 26.0,
                        tint_color: [rgb[0], rgb[1], rgb[2], 0.28],
                        luminosity_opacity: 0.82,
                        noise_opacity: 0.016,
                        saturation: 1.15,
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lut_is_exactly_four_kibibytes() {
        let state = ThemeState::default();
        assert_eq!(state.lut().bytes().len(), 4096);
        assert_eq!(LUT_BYTES, 4096);
        assert_eq!(state.lut().entries().len(), MAX_TOKENS);
    }

    #[test]
    fn every_token_has_a_colour_in_every_theme() {
        let set = ThemeSet::default_set();
        for kind in ThemeKind::ALL {
            let palette = set.palette(kind);
            for token in TOKENS {
                assert!(
                    palette
                        .color(token)
                        .to_array()
                        .iter()
                        .all(|c| c.is_finite()),
                    "token {} has no finite colour in {}",
                    token.raw(),
                    kind.name()
                );
            }
        }
    }

    #[test]
    fn slot_zero_is_transparent_and_slot_one_is_shadow() {
        let set = ThemeSet::default_set();
        for kind in ThemeKind::ALL {
            let palette = set.palette(kind);
            let none = palette.color(Token::NONE);
            assert_eq!(
                none.to_array()[3],
                0.0,
                "slot 0 must be fully transparent in {}",
                kind.name()
            );
            assert_eq!(
                palette.color(Token::SHADOW).to_array(),
                palette.entries()[Token::SHADOW.index()].to_array(),
                "slot 1 must be the shadow colour in {}",
                kind.name()
            );
            assert!(palette.color(Token::SHADOW).to_array()[3] > 0.0);
            assert_eq!(Token::NONE.raw(), 0);
            assert_eq!(Token::SHADOW.raw(), 1);
        }
    }

    #[test]
    fn the_semantic_tokens_never_share_a_slot() {
        let mut seen = std::collections::BTreeSet::new();
        for token in TOKENS {
            assert!(
                seen.insert(token.raw()),
                "token {} shares a slot with another token",
                token.raw()
            );
        }
        assert!(!seen.contains(&Token::NONE.raw()));
    }

    #[test]
    fn a_switch_uploads_four_kibibytes_and_nothing_else() {
        let mut state = ThemeState::default();
        let outcome = state.switch(ThemeKind::Dark);
        assert_eq!(outcome.bytes_uploaded, 4096);
        assert!(
            !outcome.relayout_required,
            "a theme switch must not re-layout"
        );
        assert!(
            !outcome.instance_reupload_required,
            "a theme switch must not re-upload instances"
        );
        assert!(outcome.changed);
        assert_eq!(state.current(), ThemeKind::Dark);
        assert_eq!(state.switch_count(), 1);
    }

    #[test]
    fn switching_to_the_active_theme_is_a_no_op() {
        let mut state = ThemeState::default();
        let outcome = state.switch(ThemeKind::Light);
        assert_eq!(outcome.bytes_uploaded, 0);
        assert!(!outcome.changed);
        assert_eq!(state.switch_count(), 0);
    }

    #[test]
    fn the_colour_table_actually_changes_with_the_theme() {
        let mut state = ThemeState::default();
        let light = state.lut().color(Token::SURFACE);
        state.switch(ThemeKind::Dark);
        let dark = state.lut().color(Token::SURFACE);
        assert_ne!(light.to_array(), dark.to_array());
        assert!(light.luminance_perceptual() > dark.luminance_perceptual());
    }

    #[test]
    fn the_lut_round_trips_through_half_floats() {
        let state = ThemeState::default();
        let original = state.set.palette(ThemeKind::Light).color(Token::PRIMARY);
        let decoded = state.lut().color(Token::PRIMARY);
        let a = original.to_array();
        let b = decoded.to_array();
        for (x, y) in a.iter().zip(b.iter()) {
            assert!((x - y).abs() < 0.005, "{x} vs {y}");
        }
    }

    #[test]
    fn the_theme_uses_the_canonical_half_float_decoder() {
        for bits in [0x7c01u16, 0x7e00, 0xfc01] {
            let decoded = unbound_math::f16_to_f32(bits);
            assert!(
                decoded.is_nan(),
                "pattern {bits:#06x} must decode to NaN, got {decoded}"
            );
        }
        assert_eq!(unbound_math::f16_to_f32(0x3c00), 1.0);
        assert_eq!(unbound_math::f16_to_f32(0x0000), 0.0);
    }

    #[test]
    fn high_contrast_removes_translucency() {
        let set = ThemeSet::default_set();
        let palette = set.palette(ThemeKind::HighContrast);
        let translucent = [
            Token::HOVER,
            Token::PRESSED,
            Token::DISABLED,
            Token::ON_DISABLED,
            Token::TEXT_DISABLED,
        ];
        for token in TOKENS {
            let alpha = palette.color(token).to_array()[3];
            if token == Token::SURFACE_TOP_HIGHLIGHT {
                assert_eq!(
                    alpha, 0.0,
                    "SURFACE_TOP_HIGHLIGHT must be disabled (transparent) in high contrast"
                );
            } else if translucent.contains(&token) {
                assert!(alpha < 1.0, "token {} should be translucent", token.raw());
            } else {
                assert_eq!(alpha, 1.0, "token {} must be opaque", token.raw());
            }
        }
    }

    #[test]
    fn token_ids_are_stable_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for token in TOKENS {
            assert!(seen.insert(token.raw()), "duplicate token {}", token.raw());
        }
        assert_eq!(Token::NONE.raw(), 0);
        assert_eq!(Token::SHADOW.raw(), 1);
        assert_eq!(Token::PRIMARY.raw(), 5);
    }

    #[test]
    fn a_token_out_of_range_saturates_instead_of_panicking() {
        assert_eq!(Token::new(u16::MAX).index(), MAX_TOKENS - 1);
    }

    #[test]
    fn token_names_cover_all_defined_tokens_uniquely_and_reject_unknown_ids() {
        let mut seen = std::collections::BTreeSet::new();
        let none_name = Token::NONE.name().expect("Token::NONE must have a name");
        assert_eq!(none_name, "NONE");
        assert!(seen.insert(none_name));

        for token in TOKENS {
            let name = token
                .name()
                .unwrap_or_else(|| panic!("token {} missing name()", token.raw()));
            assert!(!name.is_empty(), "token {} has empty name", token.raw());
            assert!(
                seen.insert(name),
                "duplicate token name {name} for id {}",
                token.raw()
            );
        }

        assert_eq!(Token::SURFACE.name(), Some("SURFACE"));
        assert_eq!(Token::ACCENT.name(), Some("ACCENT"));
        assert_eq!(Token::ON_CAPTION_CLOSE.name(), Some("ON_CAPTION_CLOSE"));
        assert_eq!(Token::INFO.name(), Some("INFO"));
        assert_eq!(Token::INFO_SOFT.name(), Some("INFO_SOFT"));
        assert_eq!(
            Token::EXPANDER_CONTENT_BG.name(),
            Some("EXPANDER_CONTENT_BG")
        );
        assert_eq!(Token::CHROME_SURFACE.name(), Some("CHROME_SURFACE"));
        assert_eq!(Token::CARD_BORDER_HOVER.name(), Some("CARD_BORDER_HOVER"));
        assert_eq!(
            Token::CARD_BORDER_HOVER_TOP.name(),
            Some("CARD_BORDER_HOVER_TOP")
        );
        assert_eq!(
            Token::CARD_BORDER_HOVER_BOTTOM.name(),
            Some("CARD_BORDER_HOVER_BOTTOM")
        );
        assert_eq!(Token::CARD_BG_HOVER.name(), Some("CARD_BG_HOVER"));
        assert_eq!(Token::CARD_BG_PRESSED.name(), Some("CARD_BG_PRESSED"));
        assert_eq!(Token::CONTROL_PRESSED.name(), Some("CONTROL_PRESSED"));
        assert_eq!(Token::SKELETON_BASE.name(), Some("SKELETON_BASE"));
        assert_eq!(Token::SKELETON_SHIMMER.name(), Some("SKELETON_SHIMMER"));
        assert_eq!(
            Token::SURFACE_TOP_HIGHLIGHT.name(),
            Some("SURFACE_TOP_HIGHLIGHT")
        );

        assert_eq!(Token::new(126).name(), None);
        assert_eq!(Token::new(256).name(), None);
        assert_eq!(Token::new(u16::MAX).name(), None);
    }

    #[test]
    fn acrylic_recipe_resolves_dark_light_and_fallbacks() {
        let dark_tint = win11::dark().color(Token::ACRYLIC_TINT_TRANSIENT);
        let dark =
            AcrylicRecipe::resolve(ThemeKind::Dark, AcrylicPreset::Transient, dark_tint, true)
                .expect("dark transient acrylic must resolve");
        assert_eq!(dark.blur, 20.0);
        assert!((dark.luminosity_opacity - 0.58).abs() < 1e-6);
        assert!(dark.tint_color[3] >= 0.24 && dark.tint_color[3] < 0.35);
        assert!(dark.saturation > 0.0 && dark.saturation <= 1.0);
        assert!((dark.noise_opacity - 0.008).abs() < 1e-6);

        let light_tint = win11::light().color(Token::ACRYLIC_TINT_TRANSIENT);
        let light =
            AcrylicRecipe::resolve(ThemeKind::Light, AcrylicPreset::Transient, light_tint, true)
                .expect("light transient acrylic must resolve");
        assert!(light.tint_color[0] > 0.9);
        assert!((light.luminosity_opacity - 0.52).abs() < 1e-6);
        assert!((light.saturation - 1.05).abs() < 1e-6);
        assert!((dark.tint_color[3] - 0.28).abs() < 1e-6);
        assert!((dark.saturation - 0.85).abs() < 1e-6);

        assert!(
            AcrylicRecipe::resolve(
                ThemeKind::HighContrast,
                AcrylicPreset::Transient,
                dark_tint,
                true
            )
            .is_none()
        );
        assert!(
            AcrylicRecipe::resolve(ThemeKind::Dark, AcrylicPreset::Solid, dark_tint, true)
                .is_none()
        );
        assert!(
            AcrylicRecipe::resolve(ThemeKind::Dark, AcrylicPreset::Transient, dark_tint, false)
                .is_none()
        );
    }

    #[test]
    fn caption_close_tokens_stay_crimson_with_white_glyph_in_dark_and_light() {
        for palette in [
            win11::dark(),
            win11::light(),
            ThemeSet::default_set().palette(ThemeKind::Dark).clone(),
            ThemeSet::default_set().palette(ThemeKind::Light).clone(),
        ] {
            let hover = palette.color(Token::CAPTION_CLOSE_HOVER);
            let pressed = palette.color(Token::CAPTION_CLOSE_PRESSED);
            let fg = palette.color(Token::ON_CAPTION_CLOSE);
            assert!(
                hover.r > 0.5 && hover.g < 0.1 && hover.b < 0.1,
                "hover must stay crimson red: {hover:?}"
            );
            assert!(
                pressed.r > 0.4 && pressed.g < 0.1 && pressed.b < 0.1,
                "pressed must stay deep crimson: {pressed:?}"
            );
            assert!(
                (fg.r - 1.0).abs() < 1e-4 && (fg.g - 1.0).abs() < 1e-4 && (fg.b - 1.0).abs() < 1e-4,
                "caption close glyph must stay pure white: {fg:?}"
            );
        }
    }

    #[test]
    fn ansi16_tokens_occupy_contiguous_slots_and_resolve_across_palettes() {
        for idx in 0u8..16 {
            let tok = Token::ansi16(idx);
            assert_eq!(tok.raw(), 128 + u16::from(idx));
            assert!(tok.name().is_some(), "ANSI slot {idx} must have a name");
            assert!(TOKENS.contains(&tok), "ANSI slot {idx} must be in TOKENS");
        }
        assert_eq!(Token::ansi16(0), Token::ANSI_BLACK);
        assert_eq!(Token::ansi16(15), Token::ANSI_BRIGHT_WHITE);
        assert_eq!(Token::ansi16(16), Token::ANSI_BLACK);
        assert_eq!(Token::ansi16(0xFF), Token::ANSI_BRIGHT_WHITE);

        for palette in [
            win11::dark(),
            win11::light(),
            ThemeSet::standard().palette(ThemeKind::Dark).clone(),
            ThemeSet::standard().palette(ThemeKind::Light).clone(),
            ThemeSet::standard()
                .palette(ThemeKind::HighContrast)
                .clone(),
        ] {
            for idx in 0u8..16 {
                let color = palette.color(Token::ansi16(idx));
                assert!(color.is_finite());
                assert_eq!(color.a, 1.0, "ANSI color {idx} must be opaque");
            }
        }
    }

    #[test]
    fn icon_semantic_tokens_occupy_144_to_147_with_tri_theme_contrast() {
        let expected = [
            (Token::ICON_PRIMARY, 144u16, "ICON_PRIMARY"),
            (Token::ICON_SECONDARY, 145u16, "ICON_SECONDARY"),
            (Token::ICON_ACCENT, 146u16, "ICON_ACCENT"),
            (Token::ICON_ACCENT_SOFT, 147u16, "ICON_ACCENT_SOFT"),
        ];
        for (tok, raw, name) in expected {
            assert_eq!(tok.raw(), raw);
            assert_eq!(tok.name(), Some(name));
            assert!(TOKENS.contains(&tok), "{name} must be registered in TOKENS");
        }

        for set in [ThemeSet::default_set(), ThemeSet::standard()] {
            let light = set.palette(ThemeKind::Light);
            let dark = set.palette(ThemeKind::Dark);
            let hc = set.palette(ThemeKind::HighContrast);

            for (tok, _, name) in expected {
                for (kind, pal) in [
                    (ThemeKind::Light, light),
                    (ThemeKind::Dark, dark),
                    (ThemeKind::HighContrast, hc),
                ] {
                    let col = pal.color(tok);
                    assert!(col.is_finite(), "{name} in {kind:?} must be finite");
                    assert!(col.a > 0.0, "{name} in {kind:?} must be visible");
                }
            }

            assert!(
                dark.color(Token::ICON_ACCENT).luminance_perceptual()
                    > light.color(Token::ICON_ACCENT).luminance_perceptual(),
                "dark ICON_ACCENT must use a higher luminance ramp than light"
            );

            for (tok, _, name) in expected {
                assert_eq!(
                    hc.color(tok).a,
                    1.0,
                    "high contrast {name} must be fully opaque"
                );
            }
        }
    }

    #[test]
    fn focus_ring_dual_layer_tokens_match_win11_high_visibility_spec() {
        assert_eq!(Token::FOCUS_RING_INNER.raw(), 148);
        assert_eq!(Token::FOCUS_RING_INNER.name(), Some("FOCUS_RING_INNER"));
        assert!(TOKENS.contains(&Token::FOCUS_RING_INNER));
        assert!(TOKENS.contains(&Token::CARD_BG_HOVER));
        assert!(TOKENS.contains(&Token::CARD_BG_PRESSED));
        assert!(TOKENS.contains(&Token::CONTROL_PRESSED));

        let std_light = ThemeSet::standard().palette(ThemeKind::Light).clone();
        assert!(
            std_light.color(Token::CONTROL_STROKE).luminance() > 0.5,
            "standard light CONTROL_STROKE must be light gray, got {:?}",
            std_light.color(Token::CONTROL_STROKE)
        );
        assert!(
            std_light.color(Token::CONTROL_STROKE_SECONDARY).luminance() > 0.4,
            "standard light CONTROL_STROKE_SECONDARY must not be dark leftover"
        );
        assert!(
            std_light.color(Token::CONTROL_STROKE_STRONG).luminance() > 0.2,
            "standard light CONTROL_STROKE_STRONG must not be near-black"
        );
        assert_eq!(std_light.color(Token::CONTROL_THUMB_ON), Color::WHITE);

        for set in [ThemeSet::default_set(), ThemeSet::standard()] {
            let dark = set.palette(ThemeKind::Dark);
            assert_eq!(
                dark.color(Token::FOCUS_RING),
                Color::from_srgb8(255, 255, 255, 255)
            );
            assert_eq!(
                dark.color(Token::FOCUS_RING_INNER),
                Color::from_srgb8(0, 0, 0, 0xB3)
            );

            let light = set.palette(ThemeKind::Light);
            assert_eq!(
                light.color(Token::FOCUS_RING),
                Color::from_srgb8(0, 0, 0, 0xE4)
            );
            assert_eq!(
                light.color(Token::FOCUS_RING_INNER),
                Color::from_srgb8(255, 255, 255, 0xB3)
            );

            let hc = set.palette(ThemeKind::HighContrast);
            assert_eq!(hc.color(Token::FOCUS_RING).a, 1.0);
            assert_eq!(hc.color(Token::FOCUS_RING_INNER), Color::BLACK);
        }
    }

    #[test]
    fn theme_state_exposes_outline_metrics_and_clamps_updates() {
        let mut state = ThemeState::default();
        assert_eq!(state.selection_outline_width(), 1.0);
        assert_eq!(state.light_focus_outline_width(), 0.75);
        assert_eq!(state.outline_outset_gap(), 0.0);
        assert_eq!(state.focus_ring_scale(), 0.5);
        assert_eq!(state.focus_ring_widths(), (1.0, 0.5));

        assert!(state.set_outline_settings(OutlineSettings {
            primary_width: 3.0,
            outset_gap: 1.5,
        }));
        assert_eq!(state.selection_outline_width(), 3.0);
        assert_eq!(state.light_focus_outline_width(), 2.25);
        assert_eq!(state.outline_outset_gap(), 1.5);
        assert_eq!(state.focus_ring_scale(), 1.5);
        assert_eq!(state.focus_ring_widths(), (3.0, 1.5));

        assert!(state.set_outline_settings(OutlineSettings {
            primary_width: 99.0,
            outset_gap: -5.0,
        }));
        assert_eq!(state.selection_outline_width(), 4.0);
        assert_eq!(state.light_focus_outline_width(), 3.0);
        assert_eq!(state.outline_outset_gap(), 0.0);
        assert_eq!(state.focus_ring_scale(), 2.0);
        assert_eq!(state.focus_ring_widths(), (4.0, 2.0));
        assert!(!state.set_outline_settings(OutlineSettings {
            primary_width: 4.0,
            outset_gap: 0.0,
        }));
    }

    #[test]
    fn scrollbar_thumb_token_exists_in_tokens_and_has_light_dark_parity() {
        assert!(TOKENS.contains(&Token::SCROLLBAR_THUMB));
        assert_eq!(Token::SCROLLBAR_THUMB.name(), Some("SCROLLBAR_THUMB"));

        let light = win11::light();
        let light_thumb = light.color(Token::SCROLLBAR_THUMB);
        assert_eq!(light_thumb, Color::from_srgb8(134, 134, 134, 255));
        assert!(
            light_thumb.r > 0.0 && light_thumb.g > 0.0 && light_thumb.b > 0.0,
            "win11::light() SCROLLBAR_THUMB must be non-black, got {light_thumb:?}"
        );
        assert!(
            (light_thumb.r - light_thumb.g).abs() < 1e-4
                && (light_thumb.g - light_thumb.b).abs() < 1e-4,
            "win11::light() SCROLLBAR_THUMB must be neutral gray, got {light_thumb:?}"
        );
        assert!(
            (light_thumb.a - 1.0).abs() < 1e-4,
            "win11::light() SCROLLBAR_THUMB must be opaque, got {light_thumb:?}"
        );

        let dark = win11::dark();
        let dark_thumb = dark.color(Token::SCROLLBAR_THUMB);
        assert_eq!(
            dark_thumb,
            dark.color(Token::CONTROL_TRACK_STROKE),
            "win11::dark() SCROLLBAR_THUMB must preserve dark veil parity"
        );
        assert!(
            (dark_thumb.r - 1.0).abs() < 1e-4
                && (dark_thumb.g - 1.0).abs() < 1e-4
                && (dark_thumb.b - 1.0).abs() < 1e-4
        );
        assert!(dark_thumb.a > 0.0 && dark_thumb.a < 1.0);
    }

    #[test]
    fn skeleton_semantic_tokens_are_opaque_and_calibrated_across_all_palettes() {
        assert_eq!(Token::SKELETON_BASE.raw(), 154);
        assert_eq!(Token::SKELETON_SHIMMER.raw(), 155);
        assert_eq!(Token::new(154), Token::SKELETON_BASE);
        assert_eq!(Token::new(155), Token::SKELETON_SHIMMER);
        assert_eq!(Token::SKELETON_BASE.name(), Some("SKELETON_BASE"));
        assert_eq!(Token::SKELETON_SHIMMER.name(), Some("SKELETON_SHIMMER"));
        assert!(TOKENS.contains(&Token::SKELETON_BASE));
        assert!(TOKENS.contains(&Token::SKELETON_SHIMMER));

        let win11_dark = win11::dark();
        assert_eq!(
            win11_dark.color(Token::SKELETON_BASE),
            Color::from_srgb8(46, 46, 46, 255)
        );
        assert_eq!(
            win11_dark.color(Token::SKELETON_SHIMMER),
            Color::from_srgb8(62, 62, 62, 255)
        );

        let win11_light = win11::light();
        assert_eq!(
            win11_light.color(Token::SKELETON_BASE),
            Color::from_srgb8(230, 230, 230, 255)
        );
        assert_eq!(
            win11_light.color(Token::SKELETON_SHIMMER),
            Color::from_srgb8(245, 245, 245, 255)
        );

        let hc = ThemeSet::default_set()
            .palette(ThemeKind::HighContrast)
            .clone();
        assert_eq!(
            hc.color(Token::SKELETON_BASE),
            Color::from_srgb8(38, 38, 38, 255)
        );
        assert_eq!(
            hc.color(Token::SKELETON_SHIMMER),
            Color::from_srgb8(72, 72, 72, 255)
        );

        for preset in [
            ProductPreset::Win11,
            ProductPreset::Standard,
            ProductPreset::AssetManager,
            ProductPreset::RenderWorkbench,
        ] {
            let set = ThemeSet::for_product(preset, AccentBrand::Blue);
            for kind in ThemeKind::ALL {
                let pal = set.palette(kind);
                let base = pal.color(Token::SKELETON_BASE);
                let shimmer = pal.color(Token::SKELETON_SHIMMER);
                assert!(base.is_finite() && shimmer.is_finite());
                assert_eq!(
                    base.a, 1.0,
                    "{preset:?}/{kind:?} SKELETON_BASE must be opaque"
                );
                assert_eq!(
                    shimmer.a, 1.0,
                    "{preset:?}/{kind:?} SKELETON_SHIMMER must be opaque"
                );
                assert!(
                    (base.r - base.g).abs() < 1e-4 && (base.g - base.b).abs() < 1e-4,
                    "{preset:?}/{kind:?} SKELETON_BASE must be neutral gray, got {base:?}"
                );
                assert!(
                    (shimmer.r - shimmer.g).abs() < 1e-4 && (shimmer.g - shimmer.b).abs() < 1e-4,
                    "{preset:?}/{kind:?} SKELETON_SHIMMER must be neutral gray, got {shimmer:?}"
                );
                assert!(
                    shimmer.luminance() > base.luminance(),
                    "{preset:?}/{kind:?} SKELETON_SHIMMER must be brighter than SKELETON_BASE"
                );
            }
        }
    }

    #[test]
    fn surface_top_highlight_token_resolves_across_light_dark_and_high_contrast() {
        assert_eq!(Token::SURFACE_TOP_HIGHLIGHT.raw(), 156);
        assert_eq!(
            Token::SURFACE_TOP_HIGHLIGHT.name(),
            Some("SURFACE_TOP_HIGHLIGHT")
        );
        assert!(TOKENS.contains(&Token::SURFACE_TOP_HIGHLIGHT));

        for set in [ThemeSet::default_set(), ThemeSet::standard()] {
            let light = set
                .palette(ThemeKind::Light)
                .color(Token::SURFACE_TOP_HIGHLIGHT);
            assert_eq!(light, Color::from_srgb8(255, 255, 255, 178));
            assert!(light.a > 0.65 && light.a < 0.75);

            let dark = set
                .palette(ThemeKind::Dark)
                .color(Token::SURFACE_TOP_HIGHLIGHT);
            assert_eq!(
                dark,
                Color::from_srgb8(255, 255, 255, crate::win11::veil(20))
            );
            assert!(dark.a > 0.0 && dark.a < 0.15);

            let hc = set
                .palette(ThemeKind::HighContrast)
                .color(Token::SURFACE_TOP_HIGHLIGHT);
            assert_eq!(hc, Color::TRANSPARENT);
            assert_eq!(hc.a, 0.0);
        }

        let dark_mica = win11::dark().with_transparent_mica_calibration(true);
        assert_eq!(
            dark_mica.color(Token::SURFACE_TOP_HIGHLIGHT),
            Color::from_srgb8(255, 255, 255, 20)
        );
    }

    #[test]
    fn dag_lane_tokens_occupy_157_to_164_with_tri_theme_contrast_and_opacity() {
        let expected = [
            (Token::DAG_LANE_0, 157u16, "DAG_LANE_0"),
            (Token::DAG_LANE_1, 158u16, "DAG_LANE_1"),
            (Token::DAG_LANE_2, 159u16, "DAG_LANE_2"),
            (Token::DAG_LANE_3, 160u16, "DAG_LANE_3"),
            (Token::DAG_LANE_4, 161u16, "DAG_LANE_4"),
            (Token::DAG_LANE_5, 162u16, "DAG_LANE_5"),
            (Token::DAG_LANE_6, 163u16, "DAG_LANE_6"),
            (Token::DAG_LANE_7, 164u16, "DAG_LANE_7"),
        ];

        for (idx, &(tok, raw, name)) in expected.iter().enumerate() {
            assert_eq!(tok.raw(), raw);
            assert_eq!(Token::new(raw), tok);
            assert_eq!(tok.name(), Some(name));
            assert!(TOKENS.contains(&tok), "{name} must be registered in TOKENS");
            assert_eq!(Token::dag_lane(idx), tok);
            assert_eq!(Token::dag_lane(idx + 8), tok);
            assert_eq!(Token::dag_lane(idx + 64), tok);
        }

        let wcag_ratio = |a: Color, b: Color| -> f32 {
            let la = a.luminance();
            let lb = b.luminance();
            let hi = la.max(lb);
            let lo = la.min(lb);
            (hi + 0.05) / (lo + 0.05)
        };

        for set in [ThemeSet::default_set(), ThemeSet::standard()] {
            let light = set.palette(ThemeKind::Light);
            let dark = set.palette(ThemeKind::Dark);
            let hc = set.palette(ThemeKind::HighContrast);

            let light_bg = light.color(Token::SURFACE);
            let dark_bg = dark.color(Token::SURFACE);
            let hc_bg = hc.color(Token::SURFACE);

            for &(tok, _, name) in &expected {
                let lc = light.color(tok);
                let dc = dark.color(tok);
                let hcc = hc.color(tok);

                for (kind, col) in [
                    (ThemeKind::Light, lc),
                    (ThemeKind::Dark, dc),
                    (ThemeKind::HighContrast, hcc),
                ] {
                    assert!(col.is_finite(), "{name} in {kind:?} must be finite");
                    assert_eq!(col.a, 1.0, "{name} in {kind:?} must be fully opaque");
                }

                let light_vs_white = wcag_ratio(lc, Color::WHITE);
                let light_vs_bg = wcag_ratio(lc, light_bg);
                assert!(
                    light_vs_white >= 3.0 && light_vs_bg >= 3.0,
                    "Light {name} contrast too low: vs_white={light_vs_white:.2}, vs_surface={light_vs_bg:.2}"
                );

                let dark_vs_bg = wcag_ratio(dc, dark_bg);
                assert!(
                    dark_vs_bg >= 4.5,
                    "Dark {name} contrast too low: vs_surface={dark_vs_bg:.2}"
                );
                assert!(
                    dc.luminance_perceptual() > lc.luminance_perceptual(),
                    "Dark {name} must be brighter than Light {name}"
                );

                let hc_vs_bg = wcag_ratio(hcc, hc_bg);
                assert!(
                    hc_vs_bg >= 7.0,
                    "HighContrast {name} contrast too low: vs_surface={hc_vs_bg:.2}"
                );
            }
        }
    }

    #[test]
    fn lut_partition_is_frozen_and_custom_token_maps_to_256_511() {
        assert_eq!(MAX_TOKENS, 512);
        assert_eq!(LUT_BYTES, 4096);
        assert_eq!(FRAMEWORK_STANDARD_START, 0);
        assert_eq!(FRAMEWORK_STANDARD_END, 164);
        assert_eq!(FRAMEWORK_RESERVED_START, 165);
        assert_eq!(FRAMEWORK_RESERVED_END, 255);
        assert_eq!(FRAMEWORK_RESERVED_COUNT, 91);
        assert_eq!(CUSTOM_TOKEN_START, 256);
        assert_eq!(CUSTOM_TOKEN_END, 511);
        assert_eq!(CUSTOM_TOKEN_COUNT, 256);
        assert_eq!(FRAMEWORK_STANDARD_END + 1, FRAMEWORK_RESERVED_START);
        assert_eq!(FRAMEWORK_RESERVED_END + 1, CUSTOM_TOKEN_START);
        assert_eq!(CUSTOM_TOKEN_START + CUSTOM_TOKEN_COUNT, MAX_TOKENS);

        assert_eq!(Token::NONE.raw(), 0);
        assert_eq!(Token::SHADOW.raw(), 1);
        assert_eq!(Token::SELECTION.raw(), 17);
        assert_eq!(Token::ACCENT_SOFT.raw(), 57);
        assert_eq!(Token::DAG_LANE_7.raw(), 164);
        for tok in TOKENS {
            assert!(
                (tok.raw() as usize) <= FRAMEWORK_STANDARD_END,
                "standard token {:?} escaped frozen 0..=164 partition",
                tok
            );
            assert!(!tok.is_custom());
            assert_eq!(tok.custom_offset(), None);
        }

        for raw in FRAMEWORK_RESERVED_START..=FRAMEWORK_RESERVED_END {
            let tok = Token::new(raw as u16);
            assert!(!tok.is_custom());
            assert_eq!(tok.custom_offset(), None);
        }

        assert_eq!(Token::custom(0).raw(), 256);
        assert_eq!(Token::custom(0).index(), 256);
        assert_eq!(Token::custom(0).custom_offset(), Some(0));
        assert!(Token::custom(0).is_custom());
        assert_eq!(Token::custom(255).raw(), 511);
        assert_eq!(Token::custom(255).index(), 511);
        assert_eq!(Token::custom(255).custom_offset(), Some(255));
        assert!(Token::custom(255).is_custom());

        for offset in 0u8..=255 {
            let tok = Token::custom(offset);
            assert_eq!(tok.raw(), 256 + u16::from(offset));
            assert!(tok.is_custom());
            assert_eq!(tok.custom_offset(), Some(offset));
        }
    }

    #[test]
    fn palette_reads_and_writes_custom_slots_in_lut() {
        let mut pal = win11::dark();
        let brand_a = Color::from_srgb8(0x12, 0x34, 0x56, 0xFF);
        let brand_b = Color::from_srgb8(0xAB, 0xCD, 0xEF, 0xFF);

        pal.set_custom_color(0, brand_a);
        pal.set_color(Token::custom(255), brand_b);
        assert_eq!(pal.color(Token::custom(0)), brand_a);
        assert_eq!(pal.custom_color(0), brand_a);
        assert_eq!(pal.color(Token::custom(255)), brand_b);
        assert_eq!(pal.custom_color(255), brand_b);

        let chained = win11::light().with_custom_color(7, brand_a);
        assert_eq!(chained.color(Token::custom(7)), brand_a);

        let lut = ThemeLut::from_palette(&pal);
        assert_eq!(lut.bytes().len(), LUT_BYTES);
        let decoded_0 = lut.color(Token::custom(0));
        let decoded_255 = lut.color(Token::custom(255));
        assert!((decoded_0.r - brand_a.r).abs() < 1e-2);
        assert!((decoded_255.b - brand_b.b).abs() < 1e-2);
    }

    #[test]
    fn custom_palette_set_falls_back_to_builtin_high_contrast_when_absent() {
        let base = ThemeSet::default_set();
        let builtin_hc = base.palette(ThemeKind::HighContrast);
        let custom_light =
            win11::light().with_color(Token::PRIMARY, Color::from_srgb8(0x00, 0xAA, 0x55, 0xFF));
        let custom_dark =
            win11::dark().with_color(Token::PRIMARY, Color::from_srgb8(0x44, 0xDD, 0x88, 0xFF));

        let pair = CustomPaletteSet::new(custom_light.clone(), custom_dark.clone());
        assert_eq!(
            pair.resolve_palette(ThemeKind::Light, builtin_hc)
                .color(Token::PRIMARY),
            custom_light.color(Token::PRIMARY)
        );
        assert_eq!(
            pair.resolve_palette(ThemeKind::Dark, builtin_hc)
                .color(Token::PRIMARY),
            custom_dark.color(Token::PRIMARY)
        );
        assert_eq!(
            pair.resolve_palette(ThemeKind::HighContrast, builtin_hc),
            builtin_hc
        );

        let custom_hc = builtin_hc
            .clone()
            .with_color(Token::PRIMARY, Color::from_srgb8(0xFF, 0xFF, 0x00, 0xFF));
        let with_hc = pair.with_high_contrast(custom_hc.clone());
        assert_eq!(
            with_hc.resolve_palette(ThemeKind::HighContrast, builtin_hc),
            &custom_hc
        );
        let resolved_set = with_hc.resolve_theme_set(builtin_hc);
        assert_eq!(resolved_set.palette(ThemeKind::HighContrast), &custom_hc);
    }

    #[test]
    fn acrylic_recipe_sanitizes_non_finite_tint_channels() {
        let dirty = Color::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN);
        for kind in [ThemeKind::Light, ThemeKind::Dark] {
            for preset in [AcrylicPreset::Transient, AcrylicPreset::Pane] {
                let recipe = AcrylicRecipe::resolve(kind, preset, dirty, true)
                    .expect("non-solid translucent recipe should resolve");
                for ch in recipe.tint_color {
                    assert!(
                        ch.is_finite() && (0.0..=1.0).contains(&ch),
                        "acrylic tint_color must stay finite and in [0, 1], got {ch}"
                    );
                }
            }
        }
    }

    #[test]
    fn palette_from_srgb8_matches_palette_new_and_lut_updates_in_place() {
        let pairs = [
            (Token::SURFACE, [32, 32, 32, 255]),
            (Token::PRIMARY, [0, 103, 192, 255]),
            (Token::ON_SURFACE, [255, 255, 255, 255]),
        ];
        let pal_fast = Palette::from_srgb8(ThemeKind::Dark, &pairs);
        let mapped: Vec<(Token, Color)> = pairs
            .iter()
            .map(|(t, rgba)| (*t, Color::from_srgb8(rgba[0], rgba[1], rgba[2], rgba[3])))
            .collect();
        let pal_ref = Palette::new(ThemeKind::Dark, &mapped);
        assert_eq!(pal_fast, pal_ref);

        let mut lut = ThemeLut::from_palette(&Palette::new(ThemeKind::Light, &[]));
        let bytes_ptr_before = lut.bytes().as_ptr();
        let mut arr = [Color::TRANSPARENT; MAX_TOKENS];
        arr.copy_from_slice(pal_fast.entries());
        arr[Token::NONE.index()] = Color::WHITE;
        lut.update_from_colors(&arr);

        assert_eq!(
            lut.bytes().as_ptr(),
            bytes_ptr_before,
            "update_from_colors must reuse LUT buffer without reallocation"
        );
        let expected = ThemeLut::from_palette(&pal_fast);
        assert_eq!(lut.entries(), expected.entries());
        assert_eq!(lut.bytes(), expected.bytes());
        assert_eq!(lut.color(Token::NONE), Color::TRANSPARENT);
    }

    #[test]
    fn floating_glass_tokens_occupy_reserved_slots_165_to_172_without_altering_frozen_partitions() {
        let expected = [
            (Token::FLOATING_GLASS_TINT, 165u16, "FLOATING_GLASS_TINT"),
            (
                Token::FLOATING_GLASS_PANEL_TINT,
                166u16,
                "FLOATING_GLASS_PANEL_TINT",
            ),
            (
                Token::FLOATING_GLASS_BORDER,
                167u16,
                "FLOATING_GLASS_BORDER",
            ),
            (
                Token::FLOATING_GLASS_SUBTLE_DIVIDER,
                168u16,
                "FLOATING_GLASS_SUBTLE_DIVIDER",
            ),
            (
                Token::TAB_ACTIVE_FILL_ADAPTIVE,
                169u16,
                "TAB_ACTIVE_FILL_ADAPTIVE",
            ),
            (
                Token::TAB_ACTIVE_TEXT_ADAPTIVE,
                170u16,
                "TAB_ACTIVE_TEXT_ADAPTIVE",
            ),
            (
                Token::TAB_ACTIVE_FILL_ACCENT_SOFT,
                171u16,
                "TAB_ACTIVE_FILL_ACCENT_SOFT",
            ),
            (
                Token::TAB_ACTIVE_BORDER_ACCENT_SOFT,
                172u16,
                "TAB_ACTIVE_BORDER_ACCENT_SOFT",
            ),
        ];

        assert_eq!(FLOATING_GLASS_TOKENS.len(), expected.len());
        let mut seen_names = std::collections::BTreeSet::new();
        for tok in TOKENS {
            seen_names.insert(tok.name().expect("standard token name"));
        }
        for (idx, (tok, raw, name)) in expected.into_iter().enumerate() {
            assert_eq!(FLOATING_GLASS_TOKENS[idx], tok);
            assert_eq!(tok.raw(), raw);
            assert_eq!(Token::new(raw), tok);
            assert_eq!(tok.name(), Some(name));
            assert!(
                (raw as usize) >= FRAMEWORK_RESERVED_START
                    && (raw as usize) <= FRAMEWORK_RESERVED_END
            );
            assert!(!tok.is_custom());
            assert_eq!(tok.custom_offset(), None);
            assert!(seen_names.insert(name));
        }
        assert_eq!(Token::new(173).name(), None);
    }
}
