//! `unbound-text` — 工业级文本管线：塑形缓存、双格式图集与距离场。
//!
//! 各模块与里程碑交付物一一对应：
//!
//! | 模块 | 职责 |
//! | :--- | :--- |
//! | [`shaping`] | `cosmic-text` 塑形 + 一级塑形缓存 + 二级换行缓存 |
//! | [`atlas`] | `Atlas_R8`（每个字形 8 个亚像素相位）+ `Atlas_RGBA8`，分页式，按帧 LRU 淘汰 |
//! | [`glyph`] | 光栅化、图集驻留管理与四边形图元发射 |
//! | [`settings`] | 渲染设置纯值结构收敛与三档失效判定模型 |
//! | [`capabilities`] | 三态能力探测与环境/编译期支持查询 |
//! | [`sdf`] | 面向可缩放画布文本的精确欧氏距离变换 |
//! | [`pinyin`] | 全量汉字（全拼 + 6 套双拼 + 全拼/双拼首字母 + 多音字）运行时可调检索引擎 |
//! | [`search`] | 统一检索匹配器（多词 AND、多字段加权、高亮区间切片、安全护栏与查询缓存） |
//!
//! 此处所有模块均不依赖 GPU，使整个文本栈可在无显示器的 CI 环境中
//! 完成回归测试。

#![forbid(unsafe_op_in_unsafe_fn)]

// 零后端编译保护：必须至少启用一种文本光栅化后端。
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
pub mod glyph;
pub mod pinyin;
pub mod pinyin_data;
pub mod report;
pub mod sdf;
pub mod search;
pub mod selection;
pub mod settings;
pub mod shaping;
pub mod syntax;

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
    PositionedGlyph, ShapedText, SpanColor, SymbolFontPolicy, TextCacheStats, TextEngine, TextLine,
    TextSpan, TextStyle, WINDOWS_SYMBOL_FALLBACKS, WrappedText, cjk_family_for_locale,
};

// 亚像素相位档位运行期可切与整表失效支持。

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lib_exports_distance_field_and_composition() {
        let _ = DistanceFieldMode::Off;
        let _ = BlendSpace::Srgb;
        let _ = LayerMode::Direct;
    }
}
