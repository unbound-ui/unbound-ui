use serde::{Deserialize, Serialize};

use crate::glyph::RasterBackend;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRenderReport {
    pub backend: RasterBackend,
    pub phases: u8,
    pub emoji_path: String,
    #[serde(default)]
    pub known_deviation: Option<String>,
    pub fallback_count: u64,
    pub last_fallback_reason: Option<String>,
    pub rgba_atlas_allocated: bool,
    pub atlas_memory_bytes: u64,
}

impl TextRenderReport {
    pub const EMOJI_PATH_DIRECTWRITE_COLOR: &'static str = "DirectWrite (Color layers, phase 0)";
    pub const EMOJI_PATH_SWASH_COLOR: &'static str = "Swash (Color RGBA8)";
    pub const EMOJI_PATH_DIRECTWRITE_MONO: &'static str = "DirectWrite (Mono R8)";
    pub const EMOJI_PATH_SWASH_MONO: &'static str = "Swash (Mono R8)";
    pub const EMOJI_PATH_NONE: &'static str = "Unavailable (no emoji rasterizer in this build)";

    pub const KNOWN_DEVIATION_NO_SWASH_FALLBACK: &'static str =
        "this build has no swash; EmojiFallback::Swash executes as Mono";
}

impl Default for TextRenderReport {
    fn default() -> Self {
        Self {
            backend: RasterBackend::default(),
            phases: 8,
            emoji_path: Self::EMOJI_PATH_SWASH_COLOR.to_string(),
            known_deviation: None,
            fallback_count: 0,
            last_fallback_reason: None,
            rgba_atlas_allocated: false,
            atlas_memory_bytes: 0,
        }
    }
}
