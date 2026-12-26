#![forbid(unsafe_op_in_unsafe_fn)]

#[cfg(not(any(feature = "backend-directwrite", feature = "backend-swash")))]
compile_error!(
    "At least one text rasterization backend must be enabled (`backend-directwrite` or `backend-swash`)."
);

pub mod ansi;
pub mod atlas;
pub mod capabilities;
pub mod composite;
#[cfg(all(windows, feature = "backend-directwrite"))]
pub mod directwrite;
pub(crate) mod directwrite_guard;
pub mod glyph;
pub mod pinyin;
pub mod pinyin_data;
pub mod report;
pub mod sdf;
pub mod search;
pub mod selection;
pub mod settings;
pub mod shaping;
pub mod shared_font_db;
pub mod syntax;
pub mod utf8;

pub use atlas::{
    Atlas, AtlasConfig, AtlasReport, GlyphAtlas, GlyphKey, GlyphSlot, SUBPIXEL_PHASES,
};
pub use capabilities::{CapabilityStatus, TextCapabilities};
pub use composite::{
    BitmapLayer, ColorLayer, CompositeBitmap, CompositeOutcome, Layer as CompositeLayer,
    LayerColor, bgra_premul_to_rgba, cluster_hash, cluster_ranges, composite, composite_layers,
};
#[cfg(all(windows, feature = "backend-directwrite"))]
pub use directwrite::{DirectWriteEngine, DirectWriteRasterizer};
#[cfg(feature = "backend-swash")]
pub use glyph::CosmicRaster;
pub use glyph::{AtlasTarget, AtlasUpdate, GlyphCache, GlyphQuad, RasterBackend, ResolvedGlyph};
pub use pinyin::{
    PinyinConfig, PinyinMatch, PinyinMatcher, ShuangpinScheme, global_pinyin_config,
    global_pinyin_epoch, global_shuangpin_scheme, set_global_pinyin_config,
    set_global_shuangpin_scheme,
};
pub use report::TextRenderReport;
pub use sdf::{SdfBitmap, from_coverage, reconstruct_coverage};
pub use search::{
    FieldMatch, QueryCache, SearchCache, SearchConfig, SearchField, SearchMatcher, SearchOutcome,
    build_highlight_spans, char_ranges_to_byte_ranges,
};
pub use selection::{RoundedSlot, ime_cursor_area, merge_line_rects, outline_polygon};
pub use settings::{
    BlendSpace, DistanceFieldMode, EmojiBackend, EmojiFallback, EmojiPresentation, EmojiSource,
    InvalidationTier, LayerMode, LineBreakMode, PhaseMode, TextRenderSettings, TextShaper,
};
pub use shaping::{
    DEFAULT_TEXT_CACHE_BUDGET_BYTES, PositionedGlyph, ShapedText, SpanColor, SymbolFontPolicy,
    TextCache, TextCacheStats, TextEngine, TextLine, TextSpan, TextStyle, WINDOWS_SYMBOL_FALLBACKS,
    WrappedText, cjk_family_for_locale,
};
pub use shared_font_db::{
    FontLoadState, FontSyncOutcome, SharedFontDb, SharedFontStats, SystemFontFamily,
    enumerate_font_families, global_shared_font_db, global_system_font_families,
    on_full_fonts_ready, shared_font_stats, trigger_background_font_scan,
};
pub use utf8::{
    starts_with_ignore_ascii_case, strip_prefix_ignore_ascii_case, strip_suffix_ignore_ascii_case,
    truncate_utf8_bytes,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lib_exports_distance_field_and_composition() {
        let _ = DistanceFieldMode::Off;
        let _ = BlendSpace::Srgb;
        let _ = LayerMode::Direct;
        let _ = FontLoadState::CoreOnly;
    }
}
