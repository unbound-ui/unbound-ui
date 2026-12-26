use serde::{Deserialize, Serialize};

use crate::glyph::RasterBackend;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum InvalidationTier {
    None,
    Typographic,
    Bitmap,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextShaper {
    #[default]
    Cosmic,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum LineBreakMode {
    #[default]
    Word,
    Anywhere,
    None,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum PhaseMode {
    #[default]
    Eight = 8,
    Four = 4,
    One = 1,
}

impl PhaseMode {
    #[must_use]
    pub fn phases(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub fn mask(self) -> u8 {
        match self {
            Self::Eight => 0b111,
            Self::Four => 0b011,
            Self::One => 0,
        }
    }

    #[must_use]
    pub fn snap_phases(self) -> bool {
        matches!(self, Self::One)
    }

    #[must_use]
    pub fn quantize_x(self, x: f32) -> (f32, u8) {
        match self {
            Self::One => (x.round(), 0),
            Self::Four => {
                let fourths = (x * 4.0).round();
                (
                    fourths.div_euclid(4.0),
                    (fourths.rem_euclid(4.0) as u8) & 0b11,
                )
            }
            Self::Eight => {
                let eighths = (x * 8.0).round();
                (
                    eighths.div_euclid(8.0),
                    (eighths.rem_euclid(8.0) as u8) & 0b111,
                )
            }
        }
    }

    #[must_use]
    pub fn phase_offset(self, phase: u8) -> f32 {
        match self {
            Self::One => 0.0,
            Self::Four => (phase & 0b11) as f32 * 0.25,
            Self::Eight => (phase & 0b111) as f32 * 0.125,
        }
    }
}

impl From<bool> for PhaseMode {
    fn from(snap_phases: bool) -> Self {
        if snap_phases { Self::One } else { Self::Eight }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EmojiPresentation {
    #[default]
    Color,
    Mono,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EmojiBackend {
    #[default]
    Follow,
    DirectWrite,
    Cosmic,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EmojiSource {
    #[default]
    System,
    Builtin,
    Grid,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EmojiFallback {
    Swash,
    Mono,
    Placeholder,
}

impl Default for EmojiFallback {
    fn default() -> Self {
        if cfg!(feature = "backend-swash") {
            Self::Swash
        } else {
            Self::Mono
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DistanceFieldMode {
    #[default]
    Off,
    Sdf,
    Mtsdf,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BlendSpace {
    #[default]
    Srgb,
    Linear,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum LayerMode {
    #[default]
    Direct,
    Isolated,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextRenderSettings {
    pub family: Option<String>,
    pub weight: u16,
    pub size: f32,
    pub italic: bool,

    pub shaper: TextShaper,
    pub line_break: LineBreakMode,
    pub bidi: bool,
    pub ligatures: bool,
    pub letter_spacing: f32,
    pub line_height: f32,

    pub raster_backend: RasterBackend,
    pub phase_mode: PhaseMode,
    pub distance_field: DistanceFieldMode,
    pub use_sdf: bool,
    pub sdf_spread: f32,
    pub padding: u32,
    pub emoji_presentation: EmojiPresentation,
    pub emoji_backend: EmojiBackend,
    pub emoji_source: EmojiSource,
    pub emoji_fallback: EmojiFallback,
    pub palette_index: u16,

    pub blend_space: BlendSpace,
    pub layer_mode: LayerMode,
}

impl Default for TextRenderSettings {
    fn default() -> Self {
        Self {
            family: None,
            weight: 400,
            size: 14.0,
            italic: false,
            shaper: TextShaper::default(),
            line_break: LineBreakMode::default(),
            bidi: true,
            ligatures: true,
            letter_spacing: 0.0,
            line_height: 0.0,
            raster_backend: RasterBackend::default(),
            phase_mode: PhaseMode::default(),
            distance_field: DistanceFieldMode::default(),
            use_sdf: false,
            sdf_spread: 4.0,
            padding: 2,
            emoji_presentation: EmojiPresentation::default(),
            emoji_backend: EmojiBackend::default(),
            emoji_source: EmojiSource::default(),
            emoji_fallback: EmojiFallback::default(),
            palette_index: 0,
            blend_space: BlendSpace::default(),
            layer_mode: LayerMode::default(),
        }
    }
}

impl PartialEq for TextRenderSettings {
    fn eq(&self, other: &Self) -> bool {
        self.family == other.family
            && self.weight == other.weight
            && self.size.to_bits() == other.size.to_bits()
            && self.italic == other.italic
            && self.shaper == other.shaper
            && self.line_break == other.line_break
            && self.bidi == other.bidi
            && self.ligatures == other.ligatures
            && self.letter_spacing.to_bits() == other.letter_spacing.to_bits()
            && self.line_height.to_bits() == other.line_height.to_bits()
            && self.raster_backend == other.raster_backend
            && self.phase_mode == other.phase_mode
            && self.distance_field == other.distance_field
            && self.use_sdf == other.use_sdf
            && self.sdf_spread.to_bits() == other.sdf_spread.to_bits()
            && self.padding == other.padding
            && self.emoji_presentation == other.emoji_presentation
            && self.emoji_backend == other.emoji_backend
            && self.emoji_source == other.emoji_source
            && self.emoji_fallback == other.emoji_fallback
            && self.palette_index == other.palette_index
            && self.blend_space == other.blend_space
            && self.layer_mode == other.layer_mode
    }
}

impl Eq for TextRenderSettings {}

impl TextRenderSettings {
    pub fn enforce_constraints(&mut self) {
        if self.use_sdf || self.distance_field == DistanceFieldMode::Sdf {
            self.use_sdf = true;
            self.distance_field = DistanceFieldMode::Sdf;
            self.phase_mode = PhaseMode::One;
        } else if self.distance_field == DistanceFieldMode::Off {
            self.use_sdf = false;
        }
    }

    #[must_use]
    pub fn snap_phases(&self) -> bool {
        self.phase_mode.snap_phases()
    }

    #[must_use]
    pub fn invalidation_tier(&self, other: &Self) -> InvalidationTier {
        if self.raster_backend != other.raster_backend
            || self.phase_mode != other.phase_mode
            || self.distance_field != other.distance_field
            || self.use_sdf != other.use_sdf
            || self.sdf_spread.to_bits() != other.sdf_spread.to_bits()
            || self.padding != other.padding
            || self.emoji_presentation != other.emoji_presentation
            || self.emoji_backend != other.emoji_backend
            || self.emoji_source != other.emoji_source
            || self.emoji_fallback != other.emoji_fallback
            || self.palette_index != other.palette_index
        {
            return InvalidationTier::Bitmap;
        }

        if self.shaper != other.shaper
            || self.line_break != other.line_break
            || self.bidi != other.bidi
            || self.ligatures != other.ligatures
            || self.letter_spacing.to_bits() != other.letter_spacing.to_bits()
            || self.line_height.to_bits() != other.line_height.to_bits()
        {
            return InvalidationTier::Typographic;
        }

        InvalidationTier::None
    }
}
