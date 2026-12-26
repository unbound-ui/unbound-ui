// lang-allow: live preview text specimens; CJK sample text is the data

use crate::demo_i18n::DemoLocaleExt as _;
use accesskit::Role;
use unbound_math::Rect;
use unbound_text::{
    BlendSpace, CapabilityStatus, DistanceFieldMode, EmojiBackend, EmojiPresentation, EmojiSource,
    LayerMode, LineBreakMode, PhaseMode, RasterBackend, TextCapabilities, TextRenderReport,
    TextRenderSettings, TextShaper,
};

use super::{DemoCtx, DemoKind, ExampleDef, PageInfo};
use crate::canvas::{AlignX, AlignY};

pub const GROUP_PART_BASE: u16 = 10;
pub const STATUS_BAR_PART: u16 = 20;
pub const STATUS_FALLBACK_CELL_PART: u16 = 21;
pub const STATUS_FALLBACK_TOOLTIP_PART: u16 = 22;
pub const FONT_FAMILY_PART_BASE: u16 = 100;
pub const FONT_FAMILY_TRIGGER_PART: u16 = 109;
pub const FONT_WEIGHT_PART_BASE: u16 = 110;
pub const FONT_WEIGHT_TRIGGER_PART: u16 = 119;
pub const FONT_SIZE_PART_BASE: u16 = 120;
pub const FONT_ITALIC_PART: u16 = 130;

pub const FONT_FAMILY_OPTIONS: &[(&str, Option<&str>)] = &[
    ("Default", None),
    ("Segoe UI", Some("Segoe UI")),
    ("Cascadia", Some("Cascadia Mono")),
    ("Arial", Some("Arial")),
];

pub const FONT_WEIGHT_OPTIONS: &[(&str, u16)] = &[
    ("Regular 400", 400),
    ("Medium 500", 500),
    ("SemiBold 600", 600),
    ("Bold 700", 700),
];

pub const FONT_SIZE_OPTIONS: &[(&str, f32)] = &[
    ("12px", 12.0),
    ("14px", 14.0),
    ("18px", 18.0),
    ("24px", 24.0),
];

pub const PHASE_PART_BASE: u16 = 30;

pub const PART_BACKEND_DW: u16 = 40;
pub const PART_BACKEND_COSMIC: u16 = 41;

pub struct PhaseOptionDef {
    pub mode: unbound_text::PhaseMode,
    pub key: TextFeatureKey,
    pub label: &'static str,
    pub description: &'static str,
}

pub const PHASE_OPTIONS: [PhaseOptionDef; 3] = [
    PhaseOptionDef {
        mode: unbound_text::PhaseMode::Eight,
        key: TextFeatureKey::PhaseEight,
        label: "8 Phases",
        description: "1/8 px subpixel precision (recommended)",
    },
    PhaseOptionDef {
        mode: unbound_text::PhaseMode::Four,
        key: TextFeatureKey::PhaseFour,
        label: "4 Phases",
        description: "1/4 px subpixel precision",
    },
    PhaseOptionDef {
        mode: unbound_text::PhaseMode::One,
        key: TextFeatureKey::PhaseOne,
        label: "1 Phase",
        description: "Pixel-snapped (phase 0 only)",
    },
];

pub const PART_DF_OFF: u16 = 50;
pub const PART_DF_SDF: u16 = 51;
pub const PART_DF_MTSDF: u16 = 52;

pub const PART_COMP_SRGB: u16 = 60;
pub const PART_COMP_LINEAR: u16 = 61;
pub const PART_COMP_LAYER_DIRECT: u16 = 62;
pub const PART_COMP_LAYER_ISOLATED: u16 = 63;

pub const PART_SHAPER_COSMIC: u16 = 201;
pub const PART_SHAPER_NATIVE: u16 = 202;

pub const PART_LINEBREAK_WORD: u16 = 211;
pub const PART_LINEBREAK_ANYWHERE: u16 = 212;
pub const PART_LINEBREAK_NONE: u16 = 213;

pub const PART_BIDI_ON: u16 = 221;
pub const PART_BIDI_OFF: u16 = 222;

pub const PART_LIGATURES_ON: u16 = 231;
pub const PART_LIGATURES_OFF: u16 = 232;

pub const PART_LETTER_SPACING_0: u16 = 241;
pub const PART_LETTER_SPACING_1: u16 = 242;
pub const PART_LETTER_SPACING_2: u16 = 243;

pub const PART_LINE_HEIGHT_AUTO: u16 = 251;
pub const PART_LINE_HEIGHT_20: u16 = 252;
pub const PART_LINE_HEIGHT_28: u16 = 253;

pub const PART_EMOJI_PRES_COLOR: u16 = 301;
pub const PART_EMOJI_PRES_MONO: u16 = 302;
pub const PART_EMOJI_BACKEND_FOLLOW: u16 = 310;
pub const PART_EMOJI_BACKEND_DW: u16 = 311;
pub const PART_EMOJI_BACKEND_COSMIC: u16 = 312;
pub const PART_EMOJI_SOURCE_SYSTEM: u16 = 320;
pub const PART_EMOJI_SOURCE_BUILTIN: u16 = 321;
pub const PART_EMOJI_SOURCE_GRID: u16 = 322;

pub const PART_PRESET_BASE: u16 = 400;
pub const PART_PRESET_WINUI: u16 = 401;
pub const PART_PRESET_CROSS_PLATFORM: u16 = 402;
pub const PART_PRESET_PIXEL: u16 = 403;
pub const PART_PRESET_CUSTOM: u16 = 404;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TextConsoleGroup {
    Font = 0,
    Typography = 1,
    Pixel = 2,
    DistanceField = 3,
    Composition = 4,
    Emoji = 5,
}

impl TextConsoleGroup {
    pub const ALL: [TextConsoleGroup; 6] = [
        Self::Font,
        Self::Typography,
        Self::Pixel,
        Self::DistanceField,
        Self::Composition,
        Self::Emoji,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Font => "Font & Style",
            Self::Typography => "Typography",
            Self::Pixel => "Pixel & Phase",
            Self::DistanceField => "Distance Field",
            Self::Composition => "Composition",
            Self::Emoji => "Emoji",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Font => "Preview font family, weight, size and slant",
            Self::Typography => "Shaper backend, line breaking, BiDi and ligatures",
            Self::Pixel => "Rasterizer backend, subpixel phases and hinting",
            Self::DistanceField => "Signed distance field and pipeline mode",
            Self::Composition => "Blending space and render layers",
            Self::Emoji => "Presentation mode, backend and color palettes",
        }
    }

    #[must_use]
    pub const fn localized_label(self, locale: unbound_app::Locale) -> &'static str {
        if !locale.is_zh() {
            return self.label();
        }
        match self {
            Self::Font => "字体与样式",
            Self::Typography => "排版与塑形",
            Self::Pixel => "像素与亚像素相位",
            Self::DistanceField => "距离场 (SDF / MTSDF)",
            Self::Composition => "色彩空间与合成",
            Self::Emoji => "Emoji 渲染",
        }
    }

    #[must_use]
    pub const fn localized_description(self, locale: unbound_app::Locale) -> &'static str {
        if !locale.is_zh() {
            return self.description();
        }
        match self {
            Self::Font => "预览字体族、字重、字号与斜体",
            Self::Typography => "塑形器后端、断行、BiDi 与连字",
            Self::Pixel => "DirectWrite / Swash 光栅器、亚像素相位与微调",
            Self::DistanceField => "有向距离场与管线模式",
            Self::Composition => "混合色彩空间与渲染图层模式",
            Self::Emoji => "Emoji 呈现模式、后端与调色板",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextRenderPreset {
    #[default]
    WinuiNative,
    CrossPlatform,
    Pixel,
    Custom,
}

impl TextRenderPreset {
    pub const ALL: [TextRenderPreset; 4] = [
        Self::WinuiNative,
        Self::CrossPlatform,
        Self::Pixel,
        Self::Custom,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WinuiNative => "WinUI Native",
            Self::CrossPlatform => "Cross-Platform",
            Self::Pixel => "Pixel Style",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRenderPageState {
    pub preset: TextRenderPreset,
    pub group_expanded: [bool; 6],
    pub fallback_details_expanded: bool,
    pub family_dropdown_open: bool,
    pub weight_dropdown_open: bool,
    pub settings: TextRenderSettings,
    pub report: TextRenderReport,
}

thread_local! {
    static CUSTOM_PERSISTENCE_PATH: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

impl Default for TextRenderPageState {
    fn default() -> Self {
        Self::fresh_default()
    }
}

impl TextRenderPageState {
    #[must_use]
    pub fn fresh_default() -> Self {
        Self {
            preset: TextRenderPreset::WinuiNative,
            group_expanded: [true; 6],
            fallback_details_expanded: false,
            family_dropdown_open: false,
            weight_dropdown_open: false,
            settings: TextRenderSettings::default(),
            report: TextRenderReport::default(),
        }
    }

    pub fn set_thread_persistence_path(path: Option<std::path::PathBuf>) {
        CUSTOM_PERSISTENCE_PATH.with(|p| {
            *p.borrow_mut() = path;
        });
    }
    pub fn toggle_group(&mut self, index: usize) {
        if index < self.group_expanded.len() {
            self.group_expanded[index] = !self.group_expanded[index];
            if index == TextConsoleGroup::Font as usize && !self.group_expanded[index] {
                self.family_dropdown_open = false;
                self.weight_dropdown_open = false;
            }
            self.persist();
        }
    }

    pub fn toggle_fallback_details(&mut self) {
        self.fallback_details_expanded = !self.fallback_details_expanded;
        self.persist();
    }

    pub fn set_family(&mut self, family: Option<String>) {
        self.settings.family = family;
        self.mark_custom();
        self.persist();
    }

    pub fn set_weight(&mut self, weight: u16) {
        self.settings.weight = weight;
        self.mark_custom();
        self.persist();
    }

    pub fn set_size(&mut self, size: f32) {
        self.settings.size = size;
        self.mark_custom();
        self.persist();
    }

    pub fn toggle_italic(&mut self) {
        self.settings.italic = !self.settings.italic;
        self.mark_custom();
        self.persist();
    }

    pub fn mark_custom(&mut self) {
        self.preset = TextRenderPreset::Custom;
    }

    pub fn apply_preset(&mut self, preset: TextRenderPreset, caps: &TextCapabilities) {
        self.preset = preset;
        match preset {
            TextRenderPreset::WinuiNative => {
                let raster_backend = if caps.directwrite.is_available() {
                    RasterBackend::DirectWrite
                } else {
                    RasterBackend::Cosmic
                };
                self.settings.raster_backend = raster_backend;
                self.settings.phase_mode = PhaseMode::Eight;
                self.settings.distance_field = DistanceFieldMode::Off;
                self.settings.use_sdf = false;
                self.settings.blend_space = BlendSpace::Srgb;
                self.settings.layer_mode = LayerMode::Direct;
                self.settings.emoji_presentation = EmojiPresentation::Color;
                self.settings.emoji_backend = EmojiBackend::Follow;
                self.settings.shaper = TextShaper::Cosmic;
                self.settings.line_break = LineBreakMode::Word;
                self.settings.bidi = true;
                self.settings.ligatures = true;
                self.settings.letter_spacing = 0.0;
                self.settings.line_height = 0.0;
                self.settings.family = Some("Segoe UI".to_string());
                self.settings.weight = 400;
                self.settings.size = 14.0;
                self.settings.italic = false;
            }
            TextRenderPreset::CrossPlatform => {
                self.settings.raster_backend = RasterBackend::Cosmic;
                self.settings.phase_mode = PhaseMode::Eight;
                self.settings.distance_field = DistanceFieldMode::Off;
                self.settings.use_sdf = false;
                self.settings.blend_space = BlendSpace::Linear;
                self.settings.layer_mode = LayerMode::Isolated;
                self.settings.emoji_presentation = EmojiPresentation::Color;
                self.settings.emoji_backend = EmojiBackend::Cosmic;
                self.settings.shaper = TextShaper::Cosmic;
                self.settings.line_break = LineBreakMode::Word;
                self.settings.bidi = true;
                self.settings.ligatures = true;
                self.settings.letter_spacing = 0.0;
                self.settings.line_height = 0.0;
                self.settings.family = None;
                self.settings.weight = 400;
                self.settings.size = 14.0;
                self.settings.italic = false;
            }
            TextRenderPreset::Pixel => {
                self.settings.raster_backend = RasterBackend::Cosmic;
                self.settings.phase_mode = PhaseMode::One;
                self.settings.distance_field = DistanceFieldMode::Off;
                self.settings.use_sdf = false;
                self.settings.blend_space = BlendSpace::Srgb;
                self.settings.layer_mode = LayerMode::Direct;
                self.settings.emoji_presentation = EmojiPresentation::Mono;
                self.settings.emoji_backend = EmojiBackend::Cosmic;
                self.settings.shaper = TextShaper::Cosmic;
                self.settings.line_break = LineBreakMode::Word;
                self.settings.bidi = true;
                self.settings.ligatures = false;
                self.settings.letter_spacing = 0.0;
                self.settings.line_height = 0.0;
                self.settings.family = Some("Cascadia Mono".to_string());
                self.settings.weight = 400;
                self.settings.size = 14.0;
                self.settings.italic = false;
            }
            TextRenderPreset::Custom => {}
        }
        self.persist();
    }

    #[must_use]
    pub fn serialize_to_string(&self) -> String {
        let groups = self
            .group_expanded
            .iter()
            .map(|&b| if b { '1' } else { '0' })
            .collect::<String>();
        format!(
            "preset={:?}\ngroups={}\nfallback={}\nbackend={:?}\nphase={:?}\nsdf={}\nblend={:?}\nlayer={:?}\nemoji_pres={:?}\nemoji_be={:?}\nemoji_src={:?}\nshaper={:?}\nlinebreak={:?}\nbidi={}\nligatures={}\nspacing={}\nline_h={}\nsize={}\nweight={}\nitalic={}\n",
            self.preset,
            groups,
            self.fallback_details_expanded,
            self.settings.raster_backend,
            self.settings.phase_mode,
            self.settings.distance_field != DistanceFieldMode::Off || self.settings.use_sdf,
            self.settings.blend_space,
            self.settings.layer_mode,
            self.settings.emoji_presentation,
            self.settings.emoji_backend,
            self.settings.emoji_source,
            self.settings.shaper,
            self.settings.line_break,
            self.settings.bidi,
            self.settings.ligatures,
            self.settings.letter_spacing,
            self.settings.line_height,
            self.settings.size,
            self.settings.weight,
            self.settings.italic,
        )
    }

    #[must_use]
    pub fn deserialize_from_str(s: &str) -> Option<Self> {
        let mut state = Self {
            preset: TextRenderPreset::WinuiNative,
            group_expanded: [true; 6],
            fallback_details_expanded: false,
            family_dropdown_open: false,
            weight_dropdown_open: false,
            settings: TextRenderSettings::default(),
            report: TextRenderReport::default(),
        };

        for line in s.lines() {
            let (k, v) = line.split_once('=')?;
            match k.trim() {
                "preset" => {
                    state.preset = match v.trim() {
                        "WinuiNative" => TextRenderPreset::WinuiNative,
                        "CrossPlatform" => TextRenderPreset::CrossPlatform,
                        "Pixel" => TextRenderPreset::Pixel,
                        _ => TextRenderPreset::Custom,
                    };
                }
                "groups" => {
                    for (i, ch) in v.trim().chars().take(6).enumerate() {
                        state.group_expanded[i] = ch == '1';
                    }
                }
                "fallback" => {
                    state.fallback_details_expanded = v.trim() == "true";
                }
                "backend" => {
                    if v.trim().contains("DirectWrite") {
                        state.settings.raster_backend = RasterBackend::DirectWrite;
                    } else {
                        state.settings.raster_backend = RasterBackend::Cosmic;
                    }
                }
                "phase" => {
                    state.settings.phase_mode = if v.trim().contains("Four") {
                        PhaseMode::Four
                    } else if v.trim().contains("One") {
                        PhaseMode::One
                    } else {
                        PhaseMode::Eight
                    };
                }
                "sdf" => {
                    let on = v.trim() == "true";
                    state.settings.use_sdf = on;
                    state.settings.distance_field = if on {
                        DistanceFieldMode::Sdf
                    } else {
                        DistanceFieldMode::Off
                    };
                }
                "blend" => {
                    state.settings.blend_space = if v.trim().contains("Linear") {
                        BlendSpace::Linear
                    } else {
                        BlendSpace::Srgb
                    };
                }
                "layer" => {
                    state.settings.layer_mode = if v.trim().contains("Isolated") {
                        LayerMode::Isolated
                    } else {
                        LayerMode::Direct
                    };
                }
                "emoji_pres" => {
                    state.settings.emoji_presentation = if v.trim().contains("Mono") {
                        EmojiPresentation::Mono
                    } else {
                        EmojiPresentation::Color
                    };
                }
                "emoji_be" => {
                    state.settings.emoji_backend = if v.trim().contains("DirectWrite") {
                        EmojiBackend::DirectWrite
                    } else if v.trim().contains("Cosmic") {
                        EmojiBackend::Cosmic
                    } else {
                        EmojiBackend::Follow
                    };
                }
                "emoji_src" => {
                    state.settings.emoji_source = if v.trim().contains("Builtin") {
                        EmojiSource::Builtin
                    } else if v.trim().contains("Grid") {
                        EmojiSource::Grid
                    } else {
                        EmojiSource::System
                    };
                }
                "shaper" => {
                    state.settings.shaper = TextShaper::Cosmic;
                }
                "linebreak" => {
                    state.settings.line_break = if v.trim().contains("Anywhere") {
                        LineBreakMode::Anywhere
                    } else if v.trim().contains("None") {
                        LineBreakMode::None
                    } else {
                        LineBreakMode::Word
                    };
                }
                "bidi" => {
                    state.settings.bidi = v.trim() == "true";
                }
                "ligatures" => {
                    state.settings.ligatures = v.trim() == "true";
                }
                "spacing" => {
                    if let Ok(val) = v.trim().parse::<f32>() {
                        state.settings.letter_spacing = val;
                    }
                }
                "line_h" => {
                    if let Ok(val) = v.trim().parse::<f32>() {
                        state.settings.line_height = val;
                    }
                }
                "size" => {
                    if let Ok(val) = v.trim().parse::<f32>() {
                        state.settings.size = val;
                    }
                }
                "weight" => {
                    if let Ok(val) = v.trim().parse::<u16>() {
                        state.settings.weight = val;
                    }
                }
                "italic" => {
                    state.settings.italic = v.trim() == "true";
                }
                _ => {}
            }
        }

        Some(state)
    }

    pub fn persist(&self) {
        let path = Self::persistence_path();
        let _ = std::fs::write(path, self.serialize_to_string());
    }

    #[must_use]
    pub fn try_restore() -> Option<Self> {
        let path = Self::persistence_path();
        let content = std::fs::read_to_string(path).ok()?;
        Self::deserialize_from_str(&content)
    }

    #[must_use]
    pub fn persistence_path() -> std::path::PathBuf {
        CUSTOM_PERSISTENCE_PATH.with(|p| {
            if let Some(custom) = p.borrow().as_ref() {
                return custom.clone();
            }
            std::env::temp_dir().join("unbound_showcase_text_render_state.txt")
        })
    }

    pub fn clear_persisted() {
        let _ = std::fs::remove_file(Self::persistence_path());
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TextFeatureKey {
    FontFamily,
    FontWeight,
    FontSize,
    FontItalic,
    BackendDirectWrite,
    BackendCosmic,
    PhaseEight,
    PhaseFour,
    PhaseOne,
    DistanceFieldOff,
    DistanceFieldSdf,
    DistanceFieldMtsdf,
    Hinting,
    SubpixelAntialiasing,
    EmojiSourceSystem,
    EmojiSourceBuiltin,
    EmojiSourceGrid,
    EmojiPresentationColor,
    EmojiPresentationMono,
    EmojiBackendFollow,
    EmojiBackendDirectWrite,
    EmojiBackendCosmic,
    EmojiPalette,
    ShaperCosmic,
    ShaperNative,
    CompositionSrgb,
    CompositionLinear,
    CompositionLayerDirect,
    CompositionLayerIsolated,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FeatureResolution {
    pub disabled: bool,
    pub reason: Option<&'static str>,
}

impl FeatureResolution {
    pub const AVAILABLE: Self = Self {
        disabled: false,
        reason: None,
    };

    #[must_use]
    pub const fn disabled(reason: &'static str) -> Self {
        Self {
            disabled: true,
            reason: Some(reason),
        }
    }
}

pub struct FeatureRule {
    pub key: TextFeatureKey,
    pub query_capability: fn(&TextCapabilities) -> CapabilityStatus,
    pub check_constraint:
        Option<fn(&TextCapabilities, &TextRenderSettings) -> Option<&'static str>>,
}

pub const FEATURE_RULES: &[FeatureRule] = &[
    FeatureRule {
        key: TextFeatureKey::FontFamily,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::FontWeight,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::FontSize,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::FontItalic,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::BackendDirectWrite,
        query_capability: |caps| caps.directwrite,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::BackendCosmic,
        query_capability: |caps| caps.cosmic,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::PhaseEight,
        query_capability: |caps| caps.subpixel_phase_8,
        check_constraint: Some(|_, settings| {
            if settings.use_sdf || settings.distance_field != DistanceFieldMode::Off {
                Some("Phase locked to 1 when distance field is active")
            } else {
                None
            }
        }),
    },
    FeatureRule {
        key: TextFeatureKey::PhaseFour,
        query_capability: |caps| caps.subpixel_phase_4,
        check_constraint: Some(|_, settings| {
            if settings.use_sdf || settings.distance_field != DistanceFieldMode::Off {
                Some("Phase locked to 1 when distance field is active")
            } else {
                None
            }
        }),
    },
    FeatureRule {
        key: TextFeatureKey::PhaseOne,
        query_capability: |caps| caps.subpixel_phase_1,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::DistanceFieldOff,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::DistanceFieldSdf,
        query_capability: |caps| caps.sdf,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::DistanceFieldMtsdf,
        query_capability: |caps| caps.mtsdf,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::Hinting,
        query_capability: |caps| caps.hinting,
        check_constraint: Some(|_, settings| {
            if settings.phase_mode.phases() > 1 {
                Some("Hinting conflicts with subpixel phase quantization")
            } else {
                None
            }
        }),
    },
    FeatureRule {
        key: TextFeatureKey::SubpixelAntialiasing,
        query_capability: |caps| caps.subpixel_antialiasing,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::EmojiSourceSystem,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::EmojiSourceBuiltin,
        query_capability: |_| CapabilityStatus::Unavailable("Bundled fonts not implemented"),
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::EmojiSourceGrid,
        query_capability: |_| CapabilityStatus::Unavailable("Grid atlas fonts not implemented"),
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::EmojiPresentationColor,
        query_capability: |caps| caps.color_glyphs,
        check_constraint: Some(|caps, settings| {
            if settings.emoji_backend == unbound_text::EmojiBackend::DirectWrite {
                caps.color_directwrite.reason()
            } else {
                None
            }
        }),
    },
    FeatureRule {
        key: TextFeatureKey::EmojiPresentationMono,
        query_capability: |caps| caps.mono_fallback,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::EmojiBackendFollow,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::EmojiBackendDirectWrite,
        query_capability: |caps| caps.directwrite,
        check_constraint: Some(|caps, settings| {
            if settings.emoji_presentation == unbound_text::EmojiPresentation::Color {
                caps.color_directwrite.reason()
            } else {
                caps.mono_directwrite.reason()
            }
        }),
    },
    FeatureRule {
        key: TextFeatureKey::EmojiBackendCosmic,
        query_capability: |caps| caps.cosmic,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::EmojiPalette,
        query_capability: |caps| caps.color_palettes,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::ShaperCosmic,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::ShaperNative,
        query_capability: |_| {
            CapabilityStatus::Unavailable("Native and simple shapers not implemented")
        },
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::CompositionSrgb,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::CompositionLinear,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::CompositionLayerDirect,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
    FeatureRule {
        key: TextFeatureKey::CompositionLayerIsolated,
        query_capability: |_| CapabilityStatus::Available,
        check_constraint: None,
    },
];

#[must_use]
pub fn resolve_feature(
    key: TextFeatureKey,
    caps: &TextCapabilities,
    settings: &TextRenderSettings,
) -> FeatureResolution {
    let rule = FEATURE_RULES.iter().find(|r| r.key == key);
    let Some(rule) = rule else {
        return FeatureResolution::AVAILABLE;
    };

    let cap_status = (rule.query_capability)(caps);
    match cap_status {
        CapabilityStatus::Unavailable(reason) => return FeatureResolution::disabled(reason),
        CapabilityStatus::NotCompiled => {
            return FeatureResolution::disabled("Feature not included in this build");
        }
        CapabilityStatus::Available => {}
    }

    if let Some(check_constraint) = rule.check_constraint {
        if let Some(reason) = check_constraint(caps, settings) {
            return FeatureResolution::disabled(reason);
        }
    }

    FeatureResolution::AVAILABLE
}

#[must_use]
pub fn feature_hint(
    key: TextFeatureKey,
    caps: &TextCapabilities,
    settings: &TextRenderSettings,
) -> Option<&'static str> {
    let color = settings.emoji_presentation == unbound_text::EmojiPresentation::Color;
    let directwrite = settings.emoji_backend == unbound_text::EmojiBackend::DirectWrite;
    let color_layers = caps.color_directwrite.is_available();
    match key {
        TextFeatureKey::EmojiPresentationColor if color_layers && directwrite => {
            Some("Color layers composited per cluster, phase locked to 0, per-cluster fallback")
        }
        TextFeatureKey::EmojiBackendDirectWrite if color_layers && color => {
            Some("DirectWrite layer traversal: one quad per cluster, phase 0, per-cluster fallback")
        }
        TextFeatureKey::EmojiPalette => {
            Some("Palette index is passed through; source fonts ship a single palette")
        }
        _ => None,
    }
}

pub const TEXT_RENDER_INFO: PageInfo = PageInfo {
    title: "Text Rendering Pipeline & Rasterizer Console",
    short: "Text Render",
    description: "Interactive text rasterization, subpixel phase quantization, distance field generation and emoji pipeline inspection console.",
    crates: &["unbound-text", "unbound-app", "unbound-platform"],
    keywords: "text render directwrite swash cosmic sdf mtsdf phase subpixel emoji glyph rasterizer",
};

pub const TEXT_RENDER_EXAMPLES: &[ExampleDef] = &[ExampleDef::new(
    "Text Render Pipeline Console",
    "Toggle rasterizer backends, subpixel phase modes and distance field settings. The status bar displays effective values resolved by the host.",
    &["unbound-text", "unbound-app"],
    r#"let settings = TextRenderSettings::default();
let report = TextRenderReport::default();
let resolution = resolve_feature(TextFeatureKey::BackendDirectWrite, &capabilities, &settings);"#,
    "Every collapsible group header publishes the Button role, an accessible name and the expanded state; the status bar is accessible and reports effective values.",
    &[],
    DemoKind::TextRender,
)
.with_height(840.0)];

pub fn text_render(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let state = &ctx.state.text_render;

    let status_bar_h = 48.0;
    let status_bar_margin = 8.0;
    let main_h = (rect.size.y - status_bar_h - status_bar_margin).max(100.0);

    let column_gap = 12.0;
    let left_w = (rect.size.x * 0.44).clamp(260.0, 420.0);
    let right_w = (rect.size.x - left_w - column_gap).max(200.0);

    let left_rect = Rect::new(rect.origin.x, rect.origin.y, left_w, main_h);
    let right_rect = Rect::new(
        rect.origin.x + left_w + column_gap,
        rect.origin.y,
        right_w,
        main_h,
    );
    let status_bar_rect = Rect::new(
        rect.origin.x,
        rect.origin.y + rect.size.y - status_bar_h,
        rect.size.x,
        status_bar_h,
    );

    let font_dropdown_anchors = draw_groups_panel(ctx, left_rect, state);

    draw_preview_panel(ctx, right_rect, &state.settings);

    draw_status_bar(
        ctx,
        status_bar_rect,
        &state.report,
        state.fallback_details_expanded,
    );

    if let Some((family_anchor, weight_anchor)) = font_dropdown_anchors {
        let page_idx = super::PageId::TextRender.index() as u8;
        if state.family_dropdown_open {
            let selected_family = FONT_FAMILY_OPTIONS
                .iter()
                .position(|(_, opt)| *opt == state.settings.family.as_deref())
                .unwrap_or(0);
            let options: Vec<(&str, crate::target::Target)> = FONT_FAMILY_OPTIONS
                .iter()
                .enumerate()
                .map(|(i, (lbl, _))| {
                    (
                        *lbl,
                        crate::target::Target::Demo(page_idx, 0, FONT_FAMILY_PART_BASE + i as u16),
                    )
                })
                .collect();
            let panel = font_dropdown_panel_rect(family_anchor, options.len(), rect);
            crate::widgets::dropdown_menu(ctx.canvas, panel, &options, selected_family);
        } else if state.weight_dropdown_open {
            let selected_weight = FONT_WEIGHT_OPTIONS
                .iter()
                .position(|(_, w)| *w == state.settings.weight)
                .unwrap_or(0);
            let options: Vec<(&str, crate::target::Target)> = FONT_WEIGHT_OPTIONS
                .iter()
                .enumerate()
                .map(|(i, (lbl, _))| {
                    (
                        *lbl,
                        crate::target::Target::Demo(page_idx, 0, FONT_WEIGHT_PART_BASE + i as u16),
                    )
                })
                .collect();
            let panel = font_dropdown_panel_rect(weight_anchor, options.len(), rect);
            crate::widgets::dropdown_menu(ctx.canvas, panel, &options, selected_weight);
        }
    }
}

fn font_dropdown_panel_rect(anchor: Rect, count: usize, bounds: Rect) -> Rect {
    let row_h = crate::widgets::MENU_ROW_HEIGHT;
    let menu_w = anchor.size.x.max(150.0);
    let menu_h = count as f32 * row_h + 8.0;
    let x = anchor
        .origin
        .x
        .max(bounds.origin.x + 4.0)
        .min((bounds.max().x - menu_w - 4.0).max(bounds.origin.x + 4.0));
    let below_y = anchor.max().y + 4.0;
    let y = if below_y + menu_h <= bounds.max().y - 4.0 {
        below_y
    } else {
        (anchor.origin.y - menu_h - 4.0).max(bounds.origin.y + 4.0)
    };
    Rect::new(x, y, menu_w, menu_h)
}

fn draw_groups_panel(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    state: &TextRenderPageState,
) -> Option<(Rect, Rect)> {
    let palette = *ctx.canvas.palette;
    let header_h = 28.0;
    let item_gap = 6.0;
    let mut current_y = rect.origin.y;
    let mut font_dropdown_anchors: Option<(Rect, Rect)> = None;

    let preset_h = 26.0;
    let preset_rect = Rect::new(rect.origin.x, current_y, rect.size.x, preset_h);
    draw_preset_bar(ctx, preset_rect, state);
    current_y += preset_h + item_gap;

    for (index, group) in TextConsoleGroup::ALL.iter().enumerate() {
        let is_expanded = state.group_expanded[index];
        let part = GROUP_PART_BASE + index as u16;

        let content_h = if is_expanded {
            match group {
                TextConsoleGroup::Font => 92.0,
                TextConsoleGroup::Typography => 176.0,
                TextConsoleGroup::Pixel => 58.0,
                TextConsoleGroup::DistanceField => 58.0,
                TextConsoleGroup::Composition => 68.0,
                TextConsoleGroup::Emoji => 78.0,
            }
        } else {
            0.0
        };
        let total_group_h = header_h + content_h;

        let header_rect = Rect::new(rect.origin.x, current_y, rect.size.x, header_h);
        ctx.canvas.rect(
            header_rect,
            4.0,
            palette.card_bg,
            palette.card_border,
            1.0,
            0.0,
        );

        let locale = ctx.state.locale;
        let arrow = if is_expanded { "v" } else { ">" };
        let group_title = group.localized_label(locale);
        let group_desc = group.localized_description(locale);
        let header_title = format!("{}  {}", arrow, group_title);

        ctx.canvas.text(
            &header_title,
            Rect::new(
                header_rect.origin.x + 8.0,
                header_rect.origin.y,
                header_rect.size.x - 16.0,
                header_h,
            ),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );

        let a11y_label = format!(
            "{}: {} — {}",
            locale.demo_pick("Group", "分组"),
            group_title,
            group_desc
        );
        ctx.control_expandable(
            part,
            header_rect,
            Role::Button,
            &a11y_label,
            false,
            is_expanded,
        );

        if is_expanded {
            let content_rect = Rect::new(
                rect.origin.x + 8.0,
                current_y + header_h,
                rect.size.x - 16.0,
                content_h - 4.0,
            );
            if *group == TextConsoleGroup::Font {
                font_dropdown_anchors = Some(draw_font_controls(ctx, content_rect, state));
            } else if *group == TextConsoleGroup::Typography {
                draw_typography_group(ctx, content_rect, state);
            } else if *group == TextConsoleGroup::Pixel {
                ctx.canvas.rect(
                    content_rect,
                    4.0,
                    palette.card_border,
                    palette.card_border,
                    0.5,
                    0.0,
                );
                draw_pixel_group_content(ctx, content_rect, state);
            } else if *group == TextConsoleGroup::DistanceField {
                ctx.canvas.rect(
                    content_rect,
                    4.0,
                    palette.card_border,
                    palette.card_border,
                    0.5,
                    0.0,
                );
                draw_distance_field_controls(ctx, content_rect, state);
            } else if *group == TextConsoleGroup::Composition {
                ctx.canvas.rect(
                    content_rect,
                    4.0,
                    palette.card_border,
                    palette.card_border,
                    0.5,
                    0.0,
                );
                draw_composition_controls(ctx, content_rect, state);
            } else if *group == TextConsoleGroup::Emoji {
                ctx.canvas.rect(
                    content_rect,
                    4.0,
                    palette.card_border,
                    palette.card_border,
                    0.5,
                    0.0,
                );
                draw_emoji_controls(ctx, content_rect, state);
            } else {
                ctx.canvas.rect(
                    content_rect,
                    4.0,
                    palette.card_border,
                    palette.card_border,
                    0.5,
                    0.0,
                );
                ctx.canvas.text(
                    group.description(),
                    Rect::new(
                        content_rect.origin.x + 6.0,
                        content_rect.origin.y,
                        content_rect.size.x - 12.0,
                        content_rect.size.y,
                    ),
                    12.0,
                    palette.text_muted,
                    AlignX::Start,
                    AlignY::Center,
                );
            }
        }

        current_y += total_group_h + item_gap;
    }
    font_dropdown_anchors
}

fn draw_preset_bar(ctx: &mut DemoCtx<'_, '_>, rect: Rect, state: &TextRenderPageState) {
    let palette = *ctx.canvas.palette;
    ctx.canvas
        .rect(rect, 4.0, palette.surface, palette.card_border, 0.5, 0.0);

    let padding = 4.0;
    let label_w = 48.0;
    let label_rect = Rect::new(rect.origin.x + padding, rect.origin.y, label_w, rect.size.y);
    let locale = ctx.state.locale;
    ctx.canvas.text(
        locale.demo_pick("Preset:", "预设："),
        label_rect,
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let presets_x = rect.origin.x + padding + label_w;
    let presets_w = (rect.size.x - padding * 2.0 - label_w).max(20.0);
    let items = [
        (
            locale.demo_pick("WinUI", "WinUI 原生"),
            PART_PRESET_WINUI,
            TextRenderPreset::WinuiNative,
        ),
        (
            locale.demo_pick("Consistent", "跨平台一致"),
            PART_PRESET_CROSS_PLATFORM,
            TextRenderPreset::CrossPlatform,
        ),
        (
            locale.demo_pick("Pixel", "像素风"),
            PART_PRESET_PIXEL,
            TextRenderPreset::Pixel,
        ),
        (
            locale.demo_pick("Custom", "自定义"),
            PART_PRESET_CUSTOM,
            TextRenderPreset::Custom,
        ),
    ];
    let selected_idx = items
        .iter()
        .position(|(_, _, preset)| state.preset == *preset)
        .unwrap_or(0);
    let a11y_labels: Vec<String> = items
        .iter()
        .map(|(label, _, preset)| {
            format!("Preset: {} (Selected: {})", label, state.preset == *preset)
        })
        .collect();
    let slots: Vec<crate::widgets::SegmentedSlot<'_>> = items
        .iter()
        .zip(a11y_labels.iter())
        .map(|((label, part, _), a11y)| {
            let mut slot = crate::widgets::SegmentedSlot::new(ctx.part(*part), label);
            slot.a11y_label = Some(a11y.as_str());
            slot.a11y_role = Some(Role::RadioButton);
            slot
        })
        .collect();
    let seg_rect = Rect::new(presets_x, rect.origin.y + 3.0, presets_w, rect.size.y - 6.0);
    crate::widgets::segmented_slots(ctx.canvas, seg_rect, &slots, selected_idx, 10.0, None);
}

fn draw_font_controls(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    state: &TextRenderPageState,
) -> (Rect, Rect) {
    let palette = *ctx.canvas.palette;
    ctx.canvas
        .rect(rect, 4.0, palette.card_bg, palette.card_border, 0.5, 0.0);

    let caps = TextCapabilities::probe();
    let size_res = resolve_feature(TextFeatureKey::FontSize, &caps, &state.settings);
    let italic_res = resolve_feature(TextFeatureKey::FontItalic, &caps, &state.settings);

    let pad_x = 8.0;
    let pad_y = 6.0;
    let inner_w = rect.size.x - pad_x * 2.0;
    let col_gap = 8.0;
    let col_w = ((inner_w - col_gap) * 0.5).max(40.0);

    let locale = ctx.state.locale;
    let row1_y = rect.origin.y + pad_y;
    ctx.canvas.text(
        locale.demo_pick("Family", "字体族"),
        Rect::new(rect.origin.x + pad_x, row1_y, col_w, 10.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    ctx.canvas.text(
        locale.demo_pick("Weight", "字重"),
        Rect::new(rect.origin.x + pad_x + col_w + col_gap, row1_y, col_w, 10.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let family_rect = Rect::new(rect.origin.x + pad_x, row1_y + 12.0, col_w, 26.0);
    let selected_family = FONT_FAMILY_OPTIONS
        .iter()
        .position(|(_, opt)| *opt == state.settings.family.as_deref())
        .unwrap_or(0);
    let family_display = FONT_FAMILY_OPTIONS[selected_family].0;
    crate::widgets::select_trigger(
        ctx.canvas,
        ctx.part(FONT_FAMILY_TRIGGER_PART),
        family_rect,
        family_display,
        "Font family selector",
        state.family_dropdown_open,
    );

    let weight_rect = Rect::new(
        rect.origin.x + pad_x + col_w + col_gap,
        row1_y + 12.0,
        col_w,
        26.0,
    );
    let selected_weight = FONT_WEIGHT_OPTIONS
        .iter()
        .position(|(_, w)| *w == state.settings.weight)
        .unwrap_or(0);
    let weight_display = FONT_WEIGHT_OPTIONS[selected_weight].0;
    crate::widgets::select_trigger(
        ctx.canvas,
        ctx.part(FONT_WEIGHT_TRIGGER_PART),
        weight_rect,
        weight_display,
        "Font weight selector",
        state.weight_dropdown_open,
    );

    let row2_y = row1_y + 42.0;
    ctx.canvas.text(
        locale.demo_pick("Size", "字号"),
        Rect::new(rect.origin.x + pad_x, row2_y, col_w, 10.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let size_rect = Rect::new(rect.origin.x + pad_x, row2_y + 12.0, col_w, 24.0);
    let size_ids: Vec<u64> = (0..FONT_SIZE_OPTIONS.len())
        .map(|i| ctx.part(FONT_SIZE_PART_BASE + i as u16))
        .collect();
    let size_labels: Vec<&str> = FONT_SIZE_OPTIONS.iter().map(|(lbl, _)| *lbl).collect();
    let selected_size = FONT_SIZE_OPTIONS
        .iter()
        .position(|(_, s)| (*s - state.settings.size).abs() < 0.1)
        .unwrap_or(1);
    crate::widgets::segmented(
        ctx.canvas,
        &size_ids,
        size_rect,
        &size_labels,
        selected_size,
        size_res.disabled,
        None,
    );

    let italic_rect = Rect::new(
        rect.origin.x + pad_x + col_w + col_gap,
        row2_y + 12.0,
        col_w,
        24.0,
    );
    let italic_node = ctx.part(FONT_ITALIC_PART);
    crate::widgets::toggle_switch(
        ctx.canvas,
        italic_node,
        italic_rect,
        locale.demo_pick("Italic Slant", "斜体倾角"),
        state.settings.italic,
        italic_res.disabled,
    );

    (family_rect, weight_rect)
}

fn draw_pixel_group_content(ctx: &mut DemoCtx<'_, '_>, rect: Rect, state: &TextRenderPageState) {
    let palette = *ctx.canvas.palette;
    let padding = 6.0;
    let caps = TextCapabilities::probe();

    let btn_gap = 6.0;
    let btn_w = (rect.size.x - padding * 2.0 - btn_gap) * 0.5;
    let btn_h = 22.0;
    let btn_y = rect.origin.y + 4.0;

    let dw_rect = Rect::new(rect.origin.x + padding, btn_y, btn_w, btn_h);
    let cosmic_rect = Rect::new(
        rect.origin.x + padding + btn_w + btn_gap,
        btn_y,
        btn_w,
        btn_h,
    );

    let dw_res = resolve_feature(TextFeatureKey::BackendDirectWrite, &caps, &state.settings);
    let cosmic_res = resolve_feature(TextFeatureKey::BackendCosmic, &caps, &state.settings);
    let dw_selected = state.settings.raster_backend == RasterBackend::DirectWrite;
    let cosmic_selected = state.settings.raster_backend == RasterBackend::Cosmic;

    let (dw_bg, dw_border, dw_text_color) = if dw_res.disabled {
        (
            palette.disabled_fill,
            palette.card_border,
            palette.text_muted,
        )
    } else if dw_selected {
        (palette.primary, palette.primary, palette.on_primary)
    } else {
        (palette.card_bg, palette.card_border, palette.text)
    };
    ctx.canvas.rect(dw_rect, 4.0, dw_bg, dw_border, 1.0, 0.0);
    let dw_btn_title = if dw_selected {
        "[•] DirectWrite"
    } else {
        "DirectWrite"
    };
    ctx.canvas.text(
        dw_btn_title,
        dw_rect,
        12.0,
        dw_text_color,
        AlignX::Center,
        AlignY::Center,
    );
    let a11y_dw = format!(
        "Backend: DirectWrite{}{}",
        if dw_selected { " (Selected)" } else { "" },
        dw_res.reason.map_or(String::new(), |r| format!(" - {}", r))
    );
    ctx.control(
        PART_BACKEND_DW,
        dw_rect,
        Role::RadioButton,
        &a11y_dw,
        dw_selected,
    );

    let (cosmic_bg, cosmic_border, cosmic_text_color) = if cosmic_res.disabled {
        (
            palette.disabled_fill,
            palette.card_border,
            palette.text_muted,
        )
    } else if cosmic_selected {
        (palette.primary, palette.primary, palette.on_primary)
    } else {
        (palette.card_bg, palette.card_border, palette.text)
    };
    ctx.canvas
        .rect(cosmic_rect, 3.0, cosmic_bg, cosmic_border, 1.0, 0.0);
    let cosmic_btn_title = if cosmic_selected {
        "[•] Cosmic"
    } else {
        "Cosmic"
    };
    ctx.canvas.text(
        cosmic_btn_title,
        cosmic_rect,
        12.0,
        cosmic_text_color,
        AlignX::Center,
        AlignY::Center,
    );
    let a11y_cosmic = format!(
        "Backend: Cosmic Swash{}{}",
        if cosmic_selected { " (Selected)" } else { "" },
        cosmic_res
            .reason
            .map_or(String::new(), |r| format!(" - {}", r))
    );
    ctx.control(
        PART_BACKEND_COSMIC,
        cosmic_rect,
        Role::RadioButton,
        &a11y_cosmic,
        cosmic_selected,
    );

    let phase_btn_top = btn_y + btn_h + 4.0;
    let phase_btn_h = 22.0;
    let phase_gap = 4.0;
    let phase_item_w = (rect.size.x - padding * 2.0 - phase_gap * 2.0) / 3.0;

    for (i, opt) in PHASE_OPTIONS.iter().enumerate() {
        let part = PHASE_PART_BASE + i as u16;
        let opt_rect = Rect::new(
            rect.origin.x + padding + i as f32 * (phase_item_w + phase_gap),
            phase_btn_top,
            phase_item_w,
            phase_btn_h,
        );

        let res = resolve_feature(opt.key, &caps, &state.settings);
        let selected = state.settings.phase_mode == opt.mode;
        let disabled = res.disabled;

        let (bg, border, text_color) = if disabled {
            (
                palette.disabled_fill,
                palette.card_border,
                palette.text_muted,
            )
        } else if selected {
            (palette.primary, palette.primary, palette.on_primary)
        } else {
            (palette.card_bg, palette.card_border, palette.text)
        };

        ctx.canvas.rect(opt_rect, 4.0, bg, border, 1.0, 0.0);

        ctx.canvas.text(
            opt.label,
            opt_rect,
            12.0,
            text_color,
            AlignX::Center,
            AlignY::Center,
        );

        let mut a11y_label = format!("Phase Mode: {} — {}", opt.label, opt.description);
        if let Some(reason) = res.reason {
            a11y_label.push_str(&format!(" (Disabled: {})", reason));
        }

        ctx.control(part, opt_rect, Role::RadioButton, &a11y_label, selected);
    }
}

fn draw_distance_field_controls(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    state: &TextRenderPageState,
) {
    let palette = *ctx.canvas.palette;
    let btn_h = 24.0;
    let btn_y = rect.origin.y + 6.0;

    let is_sdf = state.settings.use_sdf || state.settings.distance_field == DistanceFieldMode::Sdf;
    let selected_idx = if is_sdf { 1 } else { 0 };

    let mut off_slot = crate::widgets::SegmentedSlot::new(ctx.part(PART_DF_OFF), "Off");
    off_slot.a11y_role = Some(Role::Button);
    let mut sdf_slot = crate::widgets::SegmentedSlot::new(ctx.part(PART_DF_SDF), "SDF");
    sdf_slot.a11y_role = Some(Role::Button);
    let mut mtsdf_slot = crate::widgets::SegmentedSlot::new(ctx.part(PART_DF_MTSDF), "MTSDF");
    mtsdf_slot.disabled = true;
    mtsdf_slot.a11y_label = Some("MTSDF (Disabled: Pipeline not wired up)");
    mtsdf_slot.a11y_role = Some(Role::Button);

    let seg_rect = Rect::new(
        rect.origin.x + 8.0,
        btn_y,
        (rect.size.x - 16.0).max(40.0),
        btn_h,
    );
    crate::widgets::segmented_slots(
        ctx.canvas,
        seg_rect,
        &[off_slot, sdf_slot, mtsdf_slot],
        selected_idx,
        10.5,
        None,
    );

    let locale = ctx.state.locale;
    let note = if is_sdf {
        locale.demo_pick(
            "Phase locked to 1 (Snapped)",
            "亚像素相位已锁定为 1（整数对齐）",
        )
    } else {
        locale.demo_pick(
            "Signed distance field generation",
            "有向距离场（SDF）字形生成",
        )
    };
    ctx.canvas.text(
        note,
        Rect::new(
            rect.origin.x + 8.0,
            btn_y + btn_h + 3.0,
            rect.size.x - 16.0,
            16.0,
        ),
        12.0,
        if is_sdf {
            palette.primary
        } else {
            palette.text_muted
        },
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_composition_controls(ctx: &mut DemoCtx<'_, '_>, rect: Rect, state: &TextRenderPageState) {
    let palette = *ctx.canvas.palette;
    let row_h = 24.0;
    let label_w = 46.0;
    let group_w = (rect.size.x - 16.0 - label_w).max(40.0);

    let locale = ctx.state.locale;
    let row1_y = rect.origin.y + 6.0;
    ctx.canvas.text(
        locale.demo_pick("Space:", "空间："),
        Rect::new(rect.origin.x + 8.0, row1_y, label_w, row_h),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let mut srgb_slot = crate::widgets::SegmentedSlot::new(ctx.part(PART_COMP_SRGB), "sRGB");
    srgb_slot.a11y_role = Some(Role::Button);
    let mut linear_slot = crate::widgets::SegmentedSlot::new(
        ctx.part(PART_COMP_LINEAR),
        locale.demo_pick("Linear", "线性"),
    );
    linear_slot.a11y_role = Some(Role::Button);
    let space_selected = usize::from(state.settings.blend_space == BlendSpace::Linear);
    crate::widgets::segmented_slots(
        ctx.canvas,
        Rect::new(rect.origin.x + 8.0 + label_w, row1_y, group_w, row_h),
        &[srgb_slot, linear_slot],
        space_selected,
        10.5,
        None,
    );

    let row2_y = row1_y + row_h + 6.0;
    ctx.canvas.text(
        locale.demo_pick("Layer:", "图层："),
        Rect::new(rect.origin.x + 8.0, row2_y, label_w, row_h),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let mut direct_slot = crate::widgets::SegmentedSlot::new(
        ctx.part(PART_COMP_LAYER_DIRECT),
        locale.demo_pick("Direct", "直出"),
    );
    direct_slot.a11y_role = Some(Role::Button);
    let mut isolated_slot = crate::widgets::SegmentedSlot::new(
        ctx.part(PART_COMP_LAYER_ISOLATED),
        locale.demo_pick("Isolated", "隔离层"),
    );
    isolated_slot.a11y_role = Some(Role::Button);
    let layer_selected = usize::from(state.settings.layer_mode == LayerMode::Isolated);
    crate::widgets::segmented_slots(
        ctx.canvas,
        Rect::new(rect.origin.x + 8.0 + label_w, row2_y, group_w, row_h),
        &[direct_slot, isolated_slot],
        layer_selected,
        10.5,
        None,
    );
}

struct OptionItem {
    label: &'static str,
    part: u16,
    feature_key: Option<TextFeatureKey>,
    selected: bool,
}

fn draw_typography_group(ctx: &mut DemoCtx<'_, '_>, rect: Rect, state: &TextRenderPageState) {
    let palette = *ctx.canvas.palette;
    let caps = TextCapabilities::probe();

    ctx.canvas
        .rect(rect, 4.0, palette.surface, palette.card_border, 0.5, 0.0);

    let padding = 4.0;
    let row_h = 24.0;
    let row_gap = 4.0;
    let title_w = 84.0;
    let mut current_y = rect.origin.y + padding;

    let rows: [(&'static str, &[OptionItem]); 6] = [
        (
            "Shaper",
            &[
                OptionItem {
                    label: "Cosmic",
                    part: PART_SHAPER_COSMIC,
                    feature_key: Some(TextFeatureKey::ShaperCosmic),
                    selected: state.settings.shaper == TextShaper::Cosmic,
                },
                OptionItem {
                    label: "Native",
                    part: PART_SHAPER_NATIVE,
                    feature_key: Some(TextFeatureKey::ShaperNative),
                    selected: false,
                },
            ],
        ),
        (
            "Line Break",
            &[
                OptionItem {
                    label: "Word",
                    part: PART_LINEBREAK_WORD,
                    feature_key: None,
                    selected: state.settings.line_break == LineBreakMode::Word,
                },
                OptionItem {
                    label: "Anywhere",
                    part: PART_LINEBREAK_ANYWHERE,
                    feature_key: None,
                    selected: state.settings.line_break == LineBreakMode::Anywhere,
                },
                OptionItem {
                    label: "None",
                    part: PART_LINEBREAK_NONE,
                    feature_key: None,
                    selected: state.settings.line_break == LineBreakMode::None,
                },
            ],
        ),
        (
            "BiDi",
            &[
                OptionItem {
                    label: "On",
                    part: PART_BIDI_ON,
                    feature_key: None,
                    selected: state.settings.bidi,
                },
                OptionItem {
                    label: "Off",
                    part: PART_BIDI_OFF,
                    feature_key: None,
                    selected: !state.settings.bidi,
                },
            ],
        ),
        (
            "Ligatures",
            &[
                OptionItem {
                    label: "On",
                    part: PART_LIGATURES_ON,
                    feature_key: None,
                    selected: state.settings.ligatures,
                },
                OptionItem {
                    label: "Off",
                    part: PART_LIGATURES_OFF,
                    feature_key: None,
                    selected: !state.settings.ligatures,
                },
            ],
        ),
        (
            "Spacing",
            &[
                OptionItem {
                    label: "0 px",
                    part: PART_LETTER_SPACING_0,
                    feature_key: None,
                    selected: state.settings.letter_spacing == 0.0,
                },
                OptionItem {
                    label: "1 px",
                    part: PART_LETTER_SPACING_1,
                    feature_key: None,
                    selected: (state.settings.letter_spacing - 1.0).abs() < 0.01,
                },
                OptionItem {
                    label: "2 px",
                    part: PART_LETTER_SPACING_2,
                    feature_key: None,
                    selected: (state.settings.letter_spacing - 2.0).abs() < 0.01,
                },
            ],
        ),
        (
            "Line Height",
            &[
                OptionItem {
                    label: "Auto",
                    part: PART_LINE_HEIGHT_AUTO,
                    feature_key: None,
                    selected: state.settings.line_height == 0.0,
                },
                OptionItem {
                    label: "20 px",
                    part: PART_LINE_HEIGHT_20,
                    feature_key: None,
                    selected: (state.settings.line_height - 20.0).abs() < 0.01,
                },
                OptionItem {
                    label: "28 px",
                    part: PART_LINE_HEIGHT_28,
                    feature_key: None,
                    selected: (state.settings.line_height - 28.0).abs() < 0.01,
                },
            ],
        ),
    ];

    for (row_title, options) in rows {
        if current_y + row_h > rect.max().y {
            break;
        }

        let title_rect = Rect::new(rect.origin.x + padding, current_y, title_w, row_h);
        ctx.canvas.text(
            row_title,
            title_rect,
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );

        let options_x = rect.origin.x + padding + title_w;
        let options_w = (rect.size.x - padding * 2.0 - title_w).max(20.0);
        let selected_idx = options.iter().position(|opt| opt.selected).unwrap_or(0);
        let mut resolved = Vec::with_capacity(options.len());
        let mut a11y_labels = Vec::with_capacity(options.len());
        for opt in options {
            let res = opt.feature_key.map_or(FeatureResolution::AVAILABLE, |key| {
                resolve_feature(key, &caps, &state.settings)
            });
            let hint = opt
                .feature_key
                .and_then(|key| feature_hint(key, &caps, &state.settings));
            let a11y_label = if let Some(reason) = res.reason {
                format!("{} — Disabled: {}", opt.label, reason)
            } else if let Some(hint) = hint {
                format!("{}: {} — {}", row_title, opt.label, hint)
            } else {
                format!("{}: {}", row_title, opt.label)
            };
            resolved.push(res);
            a11y_labels.push(a11y_label);
        }
        let slots: Vec<crate::widgets::SegmentedSlot<'_>> = options
            .iter()
            .zip(resolved.iter())
            .zip(a11y_labels.iter())
            .map(|((opt, res), a11y)| {
                let mut slot = crate::widgets::SegmentedSlot::new(ctx.part(opt.part), opt.label);
                slot.disabled = res.disabled;
                slot.a11y_label = Some(a11y.as_str());
                slot.a11y_role = Some(Role::Button);
                slot
            })
            .collect();
        crate::widgets::segmented_slots(
            ctx.canvas,
            Rect::new(options_x, current_y, options_w, row_h),
            &slots,
            selected_idx,
            10.0,
            None,
        );

        current_y += row_h + row_gap;
    }
}

thread_local! {
    static PREVIEW_ENGINE: std::cell::RefCell<(unbound_text::TextEngine, TextRenderSettings)> =
        std::cell::RefCell::new((unbound_text::TextEngine::new(), TextRenderSettings::default()));
}

fn draw_preview_specimen(
    ctx: &mut DemoCtx<'_, '_>,
    text: &str,
    rect: Rect,
    style: &unbound_text::TextStyle,
    settings: &TextRenderSettings,
    color: u16,
) {
    let scale = ctx.canvas.labels.raster_scale();
    let mut scaled_style = style.clone();
    scaled_style.font_size *= scale;
    scaled_style.line_height *= scale;
    scaled_style.letter_spacing *= scale;

    let mut scaled_settings = settings.clone();
    scaled_settings.line_height *= scale;
    scaled_settings.letter_spacing *= scale;

    let shaped = PREVIEW_ENGINE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (ref mut engine, ref mut prev_settings) = *guard;
        if prev_settings != &scaled_settings {
            engine.apply_settings(prev_settings, &scaled_settings);
            *prev_settings = scaled_settings.clone();
        }
        engine.shape(text, &scaled_style)
    });

    let line_h = shaped.line_height / scale;
    let x = ctx.canvas.snap_value(rect.origin.x);
    let y = ctx
        .canvas
        .snap_value(rect.origin.y + (rect.size.y - line_h) * 0.5);
    let origin = unbound_math::Vec2::new(x * scale, y * scale);

    let mut quads = PREVIEW_ENGINE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (ref mut engine, _) = *guard;
        ctx.canvas
            .labels
            .cache
            .quads_for(engine, &shaped, origin, style.weight, style.italic)
    });
    if (scale - 1.0).abs() > 1e-6 {
        for quad in &mut quads {
            quad.rect.origin.x /= scale;
            quad.rect.origin.y /= scale;
            quad.rect.size.x /= scale;
            quad.rect.size.y /= scale;
        }
    }

    ctx.canvas.begin_clip(rect);
    ctx.canvas.glyphs(&quads, color);
    ctx.canvas.end_clip();
}

fn draw_preview_panel(ctx: &mut DemoCtx<'_, '_>, rect: Rect, settings: &TextRenderSettings) {
    let palette = *ctx.canvas.palette;
    ctx.canvas
        .rect(rect, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);

    let padding = 12.0;
    let inner_w = (rect.size.x - padding * 2.0).max(40.0);
    let sample_gap = 10.0;
    let header_h = 24.0;

    let locale = ctx.state.locale;
    let family_display = settings
        .family
        .as_deref()
        .unwrap_or_else(|| locale.demo_pick("Default", "默认"));
    let summary_text = if locale.is_zh() {
        format!(
            "字体：{}  字重：{}  字号：{:.1}px  斜体：{}",
            family_display,
            settings.weight,
            settings.size,
            if settings.italic { "是" } else { "否" }
        )
    } else {
        format!(
            "Family: {}  Weight: {}  Size: {:.1}px  Italic: {}",
            family_display,
            settings.weight,
            settings.size,
            if settings.italic { "Yes" } else { "No" }
        )
    };

    ctx.canvas.text(
        locale.demo_pick("Live preview specimens", "实时渲染对照样本"),
        Rect::new(
            rect.origin.x + padding,
            rect.origin.y + padding,
            160.0,
            header_h,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    ctx.canvas.text(
        &summary_text,
        Rect::new(
            rect.origin.x + padding + 160.0,
            rect.origin.y + padding,
            (inner_w - 160.0).max(20.0),
            header_h,
        ),
        12.0,
        palette.primary,
        AlignX::End,
        AlignY::Center,
    );

    let preview_style = unbound_text::TextStyle {
        font_size: settings.size,
        weight: settings.weight,
        italic: settings.italic,
        family: settings.family.clone(),
        line_height: settings.line_height,
        letter_spacing: settings.letter_spacing,
    };

    let start_y = rect.origin.y + padding + header_h + 4.0;

    let sample1_h = 72.0;
    let sample1_rect = Rect::new(rect.origin.x + padding, start_y, inner_w, sample1_h);
    ctx.canvas.rect(
        sample1_rect,
        4.0,
        palette.surface,
        palette.card_border,
        0.5,
        0.0,
    );
    draw_preview_specimen(
        ctx,
        "Unbound UI 文本渲染引擎 DirectWrite & Swash 灰度抗锯齿 The quick brown fox jumps over the lazy dog 1234567890.",
        Rect::new(
            sample1_rect.origin.x + 8.0,
            sample1_rect.origin.y + 6.0,
            sample1_rect.size.x - 16.0,
            sample1_rect.size.y - 12.0,
        ),
        &preview_style,
        settings,
        palette.text,
    );

    let sample2_y = start_y + sample1_h + sample_gap;
    let sample2_h = 48.0;
    let sample2_rect = Rect::new(rect.origin.x + padding, sample2_y, inner_w, sample2_h);
    ctx.canvas.rect(
        sample2_rect,
        4.0,
        palette.surface,
        palette.card_border,
        0.5,
        0.0,
    );
    draw_preview_specimen(
        ctx,
        "天地玄黄宇宙洪荒日月盈昃辰宿列张寒来暑往秋收冬藏",
        Rect::new(
            sample2_rect.origin.x + 8.0,
            sample2_rect.origin.y + 4.0,
            sample2_rect.size.x - 16.0,
            sample2_rect.size.y - 8.0,
        ),
        &preview_style,
        settings,
        palette.text,
    );

    let sample3_y = sample2_y + sample2_h + sample_gap;
    let sample3_h = 48.0;
    let sample3_rect = Rect::new(rect.origin.x + padding, sample3_y, inner_w, sample3_h);
    ctx.canvas.rect(
        sample3_rect,
        4.0,
        palette.surface,
        palette.card_border,
        0.5,
        0.0,
    );
    draw_preview_specimen(
        ctx,
        "😀 😃 😄 😁 🎨 🚀 🦀 ⚡ 🌈 💻 📦 ⚙️ 🔍 🔬 💡",
        Rect::new(
            sample3_rect.origin.x + 8.0,
            sample3_rect.origin.y + 4.0,
            sample3_rect.size.x - 16.0,
            sample3_rect.size.y - 8.0,
        ),
        &preview_style,
        settings,
        palette.text,
    );
}

fn draw_status_bar(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    report: &TextRenderReport,
    fallback_expanded: bool,
) {
    let palette = *ctx.canvas.palette;
    ctx.canvas
        .rect(rect, 4.0, palette.card_bg, palette.card_border, 1.0, 0.0);

    let locale = ctx.state.locale;
    let backend_text = match report.backend {
        RasterBackend::DirectWrite => {
            locale.demo_pick("DirectWrite (Coverage)", "DirectWrite（覆盖率）")
        }
        RasterBackend::Cosmic => "Cosmic (Swash)",
    };
    let phases_text = match report.phases {
        8 => locale.demo_pick("8 Subpixel Phases", "8 档亚像素相位"),
        4 => locale.demo_pick("4 Subpixel Phases", "4 档亚像素相位"),
        1 => locale.demo_pick("1 Phase (Snapped)", "1 相位（整数对齐）"),
        _ => locale.demo_pick("Phases", "相位"),
    };
    let fallback_text = if report.fallback_count == 0 {
        locale.demo_pick("0 fallbacks", "0 次回退").to_string()
    } else if let Some(ref reason) = report.last_fallback_reason {
        if locale.is_zh() {
            format!("{} 次回退（最近：{}）", report.fallback_count, reason)
        } else {
            format!("{} fallbacks (Recent: {})", report.fallback_count, reason)
        }
    } else if locale.is_zh() {
        format!("{} 次回退", report.fallback_count)
    } else {
        format!("{} fallbacks", report.fallback_count)
    };

    let items = [
        (
            locale.demo_pick("Effective backend", "实际光栅后端"),
            backend_text,
        ),
        (
            locale.demo_pick("Effective phases", "实际亚像素相位"),
            phases_text,
        ),
        (
            locale.demo_pick("Emoji path", "Emoji 路径"),
            &report.emoji_path,
        ),
        (locale.demo_pick("Fallbacks", "回退统计"), &fallback_text),
    ];

    let col_w = (rect.size.x - 16.0) / 4.0;
    let mut fallback_cell = Rect::new(
        rect.origin.x + 8.0 + 3.0 * col_w,
        rect.origin.y + 4.0,
        (col_w - 8.0).max(1.0),
        rect.size.y - 8.0,
    );
    for (i, (title, value)) in items.iter().enumerate() {
        let x = rect.origin.x + 8.0 + i as f32 * col_w;
        let cell = Rect::new(
            x,
            rect.origin.y + 4.0,
            (col_w - 8.0).max(1.0),
            rect.size.y - 8.0,
        );
        if i == 3 {
            fallback_cell = cell;
        }

        ctx.canvas.text_elided(
            title,
            Rect::new(cell.origin.x, cell.origin.y, cell.size.x, 12.0),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text_elided(
            value,
            Rect::new(
                cell.origin.x,
                cell.origin.y + 13.0,
                cell.size.x,
                cell.size.y - 13.0,
            ),
            12.0,
            palette.primary,
            AlignX::Start,
            AlignY::Center,
        );
    }

    let deviation_suffix = report
        .known_deviation
        .as_ref()
        .map_or(String::new(), |dev| format!(". Known deviation: {dev}"));
    let a11y_summary = format!(
        "Effective Report: Backend: {}, Phases: {}, Emoji: {}, Fallbacks: {}{}",
        backend_text, phases_text, report.emoji_path, fallback_text, deviation_suffix
    );
    ctx.control_expandable(
        STATUS_BAR_PART,
        rect,
        Role::Status,
        &a11y_summary,
        false,
        fallback_expanded,
    );

    let fallback_node = ctx.part(STATUS_FALLBACK_CELL_PART);
    ctx.canvas.control(
        fallback_node,
        fallback_cell,
        Role::Status,
        &fallback_text,
        unbound_input::CursorKind::Pointer,
        false,
        fallback_expanded,
    );
    if ctx.canvas.visual(fallback_node, false).is_hovered() {
        ctx.canvas.emit_tooltip_plain(
            ctx.part(STATUS_FALLBACK_TOOLTIP_PART),
            fallback_node,
            fallback_cell,
            ctx.rect,
            &fallback_text,
            unbound_widgets::overlay::Placement::Top,
        );
    }

    if fallback_expanded {
        let details_h = 32.0;
        let details_rect = Rect::new(
            rect.origin.x,
            rect.origin.y - details_h - 4.0,
            rect.size.x,
            details_h,
        );
        let severity = if report.fallback_count > 0 || report.known_deviation.is_some() {
            unbound_widgets::Severity::Warning
        } else {
            unbound_widgets::Severity::Info
        };
        let detail_text = match (
            report.last_fallback_reason.as_ref(),
            report.known_deviation.as_ref(),
        ) {
            (Some(reason), Some(dev)) => {
                if locale.is_zh() {
                    format!("回退：{reason}  |  已知差异：{dev}")
                } else {
                    format!("Fallback: {reason}  |  Known deviation: {dev}")
                }
            }
            (Some(reason), None) => {
                format!(
                    "{}{reason}",
                    locale.demo_pick("Recent Fallback Diagnostic: ", "最近回退诊断：")
                )
            }
            (None, Some(dev)) => {
                format!(
                    "{}{dev}",
                    locale.demo_pick("Known deviation: ", "已知差异：")
                )
            }
            (None, None) => locale
                .demo_pick(
                    "No fallback recorded in current session",
                    "当前会话暂无回退记录",
                )
                .to_string(),
        };
        let desc = unbound_widgets::AlertDesc::new(details_rect, severity, &detail_text);
        let content = desc.content_rect();
        let (glyphs, _) = ctx.canvas.layout_text(
            &detail_text,
            Rect::new(
                content.origin.x,
                details_rect.origin.y,
                content.size.x.max(1.0),
                details_h,
            ),
            10.5,
            AlignX::Start,
            AlignY::Center,
        );
        let info_node = ctx.part(STATUS_BAR_PART + 3);
        let mut out = unbound_widgets::emit_alert(
            info_node,
            &desc,
            &glyphs,
            unbound_widgets::ControlState::default(),
        );
        out.hit = None;
        out.sub_hits.clear();
        out.focusable = false;
        ctx.canvas
            .widget_output(unbound_widgets::WidgetCatalogId::InfoBar, info_node, &out);
    }
}

fn draw_emoji_controls(ctx: &mut DemoCtx<'_, '_>, rect: Rect, state: &TextRenderPageState) {
    let palette = *ctx.canvas.palette;
    let caps = TextCapabilities::probe();

    let padding = 6.0;
    let row_h = 20.0;
    let row_gap = 4.0;
    let title_w = 76.0;

    let rows: [(&str, &[OptionItem]); 3] = [
        (
            "Presentation",
            &[
                OptionItem {
                    label: "Color",
                    part: PART_EMOJI_PRES_COLOR,
                    feature_key: Some(TextFeatureKey::EmojiPresentationColor),
                    selected: state.settings.emoji_presentation
                        == unbound_text::EmojiPresentation::Color,
                },
                OptionItem {
                    label: "Mono",
                    part: PART_EMOJI_PRES_MONO,
                    feature_key: Some(TextFeatureKey::EmojiPresentationMono),
                    selected: state.settings.emoji_presentation
                        == unbound_text::EmojiPresentation::Mono,
                },
            ],
        ),
        (
            "Rasterizer",
            &[
                OptionItem {
                    label: "Follow",
                    part: PART_EMOJI_BACKEND_FOLLOW,
                    feature_key: Some(TextFeatureKey::EmojiBackendFollow),
                    selected: state.settings.emoji_backend == unbound_text::EmojiBackend::Follow,
                },
                OptionItem {
                    label: "DW",
                    part: PART_EMOJI_BACKEND_DW,
                    feature_key: Some(TextFeatureKey::EmojiBackendDirectWrite),
                    selected: state.settings.emoji_backend
                        == unbound_text::EmojiBackend::DirectWrite,
                },
                OptionItem {
                    label: "Cosmic",
                    part: PART_EMOJI_BACKEND_COSMIC,
                    feature_key: Some(TextFeatureKey::EmojiBackendCosmic),
                    selected: state.settings.emoji_backend == unbound_text::EmojiBackend::Cosmic,
                },
            ],
        ),
        (
            "Source",
            &[
                OptionItem {
                    label: "System",
                    part: PART_EMOJI_SOURCE_SYSTEM,
                    feature_key: Some(TextFeatureKey::EmojiSourceSystem),
                    selected: state.settings.emoji_source == unbound_text::EmojiSource::System,
                },
                OptionItem {
                    label: "Builtin",
                    part: PART_EMOJI_SOURCE_BUILTIN,
                    feature_key: Some(TextFeatureKey::EmojiSourceBuiltin),
                    selected: state.settings.emoji_source == unbound_text::EmojiSource::Builtin,
                },
                OptionItem {
                    label: "Mesh",
                    part: PART_EMOJI_SOURCE_GRID,
                    feature_key: Some(TextFeatureKey::EmojiSourceGrid),
                    selected: state.settings.emoji_source == unbound_text::EmojiSource::Grid,
                },
            ],
        ),
    ];

    let mut current_y = rect.origin.y + padding;
    for (row_title, options) in rows {
        if current_y + row_h > rect.max().y {
            break;
        }

        let title_rect = Rect::new(rect.origin.x + padding, current_y, title_w, row_h);
        ctx.canvas.text(
            row_title,
            title_rect,
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );

        let options_x = rect.origin.x + padding + title_w;
        let options_w = (rect.size.x - padding * 2.0 - title_w).max(20.0);
        let selected_idx = options.iter().position(|opt| opt.selected).unwrap_or(0);
        let mut resolved = Vec::with_capacity(options.len());
        let mut a11y_labels = Vec::with_capacity(options.len());
        for opt in options {
            let res = opt.feature_key.map_or(FeatureResolution::AVAILABLE, |key| {
                resolve_feature(key, &caps, &state.settings)
            });
            let hint = opt
                .feature_key
                .and_then(|key| feature_hint(key, &caps, &state.settings));
            let a11y_label = if let Some(reason) = res.reason {
                format!("{} — Disabled: {}", opt.label, reason)
            } else if let Some(hint) = hint {
                format!("{}: {} — {}", row_title, opt.label, hint)
            } else {
                format!("{}: {}", row_title, opt.label)
            };
            resolved.push(res);
            a11y_labels.push(a11y_label);
        }
        let slots: Vec<crate::widgets::SegmentedSlot<'_>> = options
            .iter()
            .zip(resolved.iter())
            .zip(a11y_labels.iter())
            .map(|((opt, res), a11y)| {
                let mut slot = crate::widgets::SegmentedSlot::new(ctx.part(opt.part), opt.label);
                slot.disabled = res.disabled;
                slot.a11y_label = Some(a11y.as_str());
                slot.a11y_role = Some(Role::Button);
                slot
            })
            .collect();
        crate::widgets::segmented_slots(
            ctx.canvas,
            Rect::new(options_x, current_y, options_w, row_h),
            &slots,
            selected_idx,
            10.0,
            None,
        );

        current_y += row_h + row_gap;
    }
}
