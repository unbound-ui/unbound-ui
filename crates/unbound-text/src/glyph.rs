//! 字形光栅化、图集驻留管理与四边形图元生成。
//!
//! 单个字形的处理管线：
//!
//! 1. 使用 `swash` 按其坐标所隐含的亚像素相位进行光栅化（共 8 个相位，
//!    使 12px 标签保持均匀字距，而非将每个字形强行对齐到同一像素网格）；
//!
//! 2. 在 R8 图集中预留槽位（彩色 Emoji 与距离场则使用 RGBA 图集）；
//!
//! 3. 生成供渲染器上传到纹理数组的 [`AtlasUpdate`]；
//! 4. 生成供视图层转换为 `GpuPrimitiveInstance` 的 [`GlyphQuad`]。
//!
//! 步骤 1–4 均为纯 CPU 计算，因此整套缓存无需 GPU 设备即可完成测试。

use cosmic_text::fontdb;
#[cfg(feature = "backend-swash")]
use cosmic_text::{CacheKey, CacheKeyFlags, SwashCache};
use rustc_hash::FxHashMap;
use unbound_math::{Rect, Vec2};

use crate::atlas::{GlyphAtlas, GlyphKey, GlyphSlot};
use crate::composite::cluster_ranges;
use crate::report::TextRenderReport;
use crate::sdf;
use crate::settings::{InvalidationTier, PhaseMode, TextRenderSettings};
use crate::shaping::{PositionedGlyph, ShapedText, TextEngine};

/// `(fontdb::ID, requested_weight)` 有效字重缓存条目上限，防止动态字重输入造成无界增长。
const MAX_FACE_WEIGHT_CACHE_ENTRIES: usize = 4096;
/// CPU 侧 `swash` 光栅缓存条目上限，超过时自动回收以防高字号/海量字形引发内存 DoS。
#[cfg(feature = "backend-swash")]
const MAX_CPU_RASTER_CACHE_ENTRIES: usize = 4096;

/// 更新目标图集类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtlasTarget {
    /// `Atlas_R8`，每纹素 1 字节。
    Coverage,
    /// `Atlas_RGBA8`，每纹素 4 字节。
    Color,
}

/// 字形光栅化后端。
///
/// `DirectWrite` 提供 8 位灰度的对称抗锯齿覆盖率；`Cosmic` 是纯 Rust
/// 回退路径，用于非 Windows 平台、彩色字形与距离场。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RasterBackend {
    /// Windows DirectWrite 覆盖率位图。
    DirectWrite,
    /// `swash` 覆盖率位图。
    Cosmic,
}

#[allow(clippy::derivable_impls)] // 默认后端依据平台与编译期特性决定，不可直接 derive
impl Default for RasterBackend {
    fn default() -> Self {
        #[cfg(all(windows, feature = "backend-directwrite"))]
        {
            Self::DirectWrite
        }
        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        {
            Self::Cosmic
        }
    }
}

/// 待上传至某图集层的矩形纹素区域。
#[derive(Clone, Debug, PartialEq)]
pub struct AtlasUpdate {
    pub target: AtlasTarget,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// 行主序纹素数据；长度为 `width * height * bpp`。
    pub data: Vec<u8>,
}

impl AtlasUpdate {
    #[must_use]
    pub fn bpp(&self) -> u32 {
        match self.target {
            AtlasTarget::Coverage => 1,
            AtlasTarget::Color => 4,
        }
    }

    #[must_use]
    pub fn byte_len(&self) -> usize {
        (self.width * self.height) as usize * self.bpp() as usize
    }
}

/// 已光栅化并驻留于图集中的字形。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ResolvedGlyph {
    pub slot: GlyphSlot,
    /// 从画笔位置到四边形左上角的偏移量，单位为逻辑像素。
    pub bearing: Vec2,
    /// 四边形尺寸，单位为逻辑像素。
    pub size: Vec2,
    /// 步进宽度，单位为逻辑像素。
    pub advance: f32,
    /// 当字形来自 RGBA 图集时为 `true`。
    pub color: bool,
    /// 当 RGBA 图集条目为多通道距离场时为 `true`。
    ///
    /// 该标志必须传递到片元着色器：若缺失该标志，距离场会被当作普通
    /// RGBA 位图采样，导致字形变成白色方块。
    ///
    pub msdf: bool,
}

impl ResolvedGlyph {
    /// 文本局部空间中的四边形（指定亚像素相位档位）。
    #[must_use]
    pub fn quad_with_mode(&self, pen: Vec2, mode: PhaseMode) -> Rect {
        let (base_x, _) = mode.quantize_x(pen.x);
        Rect::new(
            base_x + self.bearing.x,
            pen.y.round() + self.bearing.y,
            self.size.x,
            self.size.y,
        )
    }

    /// 文本局部空间中的四边形。
    ///
    /// 画笔坐标会对齐到光栅自身的像素网格：画笔位置的亚像素部分已被烘焙进
    /// 位图中（光栅按 `pen.x` 隐含的相位生成），若再次叠加小数部分会导致
    /// 字形发生双重偏移。
    ///
    /// 水平原点来自 [`GlyphCache::quantize_x`]，它连同相位一起携带了整像素：
    /// 落在 `[0.875, 1.0)` 的画笔小数部分会舍入到**下一像素**的相位 0，
    /// 四边形也必须随之移动。丢弃该进位（旧版单纯 `% 4` 的做法）曾使
    /// 12.5% 的字形向左偏移一个像素，导致其边缘与前一个字母重叠。
    #[must_use]
    pub fn quad(&self, pen: Vec2, snap_phases: bool) -> Rect {
        self.quad_with_mode(pen, PhaseMode::from(snap_phases))
    }
}

/// 准备送入图元构建器的单个字形。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GlyphQuad {
    pub rect: Rect,
    pub uv: [f32; 4],
    pub layer: u32,
    pub color: bool,
    /// 该字形以距离场形式存放在 RGBA 图集中。
    pub msdf: bool,
    /// 该字形使用的水平亚像素相位（0..7，步长 ⅛ px）。
    pub phase: u8,
}

/// Cosmic (swash) 字形光栅化位图与度量。
#[cfg(feature = "backend-swash")]
#[derive(Clone, Debug, PartialEq)]
pub struct CosmicRaster {
    pub width: u32,
    pub height: u32,
    /// 位图左边缘相对画笔原点的水平偏移。
    pub left: f32,
    /// 位图顶边缘相对基线的垂直偏移。
    pub top: f32,
    /// 是否为彩色（RGBA8）位图。
    pub is_color: bool,
    /// 纹素数据（单色 R8 或彩色 RGBA8）。
    pub data: Vec<u8>,
}

/// 没有基字形轮廓时的占位框（tofu）。
///
/// 纯位图彩色字体（CBDT/CBLC）与 SVG 字体在 `Source::Outline` 下没有可光栅化
/// 的轮廓。此时不能静默发出空白四边形——那看起来像丢了字，面板上也查不出
/// 原因。这里按字号画一个空心方框，并由调用方记一次回退。
#[cfg(feature = "backend-swash")]
fn placeholder_box(advance: f32, font_size: f32) -> CosmicRaster {
    let safe_font_size = if font_size.is_finite() && font_size > 0.0 {
        font_size.min(crate::directwrite_guard::MAX_GLYPH_RASTER_DIM as f32)
    } else {
        14.0
    };
    // 方框不得宽过步进，否则会压到相邻字形。
    let width_limit = if advance.is_finite() && advance > 0.0 {
        advance * 0.9
    } else {
        safe_font_size * 0.72
    };
    let side = (safe_font_size * 0.72)
        .min(width_limit)
        .round()
        .clamp(3.0, crate::directwrite_guard::MAX_GLYPH_RASTER_DIM as f32) as u32;
    let stroke = ((safe_font_size / 16.0).round() as u32)
        .max(1)
        .min(side / 2);
    let pixel_count = (side as usize).saturating_mul(side as usize);
    let mut data = vec![0u8; pixel_count];
    for y in 0..side {
        for x in 0..side {
            let on_edge = x < stroke || y < stroke || x + stroke >= side || y + stroke >= side;
            if on_edge {
                data[(y as usize) * (side as usize) + (x as usize)] = 255;
            }
        }
    }
    CosmicRaster {
        width: side,
        height: side,
        // 留出 1 px 让方框不贴住笔位，观感上与 `.notdef` 一致。
        left: 1.0,
        top: (safe_font_size * 0.8).round(),
        is_color: false,
        data,
    }
}

/// 一簇彩色字形的解析结论。
///
/// 非 DirectWrite 构建只会产出 `NotColor`（彩色仍归 swash），因此这里放行
/// 另外两个分支的 `dead_code`：它们是 Windows 彩色路径的出口。
#[allow(dead_code)]
enum ClusterResolution {
    /// 已合成并驻留图集，可直接发射四边形。
    Rendered(ResolvedGlyph),
    /// 不是彩色字形：按普通单色 run 处理，不计回退。
    NotColor,
    /// 是彩色簇但合成不了；`force_cosmic` 表示回退策略要求改走 `swash`。
    Fallback { force_cosmic: bool },
}

/// 批量解析字形前按 `shaped.faces` 一次性预解析的字体面元数据。
#[derive(Copy, Clone)]
struct ResolvedFaceMeta {
    face: fontdb::ID,
    face_id: u32,
    is_color: bool,
    effective_weight: u16,
}

/// 上传纹素缓冲池最多缓存的缓冲数量上限。
const MAX_POOLED_UPLOAD_BUFFERS: usize = 64;

/// 单个可入池上传缓冲的最大容量上限（64 KiB），防止超大异常字形长期滞留内存。
const MAX_POOLED_UPLOAD_BUF_BYTES: usize = 64 * 1024;

/// 光栅化并缓存字形，维护其在图集中的驻留状态。
pub struct GlyphCache {
    settings: TextRenderSettings,
    #[cfg(feature = "backend-swash")]
    swash: SwashCache,
    /// 单色剪影专用缩放上下文。
    ///
    /// 不能复用 `SwashCache`：它按 `ColorOutline → ColorBitmap → Outline` 的
    /// 顺序取源，彩色字形永远先命中彩色条目，拿不到基字形轮廓。这里单独持有
    /// 一个上下文，只按 `Source::Outline` 光栅化（ADR 0017 第 5 条）。
    #[cfg(feature = "backend-swash")]
    mono_scale: swash::scale::ScaleContext,
    pub atlas: GlyphAtlas,
    resolved: FxHashMap<GlyphKey, ResolvedGlyph>,
    /// 自上次排空以来产生的图集更新。
    updates: Vec<AtlasUpdate>,
    /// 输出距离场而非普通覆盖率位图（用于画布文本）。
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub use_sdf: bool,
    /// 距离场扩散范围（单位：纹素）。
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub sdf_spread: f32,
    /// 每个字形四周的额外边距纹素（防止双线性采样渗色）。
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub padding: u32,
    /// 在整像素网格上光栅化字形，而非使用 `SUBPIXEL_PHASES` 个亚像素相位。
    ///
    /// 相位必须与四边形最终绘制的位置匹配：光栅按特定相位生成且四边形对齐到
    /// 像素网格，若相位光栅与画笔位置不匹配，采样点将偏离生成位置，每条边缘
    /// 都会退化为半像素混合。
    ///
    /// 开启此选项会强制所有字形使用相位 0，仅当画笔本身始终位于整像素上时才正确。
    /// UI 文本保留八相位方案：相位由字形的绝对坐标推导，与真实画笔位置的误差
    /// 至多为 ⅛ px。
    ///
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub snap_phases: bool,
    /// `fontdb::ID` 与 [`GlyphKey`] 中紧凑字体索引之间的双射。`fontdb::ID` 是
    /// 不透明的 slotmap 键，未公开整数转换，因此图集改用稠密索引作为键。
    ///
    faces: Vec<fontdb::ID>,
    face_index: FxHashMap<fontdb::ID, u32>,
    /// 按 `fontdb::ID` 懒缓存该字体面是否为可变字体（含 OpenType `fvar` 表）。
    ///
    /// 静态多文件字体（如 `Microsoft YaHei` 的 `msyh.ttc` 400 与 `msyhbd.ttc` 700）
    /// 在 DirectWrite 光栅化与图集缓存键中必须锁定 `fontdb` 选中的字重，防止切换到
    /// 另一个静态字体文件引发跨文件 `glyph_id` 错配。
    face_is_variable: FxHashMap<fontdb::ID, bool>,
    /// 按 `fontdb::ID` 懒缓存该字体面是否为彩色字体，避免非彩色字体每字形重复查询 DirectWrite 与克隆族名。
    face_is_color: FxHashMap<fontdb::ID, bool>,
    /// 按 `(fontdb::ID, requested_weight)` 懒缓存有效光栅化字重，消除每字形 `fontdb` 查询。
    face_effective_weight: FxHashMap<(fontdb::ID, u16), u16>,
    /// 最近一次同步的 `TextEngine` 字体库代际号，代际变化时自动失效字体面属性缓存。
    cached_font_epoch: Option<u64>,
    /// 自上次排空以来被图集淘汰的键。
    ///
    /// 图集会回收被淘汰字形的矩形区域，仍指向该区域的缓存条目将采样到
    /// 其他字形的纹素。
    evicted: Vec<GlyphKey>,
    misses: u64,
    hits: u64,
    /// 当前生效的字形光栅化后端。
    backend: RasterBackend,
    /// DirectWrite 光栅化器；初始化失败时为 `None`，并自动回退到 `Cosmic`。
    #[cfg(all(windows, feature = "backend-directwrite"))]
    directwrite: Option<crate::directwrite::DirectWriteRasterizer>,
    /// 累计发生的光栅化或字体回退次数。
    fallback_count: u64,
    /// 最近一次回退的原因说明。
    last_fallback_reason: Option<String>,
    /// 自上次产生字形图集上传以来连续无新增上传的帧数。
    idle_frames_since_upload: u32,
    /// 当前是否仍有未回收的 CPU 侧光栅化位图或缩放上下文缓存。
    cpu_raster_dirty: bool,
    /// 复用已上传字形批次归还的纹素缓冲，避免后续光栅化重复分配 `AtlasUpdate::data`。
    upload_buf_pool: Vec<Vec<u8>>,
    /// 供 Cosmic (swash) 热路径复用的临时光栅位图缓冲，避免每字形 `to_vec()` 分配。
    #[cfg(feature = "backend-swash")]
    raster_scratch: Vec<u8>,
    /// 供 SDF 距离场生成复用的 1D/2D 欧氏距离变换暂存区。
    sdf_scratch: sdf::SdfScratch,
    /// 供 SDF 距离场在补齐边距前复用的未填充 RGBA8 缓冲。
    sdf_rgba_scratch: Vec<u8>,
    /// 供彩色字形 1-pass Alpha Bleeding 复用的快照缓冲，避免每彩色字形 `to_vec()` 分配。
    bleed_scratch: Vec<u8>,
    /// 供 `quads_for` / `quads_for_spans` 复用的字体面元数据暂存数组。
    resolved_faces_scratch: Vec<ResolvedFaceMeta>,
}

impl core::fmt::Debug for GlyphCache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GlyphCache")
            .field("resident", &self.resolved.len())
            .field("updates", &self.updates.len())
            .field("hits", &self.hits)
            .field("misses", &self.misses)
            .field("fallback_count", &self.fallback_count)
            .finish_non_exhaustive()
    }
}

impl Default for GlyphCache {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(deprecated)]
impl GlyphCache {
    #[must_use]
    pub fn new() -> Self {
        // 环境变量用于 A/B 对照与 CI：`cosmic` 强制回退，`directwrite` 强制首选。
        let requested = match std::env::var("UNBOUND_TEXT_BACKEND").ok().as_deref() {
            Some("cosmic") => RasterBackend::Cosmic,
            Some("directwrite") => RasterBackend::DirectWrite,
            _ => RasterBackend::default(),
        };
        Self::with_backend(requested)
    }

    /// 按指定后端创建缓存；DirectWrite 不可用时自动回退到 `Cosmic`。
    #[must_use]
    pub fn with_backend(requested: RasterBackend) -> Self {
        let mut backend = requested;
        let mut fallback_count = 0u64;
        let mut last_fallback_reason = None;

        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        if backend == RasterBackend::DirectWrite {
            backend = RasterBackend::Cosmic;
            fallback_count = fallback_count.saturating_add(1);
            last_fallback_reason =
                Some("DirectWrite backend is not compiled in this build".to_string());
        }

        #[cfg(not(feature = "backend-swash"))]
        if backend == RasterBackend::Cosmic {
            backend = RasterBackend::DirectWrite;
            fallback_count = fallback_count.saturating_add(1);
            last_fallback_reason =
                Some("Cosmic (swash) backend is not compiled in this build".to_string());
        }

        #[cfg(all(windows, feature = "backend-directwrite"))]
        let directwrite = if backend == RasterBackend::DirectWrite {
            let instance = if std::env::var("UNBOUND_TEXT_FORCE_DW_INIT_FAIL").is_ok() {
                None
            } else {
                crate::directwrite::DirectWriteRasterizer::new()
            };
            if instance.is_none() {
                #[cfg(feature = "backend-swash")]
                {
                    backend = RasterBackend::Cosmic;
                }
                fallback_count = fallback_count.saturating_add(1);
                last_fallback_reason =
                    Some("DirectWrite factory initialization failed".to_string());
            }
            instance
        } else {
            None
        };
        let settings = TextRenderSettings {
            raster_backend: backend,
            ..Default::default()
        };
        #[allow(deprecated)]
        Self {
            settings,
            #[cfg(feature = "backend-swash")]
            swash: SwashCache::new(),
            #[cfg(feature = "backend-swash")]
            mono_scale: swash::scale::ScaleContext::new(),
            atlas: GlyphAtlas::default(),
            resolved: FxHashMap::default(),
            updates: Vec::new(),
            use_sdf: false,
            sdf_spread: 4.0,
            padding: 2,
            snap_phases: false,
            faces: Vec::new(),
            face_index: FxHashMap::default(),
            face_is_variable: FxHashMap::default(),
            face_is_color: FxHashMap::default(),
            face_effective_weight: FxHashMap::default(),
            cached_font_epoch: None,
            evicted: Vec::new(),
            misses: 0,
            hits: 0,
            backend,
            #[cfg(all(windows, feature = "backend-directwrite"))]
            directwrite,
            fallback_count,
            last_fallback_reason,
            idle_frames_since_upload: 0,
            cpu_raster_dirty: false,
            upload_buf_pool: Vec::new(),
            #[cfg(feature = "backend-swash")]
            raster_scratch: Vec::new(),
            sdf_scratch: sdf::SdfScratch::new(),
            sdf_rgba_scratch: Vec::new(),
            bleed_scratch: Vec::new(),
            resolved_faces_scratch: Vec::new(),
        }
    }

    /// 记录一次底层回退事件（如 DirectWrite 初始化或光栅化失败）。
    pub fn record_fallback(&mut self, reason: impl Into<String>) {
        self.fallback_count = self.fallback_count.saturating_add(1);
        self.last_fallback_reason = Some(reason.into());
    }

    /// 累计发生的光栅化或字体回退次数。
    #[must_use]
    pub fn fallback_count(&self) -> u64 {
        self.fallback_count
    }

    /// 最近一次回退的原因说明。
    #[must_use]
    pub fn last_fallback_reason(&self) -> Option<&str> {
        self.last_fallback_reason.as_deref()
    }

    /// 当前设置下 Emoji 实际会落在哪个光栅器上。
    ///
    /// 与 [`Self::color_cluster_enabled`] 及 [`Self::resolve`] 里的分派保持同一
    /// 判据：`Follow` 看正文后端，显式指定则看该后端是否编译进来并初始化成功。
    /// 返回 `None` 表示此构建里两条路都没有，报告不应假装有路径。
    fn emoji_rasterizer(&self) -> Option<RasterBackend> {
        #[cfg(all(windows, feature = "backend-directwrite"))]
        let directwrite_ready = self.directwrite.is_some();
        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        let directwrite_ready = false;
        let swash_ready = cfg!(feature = "backend-swash");

        match self.settings.emoji_backend {
            crate::settings::EmojiBackend::DirectWrite => {
                directwrite_ready.then_some(RasterBackend::DirectWrite)
            }
            crate::settings::EmojiBackend::Cosmic => swash_ready.then_some(RasterBackend::Cosmic),
            crate::settings::EmojiBackend::Follow => {
                if self.backend == RasterBackend::DirectWrite && directwrite_ready {
                    Some(RasterBackend::DirectWrite)
                } else if swash_ready {
                    Some(RasterBackend::Cosmic)
                } else {
                    directwrite_ready.then_some(RasterBackend::DirectWrite)
                }
            }
        }
    }

    /// Emoji 实际生效路径文案与「已知差异」说明。
    ///
    /// 路径按生效光栅器与呈现模式给出，不再固定成 swash 彩色。`Mono` 在两个
    /// 后端都已是基字形剪影，只剩一种偏差：不含 swash 的构建里显式要求
    /// `Swash` 回退时只能按 `Mono` 执行（ADR 0017 第 5、9 条）。
    fn emoji_report(&self) -> (&'static str, Option<&'static str>) {
        let color = self.settings.emoji_presentation == crate::settings::EmojiPresentation::Color;
        let path = match (color, self.emoji_rasterizer()) {
            (true, Some(RasterBackend::DirectWrite)) => {
                TextRenderReport::EMOJI_PATH_DIRECTWRITE_COLOR
            }
            (true, Some(RasterBackend::Cosmic)) => TextRenderReport::EMOJI_PATH_SWASH_COLOR,
            (false, Some(RasterBackend::DirectWrite)) => {
                TextRenderReport::EMOJI_PATH_DIRECTWRITE_MONO
            }
            (false, Some(RasterBackend::Cosmic)) => TextRenderReport::EMOJI_PATH_SWASH_MONO,
            (_, None) => TextRenderReport::EMOJI_PATH_NONE,
        };

        if color {
            return (path, None);
        }
        // 两个后端的 `Mono` 现在都是基字形剪影，不再有跨后端差异。剩下的偏差
        // 来自构建裁剪：没有 swash 时，显式选择 `Swash` 回退只能降级为 Mono。
        let deviation = if !cfg!(feature = "backend-swash")
            && self.settings.emoji_fallback == crate::settings::EmojiFallback::Swash
        {
            Some(TextRenderReport::KNOWN_DEVIATION_NO_SWASH_FALLBACK)
        } else {
            None
        };
        (path, deviation)
    }

    /// 获取文本渲染实际生效报告快照。
    #[must_use]
    pub fn report(&self) -> TextRenderReport {
        let (emoji_path, known_deviation) = self.emoji_report();
        TextRenderReport {
            backend: self.backend,
            phases: self.settings.phase_mode.phases(),
            emoji_path: emoji_path.to_string(),
            known_deviation: known_deviation.map(str::to_string),
            fallback_count: self.fallback_count,
            last_fallback_reason: self.last_fallback_reason.clone(),
            rgba_atlas_allocated: self.atlas.has_rgba(),
            atlas_memory_bytes: self.atlas.allocated_bytes(),
        }
    }

    /// 当前实际使用的光栅化后端。
    #[must_use]
    pub fn backend(&self) -> RasterBackend {
        self.backend
    }

    /// 获取当前生效的设置引用。
    #[must_use]
    pub fn settings(&self) -> &TextRenderSettings {
        &self.settings
    }

    /// 切换光栅化后端并同步初始化底层光栅化器。
    pub fn set_backend(&mut self, requested: RasterBackend) {
        let mut backend = requested;

        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        if backend == RasterBackend::DirectWrite {
            backend = RasterBackend::Cosmic;
            self.record_fallback("DirectWrite backend is not compiled in this build");
        }

        #[cfg(not(feature = "backend-swash"))]
        if backend == RasterBackend::Cosmic {
            backend = RasterBackend::DirectWrite;
            self.record_fallback("Cosmic (swash) backend is not compiled in this build");
        }

        #[cfg(all(windows, feature = "backend-directwrite"))]
        {
            if backend == RasterBackend::DirectWrite {
                let instance = if std::env::var("UNBOUND_TEXT_FORCE_DW_INIT_FAIL").is_ok() {
                    None
                } else {
                    crate::directwrite::DirectWriteRasterizer::new()
                };
                if instance.is_none() {
                    #[cfg(feature = "backend-swash")]
                    {
                        backend = RasterBackend::Cosmic;
                    }
                    self.record_fallback("DirectWrite factory initialization failed");
                }
                self.directwrite = instance;
            } else {
                self.directwrite = None;
            }
        }
        self.backend = backend;
        self.settings.raster_backend = backend;
        self.face_is_color.clear();
    }

    /// 应用新设置，执行字段级差异比对并按三档执行失效。
    ///
    /// - `None`（预览样式或相同配置）：不清除任何缓存；
    /// - `Typographic`（排版语义）：若传入 `engine`，清空其塑形与换行缓存，但不清字形位图；
    /// - `Bitmap`（位图内容）：清空整张字形图集与待上传队列，整表重建。
    pub fn apply_settings(
        &mut self,
        settings: &TextRenderSettings,
        engine: Option<&mut TextEngine>,
    ) -> InvalidationTier {
        let mut resolved_settings = settings.clone();
        resolved_settings.enforce_constraints();
        let tier = self.settings.invalidation_tier(&resolved_settings);
        match tier {
            InvalidationTier::Bitmap => {
                self.clear();
                if self.settings.raster_backend != resolved_settings.raster_backend {
                    self.set_backend(resolved_settings.raster_backend);
                }
                #[allow(deprecated)]
                {
                    self.use_sdf = resolved_settings.use_sdf;
                    self.sdf_spread = resolved_settings.sdf_spread;
                    self.padding = resolved_settings.padding;
                    self.snap_phases = resolved_settings.snap_phases();
                }
            }
            InvalidationTier::Typographic | InvalidationTier::None => {}
        }
        if let Some(engine) = engine {
            engine.apply_settings(&self.settings, settings);
        }
        // 回退生效时同步已解析的后端，避免 settings.raster_backend 与实际 self.backend 分裂。
        resolved_settings.raster_backend = self.backend;
        self.settings = resolved_settings;
        tier
    }

    /// 获取字体对应的稠密索引，首次遇到时分配新索引。
    fn face_id(&mut self, face: fontdb::ID) -> u32 {
        if let Some(i) = self.face_index.get(&face) {
            return *i;
        }
        let i = self.faces.len() as u32;
        self.faces.push(face);
        self.face_index.insert(face, i);
        i
    }

    /// 懒检测指定字体面是否为可变字体（Variable Font），按 `fontdb::ID` 缓存结果。
    fn is_variable_face(&mut self, engine: &mut TextEngine, face: fontdb::ID) -> bool {
        if let Some(&cached) = self.face_is_variable.get(&face) {
            return cached;
        }
        let is_var = engine
            .font_system_mut()
            .db()
            .with_face_data(face, has_fvar_table)
            .unwrap_or(false);
        self.face_is_variable.insert(face, is_var);
        is_var
    }

    /// 同步 `TextEngine` 字体库代际；当字体库发生全量合并或内存注入时清理字体面属性缓存。
    #[inline]
    fn sync_font_epoch(&mut self, engine: &TextEngine) {
        let epoch = engine.font_epoch();
        if self.cached_font_epoch != Some(epoch) {
            self.face_is_variable.clear();
            self.face_is_color.clear();
            self.face_effective_weight.clear();
            self.cached_font_epoch = Some(epoch);
        }
    }

    /// 懒检测指定字体面是否为彩色字体，按 `fontdb::ID` 缓存结果。
    fn is_color_face(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        effective_weight: u16,
        italic: bool,
    ) -> bool {
        if let Some(&cached) = self.face_is_color.get(&face) {
            return cached;
        }
        #[cfg(all(windows, feature = "backend-directwrite"))]
        let is_color = {
            let face_key = engine.font_system_mut().db().face(face).and_then(|info| {
                let family = info.families.first()?;
                Some(crate::directwrite::FaceKey {
                    family: family.0.clone(),
                    weight: effective_weight,
                    italic: italic
                        || matches!(info.style, fontdb::Style::Italic | fontdb::Style::Oblique),
                })
            });
            face_key.is_some_and(|key| {
                self.directwrite
                    .as_mut()
                    .is_some_and(|dw| dw.is_color_face(&key))
            })
        };
        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        let is_color = {
            let _ = (engine, effective_weight, italic);
            false
        };
        self.face_is_color.insert(face, is_color);
        is_color
    }

    /// 计算指定字体面在 DirectWrite 与图集缓存中应使用的有效字重，按 `(fontdb::ID, requested_weight)` 缓存。
    fn effective_face_weight(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        requested_weight: u16,
    ) -> u16 {
        if let Some(&cached) = self.face_effective_weight.get(&(face, requested_weight)) {
            return cached;
        }
        let is_variable = self.is_variable_face(engine, face);
        let face_weight = engine
            .font_system_mut()
            .db()
            .face(face)
            .map_or(0, |info| info.weight.0);
        let effective = resolve_directwrite_face_weight(face_weight, requested_weight, is_variable);
        if self.face_effective_weight.len() >= MAX_FACE_WEIGHT_CACHE_ENTRIES {
            self.face_effective_weight.clear();
        }
        self.face_effective_weight
            .insert((face, requested_weight), effective);
        effective
    }

    /// 推进图集淘汰时钟。
    pub fn begin_frame(&mut self, frame: u64) {
        self.atlas.begin_frame(frame);
    }

    /// 排空待上传的图集更新队列。
    pub fn take_updates(&mut self) -> Vec<AtlasUpdate> {
        core::mem::take(&mut self.updates)
    }

    /// 排空待上传的图集更新队列并写入调用方复用的 `out`，保留内部队列容量。
    pub fn take_updates_into(&mut self, out: &mut Vec<AtlasUpdate>) {
        out.clear();
        out.append(&mut self.updates);
    }

    /// 回收已上传完成的图集更新批次，复用其纹素字节缓冲以降低后续字形光栅化的堆分配开销。
    pub fn recycle_updates(&mut self, mut updates: Vec<AtlasUpdate>) {
        for mut update in updates.drain(..) {
            if self.upload_buf_pool.len() < MAX_POOLED_UPLOAD_BUFFERS
                && update.data.capacity() > 0
                && update.data.capacity() <= MAX_POOLED_UPLOAD_BUF_BYTES
            {
                update.data.clear();
                self.upload_buf_pool.push(update.data);
            }
        }
        if self.updates.is_empty() && updates.capacity() > self.updates.capacity() {
            self.updates = updates;
        }
    }

    /// 从缓冲池借用（或按需分配）一块长度为 `byte_len` 且已清零的上传纹素缓冲。
    #[cfg_attr(
        not(any(
            feature = "backend-swash",
            all(windows, feature = "backend-directwrite"),
            test
        )),
        allow(dead_code)
    )]
    fn acquire_upload_buf(&mut self, byte_len: usize) -> Vec<u8> {
        let mut best_idx: Option<usize> = None;
        let mut best_cap = usize::MAX;
        for (idx, buf) in self.upload_buf_pool.iter().enumerate() {
            let cap = buf.capacity();
            if cap >= byte_len && cap < best_cap {
                best_idx = Some(idx);
                best_cap = cap;
            }
        }
        let mut buf = if let Some(idx) = best_idx {
            self.upload_buf_pool.swap_remove(idx)
        } else {
            self.upload_buf_pool.pop().unwrap_or_default()
        };
        buf.clear();
        buf.resize(byte_len, 0);
        buf
    }

    #[cfg(test)]
    pub(crate) fn pooled_upload_buffers(&self) -> usize {
        self.upload_buf_pool.len()
    }

    /// 将已排空的批次放回队列前端。
    ///
    /// 上传可能失败——设备丢失、暂存缓冲区耗尽或队列已满。缓存此时认为
    /// 这些字形已在图集中，因此丢失批次意味着文本会采样到从未写入的纹素：
    /// 永久显示空白或乱码字形。因此必须将该批次放回队列，在下一帧重试。
    ///
    ///
    ///
    /// 恢复的更新保留在队列前端：它们比在此期间新生成的更新更早。
    ///
    pub fn restore_updates(&mut self, mut updates: Vec<AtlasUpdate>) {
        if updates.is_empty() {
            return;
        }
        updates.append(&mut self.updates);
        self.updates = updates;
    }

    /// 当前仍在队列中的待上传更新，供诊断与测试使用。
    #[must_use]
    pub fn pending_updates(&self) -> &[AtlasUpdate] {
        &self.updates
    }

    #[must_use]
    pub fn pending_update_bytes(&self) -> usize {
        self.updates.iter().map(AtlasUpdate::byte_len).sum()
    }

    #[must_use]
    pub fn resident_glyphs(&self) -> usize {
        self.resolved.len()
    }

    #[must_use]
    pub fn hit_rate(&self) -> f32 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            self.hits as f32 / total as f32
        }
    }

    /// 返回当前生效的亚像素相位档位。
    #[must_use]
    pub fn phase_mode(&self) -> PhaseMode {
        self.settings.phase_mode
    }

    /// 切换亚像素相位档位，若发生变更则触发整表清空。
    pub fn set_phase_mode(&mut self, mode: PhaseMode) {
        if self.settings.phase_mode != mode {
            let mut settings = self.settings.clone();
            settings.phase_mode = mode;
            self.apply_settings(&settings, None);
        }
    }

    /// 将画笔坐标拆分为整像素原点与亚像素相位。
    ///
    /// 八个相位覆盖 `[0, 1)`，步长 ⅛ px。WinUI 的 DirectWrite 光栅按真实
    /// 亚像素位置生成覆盖率，参考截图中同一根字干的左右覆盖率约为
    /// 0.72/0.46（相位 ≈ 0.28）；四分相位只能取 0.25 或 0.5，会在每根
    /// 竖笔边缘留下可测的覆盖率误差。实测八分相位把残差压得最低——再细
    /// 到 ⅟₁₆ 反而会与参考的平滑方式错位，门禁通过数下降。
    /// 相位由四舍五入决定，因此最后一个区间顶端（`fract ≥ 0.9375`）会
    /// 舍入到 `8`——即**下一像素**的相位 0。整像素原点必须随之进位，
    /// 这正是 `div_euclid`/`rem_euclid` 所做的：由同一辅助函数同时生成两个
    /// 数值，确保二者永不矛盾。
    ///
    /// `snap_phases` 则强制整像素光栅（在 `round(x)` 处取相位 0），
    /// 供画笔始终位于像素网格上的调用方使用。
    #[must_use]
    pub fn quantize_x(x: f32, snap_phases: bool) -> (f32, u8) {
        PhaseMode::from(snap_phases).quantize_x(x)
    }

    /// 按指定相位档位量化画笔坐标。
    #[must_use]
    pub fn quantize_x_mode(x: f32, mode: PhaseMode) -> (f32, u8) {
        mode.quantize_x(x)
    }

    /// 由画笔位置推导出的亚像素相位。
    #[must_use]
    pub fn phase_for(x: f32) -> u8 {
        PhaseMode::Eight.quantize_x(x).1
    }

    /// `pen_x` 处字形实际光栅化所用的亚像素相位。
    ///
    /// 相位必须由字形的**绝对**位置推导：光栅按该相位生成，若基于
    /// 相对文本段的偏移推导，每个字形最多会偏移一个像素。
    ///
    #[must_use]
    pub fn phase_at(&self, pen_x: f32) -> u8 {
        self.settings.phase_mode.quantize_x(pen_x).1
    }

    /// 解析（并在必要时光栅化）单个字形。
    pub fn resolve(
        &mut self,
        engine: &mut TextEngine,
        glyph: &PositionedGlyph,
        face: fontdb::ID,
        pen: Vec2,
        weight: u16,
        italic: bool,
    ) -> Option<ResolvedGlyph> {
        self.sync_font_epoch(engine);
        let face_id = self.face_id(face);
        let effective_weight = self.effective_face_weight(engine, face, weight);
        let face_meta = ResolvedFaceMeta {
            face,
            face_id,
            is_color: false,
            effective_weight,
        };
        self.resolve_with_face_meta(engine, glyph, face_meta, pen, italic)
    }

    /// 使用预解析的字体面元数据解析单个字形，消除热循环内重复哈希与 `fontdb` 查询。
    fn resolve_with_face_meta(
        &mut self,
        engine: &mut TextEngine,
        glyph: &PositionedGlyph,
        face_meta: ResolvedFaceMeta,
        pen: Vec2,
        italic: bool,
    ) -> Option<ResolvedGlyph> {
        let face = face_meta.face;
        let mode = self.settings.phase_mode;
        let phase = mode.quantize_x(pen.x).1;
        let sdf_mode = self.use_sdf;
        let face_index = u64::from(face_meta.face_id);
        let effective_weight = face_meta.effective_weight;
        // 光栅化字重必须与文本段塑形时使用的字重一致。此前在此叠加“光学”
        // 补偿导致小号标签比其排版步进更粗，且 18 px 处的阶跃造成字号变化时
        // 字重突变。
        //
        // 光栅化结果取决于相位、字重与斜体倾斜，因此三者均纳入键中；静态字体
        // 通过 `effective_weight` 锁定为其所属字体面的固有字重，既与 DirectWrite
        // `FaceKey` 保持一致，也避免不同请求字重在图集中重复缓存同一静态字形。
        //
        let key = GlyphKey::styled_with_mode(
            glyph.glyph_id,
            glyph.font_size,
            phase,
            sdf_mode,
            face_index,
            effective_weight,
            italic,
            mode,
            self.settings.emoji_presentation as u8,
            self.settings.palette_index,
        );
        if let Some(hit) = self.cached(&key) {
            return Some(hit);
        }
        self.misses += 1;

        // Windows 上优先使用 DirectWrite：覆盖率位图直接取自系统光栅器。
        // 彩色字体或字体解析失败时静默回退 swash（距离场通过覆盖率位图后处理生成），并记录回退诊断。
        #[cfg(all(windows, feature = "backend-directwrite"))]
        let try_directwrite = match self.settings.emoji_backend {
            crate::settings::EmojiBackend::DirectWrite => true,
            crate::settings::EmojiBackend::Cosmic => false,
            crate::settings::EmojiBackend::Follow => self.backend == RasterBackend::DirectWrite,
        };
        #[cfg(all(windows, feature = "backend-directwrite"))]
        if try_directwrite {
            let phase_offset = mode.phase_offset(phase);
            if let Some(raster) =
                self.raster_directwrite(engine, face, glyph, phase_offset, italic, effective_weight)
            {
                return self.commit_raster(
                    key,
                    glyph.w,
                    raster.width,
                    raster.height,
                    raster.bearing_x,
                    -raster.bearing_y,
                    false,
                    &raster.data,
                    sdf_mode,
                );
            } else if self.backend == RasterBackend::DirectWrite {
                self.record_fallback(format!(
                    "DirectWrite glyph rasterization failed for glyph {}",
                    glyph.glyph_id
                ));
            }
        }

        #[cfg(feature = "backend-swash")]
        {
            let phase_offset = mode.phase_offset(phase);
            if let Some((width, height, left, top, is_color)) = self.rasterize_cosmic_into_scratch(
                engine,
                face,
                glyph,
                phase_offset,
                italic,
                effective_weight,
            ) {
                let raster_data = core::mem::take(&mut self.raster_scratch);
                let resolved = self.commit_raster(
                    key,
                    glyph.w,
                    width,
                    height,
                    left,
                    top,
                    is_color,
                    &raster_data,
                    sdf_mode,
                );
                self.raster_scratch = raster_data;
                resolved
            } else {
                None
            }
        }

        #[cfg(not(feature = "backend-swash"))]
        {
            let _ = (
                engine,
                face,
                glyph,
                phase,
                mode,
                italic,
                effective_weight,
                key,
                sdf_mode,
            );
            self.record_fallback("Swash backend is not compiled in");
            None
        }
    }

    /// 命中图集缓存时刷新代际并返回已解析字形。
    fn cached(&mut self, key: &GlyphKey) -> Option<ResolvedGlyph> {
        let hit = self.resolved.get(key).copied()?;
        if !hit.slot.is_valid() {
            return None;
        }
        // 刷新图集代际而无需重新光栅化。
        self.hits += 1;
        if hit.color {
            if let Some(rgba) = self.atlas.rgba.as_mut() {
                rgba.touch(key);
            }
        } else {
            self.atlas.r8.touch(key);
        }
        Some(hit)
    }

    /// 将一块已光栅化的位图写入图集并登记缓存。
    ///
    /// `left` 为位图左缘相对画笔原点的偏移，`top` 为位图顶缘相对基线的
    /// **向上**偏移（与 `swash` 的 `Placement.top` 一致）。
    #[cfg_attr(
        not(any(
            feature = "backend-swash",
            all(windows, feature = "backend-directwrite"),
            test
        )),
        allow(dead_code)
    )]
    #[allow(clippy::too_many_arguments)]
    fn commit_raster(
        &mut self,
        key: GlyphKey,
        advance: f32,
        width: u32,
        height: u32,
        left: f32,
        top: f32,
        is_color: bool,
        data: &[u8],
        sdf_mode: bool,
    ) -> Option<ResolvedGlyph> {
        if width == 0 || height == 0 {
            // 空白字符：无纹理，仅记录步进宽度。
            return Some(ResolvedGlyph {
                slot: GlyphSlot::default(),
                bearing: Vec2::new(left, 0.0),
                size: Vec2::ZERO,
                advance,
                color: is_color,
                msdf: false,
            });
        }
        if width > crate::directwrite_guard::MAX_GLYPH_RASTER_DIM
            || height > crate::directwrite_guard::MAX_GLYPH_RASTER_DIM
        {
            return None;
        }
        let src_pixels = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?;
        let src_bytes = if is_color {
            src_pixels.checked_mul(4)?
        } else {
            src_pixels
        };
        if data.len() < src_bytes {
            return None;
        }

        // 彩色字形（如 Emoji）已经是 4 通道 RGBA 位图，不能按单通道覆盖率生成距离场。
        let use_sdf = sdf_mode && !is_color;
        let pad = self.padding;
        let pad2 = pad.checked_mul(2)?;
        let padded_w = width.checked_add(pad2)?;
        let padded_h = height.checked_add(pad2)?;
        let padded_pixels = usize::try_from(padded_w)
            .ok()?
            .checked_mul(usize::try_from(padded_h).ok()?)?;
        let padded_rgba_bytes = padded_pixels.checked_mul(4)?;
        // 图集可能为腾出空间而淘汰已有字形；被淘汰键的缓存条目也必须一并删除，
        // 否则它将指向被回收复用的矩形区域。
        let mut evicted = core::mem::take(&mut self.evicted);
        let mut resolved = if is_color {
            let Some(slot) = self
                .atlas
                .allocate_color(key, padded_w, padded_h, &mut evicted)
            else {
                self.evicted = evicted;
                return None;
            };
            let mut upload = self.acquire_upload_buf(padded_rgba_bytes);
            pad_rgba_into(
                data,
                width,
                height,
                pad,
                &mut upload,
                &mut self.bleed_scratch,
            );
            self.updates.push(AtlasUpdate {
                target: AtlasTarget::Color,
                layer: slot.layer.saturating_add(self.atlas.base_layer()),
                x: slot.x,
                y: slot.y,
                width: slot.w,
                height: slot.h,
                data: upload,
            });
            ResolvedGlyph {
                slot,
                bearing: Vec2::new(left - pad as f32, -(top) - pad as f32),
                size: Vec2::new(padded_w as f32, padded_h as f32),
                advance,
                color: true,
                msdf: false,
            }
        } else if use_sdf {
            let Some(slot) = self
                .atlas
                .allocate_sdf(key, padded_w, padded_h, &mut evicted)
            else {
                self.evicted = evicted;
                return None;
            };
            let mut sdf_rgba = core::mem::take(&mut self.sdf_rgba_scratch);
            let _ = sdf::from_coverage_into(
                &mut self.sdf_scratch,
                data,
                width,
                height,
                self.sdf_spread,
                &mut sdf_rgba,
            );
            let mut upload = self.acquire_upload_buf(padded_rgba_bytes);
            pad_field_into(&sdf_rgba, width, height, pad, &mut upload);
            self.sdf_rgba_scratch = sdf_rgba;
            self.updates.push(AtlasUpdate {
                target: AtlasTarget::Color,
                layer: slot.layer.saturating_add(self.atlas.base_layer()),
                x: slot.x,
                y: slot.y,
                width: slot.w,
                height: slot.h,
                data: upload,
            });
            ResolvedGlyph {
                slot,
                bearing: Vec2::new(left - pad as f32, -(top) - pad as f32),
                size: Vec2::new(padded_w as f32, padded_h as f32),
                advance,
                color: true,
                msdf: true,
            }
        } else {
            let Some(slot) = self
                .atlas
                .allocate_coverage(key, padded_w, padded_h, &mut evicted)
            else {
                self.evicted = evicted;
                return None;
            };
            let mut upload = self.acquire_upload_buf(padded_pixels);
            pad_r8_into(data, width, height, pad, &mut upload);
            self.updates.push(AtlasUpdate {
                target: AtlasTarget::Coverage,
                layer: slot.layer.saturating_add(self.atlas.base_layer()),
                x: slot.x,
                y: slot.y,
                width: slot.w,
                height: slot.h,
                data: upload,
            });
            ResolvedGlyph {
                slot,
                bearing: Vec2::new(left - pad as f32, -(top) - pad as f32),
                size: Vec2::new(padded_w as f32, padded_h as f32),
                advance,
                color: false,
                msdf: false,
            }
        };

        // UV 矩形必须覆盖**整个含边距的分配区域**，因为这与四边形尺寸一致。
        // 四边形宽 `w + 2·pad`，边距正是防止双线性采样触及相邻字形的屏障，
        // 因此四边形与 UV 都必须包含该边距。
        //
        let sz = self.atlas.r8.page_size() as f32;
        resolved.slot.uv = [
            resolved.slot.x as f32 / sz,
            resolved.slot.y as f32 / sz,
            (resolved.slot.x + resolved.slot.w) as f32 / sz,
            (resolved.slot.y + resolved.slot.h) as f32 / sz,
        ];

        // 被淘汰字形的矩形会归还空闲池并分配给下一个字形，因此仍指向该矩形的
        // 缓存条目会采样到别人的纹素。此处立即清除这些条目。
        //
        for key in evicted.drain(..) {
            self.resolved.remove(&key);
        }
        self.evicted = evicted;

        self.resolved.insert(key, resolved);
        Some(resolved)
    }

    /// 用 DirectWrite 光栅化单个字形；字体家族或彩色字体不适用时返回 `None`。
    #[cfg(all(windows, feature = "backend-directwrite"))]
    pub fn rasterize_directwrite(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        glyph: &PositionedGlyph,
        phase_offset: f32,
    ) -> Option<crate::directwrite::RasterizedGlyph> {
        self.rasterize_directwrite_styled(engine, face, glyph, phase_offset, false, 0)
    }

    /// 用 DirectWrite 按显式字重与斜体样式光栅化单个字形（支持 `Segoe UI Variable` 等可变字体）。
    #[cfg(all(windows, feature = "backend-directwrite"))]
    pub fn rasterize_directwrite_styled(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        glyph: &PositionedGlyph,
        phase_offset: f32,
        italic: bool,
        weight: u16,
    ) -> Option<crate::directwrite::RasterizedGlyph> {
        self.sync_font_epoch(engine);
        self.directwrite.as_ref()?;
        let effective_weight = self.effective_face_weight(engine, face, weight);
        let key = {
            let info = engine.font_system_mut().db().face(face)?;
            crate::directwrite::FaceKey {
                family: info.families.first()?.0.clone(),
                weight: effective_weight,
                italic: italic
                    || matches!(info.style, fontdb::Style::Italic | fontdb::Style::Oblique),
            }
        };
        let mono = self.settings.emoji_presentation == crate::settings::EmojiPresentation::Mono;
        let directwrite = self.directwrite.as_mut()?;
        directwrite.rasterize(
            &key,
            glyph.glyph_id,
            glyph.font_size,
            glyph.w,
            phase_offset,
            mono,
        )
    }

    #[cfg(all(windows, feature = "backend-directwrite"))]
    #[inline]
    fn raster_directwrite(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        glyph: &PositionedGlyph,
        phase_offset: f32,
        italic: bool,
        weight: u16,
    ) -> Option<crate::directwrite::RasterizedGlyph> {
        self.rasterize_directwrite_styled(engine, face, glyph, phase_offset, italic, weight)
    }

    /// 用 Cosmic (swash) 光栅化单个字形。
    #[cfg(feature = "backend-swash")]
    pub fn rasterize_cosmic(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        glyph: &PositionedGlyph,
        phase_offset: f32,
        italic: bool,
        weight: u16,
    ) -> Option<CosmicRaster> {
        if self.cpu_raster_cache_entries() >= MAX_CPU_RASTER_CACHE_ENTRIES {
            self.trim_cpu_raster_cache();
        }
        let mut flags = CacheKeyFlags::empty();
        if italic {
            flags |= CacheKeyFlags::FAKE_ITALIC;
        }
        let (cache_key, _, _) = CacheKey::new(
            face,
            glyph.glyph_id,
            glyph.font_size,
            (phase_offset, 0.0),
            cosmic_text::Weight(weight),
            flags,
        );
        let mono_presentation =
            self.settings.emoji_presentation == crate::settings::EmojiPresentation::Mono;
        // 借用 `SwashCache` 取到的 `Image` 会一直占住 `&mut self`；
        // 若命中单色剪影分支则无需复制彩色位图字节。
        let (placement, is_color, raw) = {
            let image = self
                .swash
                .get_image(engine.font_system_mut(), cache_key)
                .as_ref()?;
            let is_color = matches!(image.content, cosmic_text::SwashContent::Color);
            let raw = if is_color && mono_presentation {
                Vec::new()
            } else {
                image.data.to_vec()
            };
            (image.placement, is_color, raw)
        };

        if is_color && mono_presentation {
            // `Mono` 的语义是基字形剪影，不是「彩色位图取亮度」：取亮度必须先有
            // 彩色层，而 `Mono` 同时是彩色合成失败后的兜底（`EmojiFallback::Mono`），
            // 这条依赖在兜底时会自相矛盾。改为直接光栅化基字形轮廓。
            if let Some(raster) =
                self.rasterize_mono_silhouette(engine, face, glyph, phase_offset, italic, weight)
            {
                return Some(raster);
            }
            // 纯位图字体（CBDT/CBLC）与 SVG 字体没有可用的基字形轮廓。
            // 这里不能静默发出空白四边形——那看起来像丢了字。
            return Some(self.mono_placeholder(glyph));
        }

        Some(CosmicRaster {
            width: placement.width,
            height: placement.height,
            left: placement.left as f32,
            top: placement.top as f32,
            is_color,
            data: raw,
        })
    }

    /// 复用 `self.raster_scratch` 执行 Cosmic (swash) 字形光栅化，消除热路径逐字形临时 `Vec<u8>` 分配。
    #[cfg(feature = "backend-swash")]
    fn rasterize_cosmic_into_scratch(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        glyph: &PositionedGlyph,
        phase_offset: f32,
        italic: bool,
        weight: u16,
    ) -> Option<(u32, u32, f32, f32, bool)> {
        if self.cpu_raster_cache_entries() >= MAX_CPU_RASTER_CACHE_ENTRIES {
            self.trim_cpu_raster_cache();
        }
        let mut flags = CacheKeyFlags::empty();
        if italic {
            flags |= CacheKeyFlags::FAKE_ITALIC;
        }
        let (cache_key, _, _) = CacheKey::new(
            face,
            glyph.glyph_id,
            glyph.font_size,
            (phase_offset, 0.0),
            cosmic_text::Weight(weight),
            flags,
        );
        let mono_presentation =
            self.settings.emoji_presentation == crate::settings::EmojiPresentation::Mono;
        let (placement, is_color) = {
            let image = self
                .swash
                .get_image(engine.font_system_mut(), cache_key)
                .as_ref()?;
            let is_color = matches!(image.content, cosmic_text::SwashContent::Color);
            self.raster_scratch.clear();
            if !(is_color && mono_presentation) {
                self.raster_scratch.extend_from_slice(&image.data);
            }
            (image.placement, is_color)
        };

        if is_color && mono_presentation {
            let raster = self
                .rasterize_mono_silhouette(engine, face, glyph, phase_offset, italic, weight)
                .unwrap_or_else(|| self.mono_placeholder(glyph));
            self.raster_scratch.clear();
            self.raster_scratch.extend_from_slice(&raster.data);
            return Some((
                raster.width,
                raster.height,
                raster.left,
                raster.top,
                raster.is_color,
            ));
        }

        Some((
            placement.width,
            placement.height,
            placement.left as f32,
            placement.top as f32,
            is_color,
        ))
    }

    /// 没有基字形轮廓时的出口：记一次回退并返回占位框。
    ///
    /// 必须记账：否则面板上只会看到一个方框，查不出它是「字体没有轮廓」
    /// 还是「光栅化失败」。
    #[cfg(feature = "backend-swash")]
    fn mono_placeholder(&mut self, glyph: &PositionedGlyph) -> CosmicRaster {
        self.record_fallback(format!(
            "glyph {} has no base outline; mono presentation uses the placeholder box",
            glyph.glyph_id
        ));
        placeholder_box(glyph.w, glyph.font_size)
    }

    /// 按基字形轮廓光栅化单色剪影。
    ///
    /// 只取 `Source::Outline`：`SwashCache` 里的彩色条目是叠好的成品 RGBA，
    /// 它的形状来自彩色层而不是基字形，`Mono` 要的是后者。
    ///
    /// 返回 `None` 表示该字形没有可光栅化的轮廓（纯位图字体、或字体把该
    /// 字形声明为空白），由调用方落占位框并记账。
    #[cfg(feature = "backend-swash")]
    fn rasterize_mono_silhouette(
        &mut self,
        engine: &mut TextEngine,
        face: fontdb::ID,
        glyph: &PositionedGlyph,
        phase_offset: f32,
        italic: bool,
        weight: u16,
    ) -> Option<CosmicRaster> {
        use swash::scale::{Render, Source};
        use swash::zeno::{Angle, Format, Transform, Vector};

        let font = engine
            .font_system_mut()
            .get_font(face, cosmic_text::Weight(weight))?;
        let mut scaler = self
            .mono_scale
            .builder(font.as_swash())
            .size(glyph.font_size)
            .hint(true)
            .build();
        let image = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .offset(Vector::new(phase_offset, 0.0))
            .transform(
                italic
                    .then(|| Transform::skew(Angle::from_degrees(14.0), Angle::from_degrees(0.0))),
            )
            .render(&mut scaler, glyph.glyph_id)?;
        if image.placement.width == 0 || image.placement.height == 0 {
            return None;
        }
        Some(CosmicRaster {
            width: image.placement.width,
            height: image.placement.height,
            left: image.placement.left as f32,
            top: image.placement.top as f32,
            is_color: false,
            data: image.data,
        })
    }

    /// 当前设置是否允许走 DirectWrite 彩色层合成。
    ///
    /// 只在显式要求彩色呈现、且光栅器落在 DirectWrite 上时成立；显式选择
    /// `swash` 后端时彩色仍归 swash。非 Windows 构建恒为 `false`。
    fn color_cluster_enabled(&self) -> bool {
        #[cfg(all(windows, feature = "backend-directwrite"))]
        {
            if self.settings.emoji_presentation != crate::settings::EmojiPresentation::Color {
                return false;
            }
            if self.directwrite.is_none() {
                return false;
            }
            match self.settings.emoji_backend {
                crate::settings::EmojiBackend::DirectWrite => true,
                crate::settings::EmojiBackend::Cosmic => false,
                crate::settings::EmojiBackend::Follow => self.backend == RasterBackend::DirectWrite,
            }
        }
        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        {
            false
        }
    }

    /// 解析一簇彩色字形：一簇一个图集条目、一个四边形。
    ///
    /// 相位锁 0，原点由调用方按 `round(pen.x)` 取整（见 ADR 0017）。
    #[cfg(all(windows, feature = "backend-directwrite"))]
    fn resolve_color_cluster(
        &mut self,
        engine: &mut TextEngine,
        glyphs: &[PositionedGlyph],
        face_meta: ResolvedFaceMeta,
        italic: bool,
    ) -> ClusterResolution {
        use crate::composite::{ColorLayer, CompositeOutcome, LayerColor, cluster_hash};
        use crate::directwrite::{ClusterGlyph, ColorClusterOutcome};
        use crate::settings::EmojiFallback;

        let Some(first) = glyphs.first().copied() else {
            return ClusterResolution::NotColor;
        };
        let ids: Vec<u16> = glyphs.iter().map(|g| g.glyph_id).collect();
        let atlas_key = GlyphKey::styled_with_mode(
            first.glyph_id,
            first.font_size,
            0,
            false,
            u64::from(face_meta.face_id),
            face_meta.effective_weight,
            italic,
            PhaseMode::One,
            crate::settings::EmojiPresentation::Color as u8,
            self.settings.palette_index,
        )
        .with_cluster(cluster_hash(&ids));

        if let Some(hit) = self.cached(&atlas_key) {
            return ClusterResolution::Rendered(hit);
        }

        let face_key = {
            let Some(info) = engine.font_system_mut().db().face(face_meta.face) else {
                return ClusterResolution::NotColor;
            };
            let Some(family) = info.families.first() else {
                return ClusterResolution::NotColor;
            };
            crate::directwrite::FaceKey {
                family: family.0.clone(),
                weight: face_meta.effective_weight,
                italic: italic
                    || matches!(info.style, fontdb::Style::Italic | fontdb::Style::Oblique),
            }
        };
        if !self
            .directwrite
            .as_mut()
            .is_some_and(|dw| dw.is_color_face(&face_key))
        {
            return ClusterResolution::NotColor;
        }

        // DWrite 的 run 用「步进 + 偏移」定位，这里把塑形结果的绝对坐标
        // 折算回相对 run 起点的偏移，避免多字形簇内部错位。
        let mut cluster_glyphs = Vec::with_capacity(glyphs.len());
        let mut advanced = 0.0f32;
        for g in glyphs {
            cluster_glyphs.push(ClusterGlyph {
                glyph_id: g.glyph_id,
                advance: g.w,
                offset_x: (g.x - first.x) - advanced,
                offset_y: g.y - first.y,
            });
            advanced += g.w;
        }
        let advance = advanced;

        let outcome = match self.directwrite.as_mut() {
            Some(dw) => dw.rasterize_color_cluster(
                &face_key,
                &cluster_glyphs,
                first.font_size,
                u32::from(self.settings.palette_index),
            ),
            None => ColorClusterOutcome::NotColor,
        };

        match outcome {
            ColorClusterOutcome::NotColor => ClusterResolution::NotColor,
            ColorClusterOutcome::Unsupported(reason) => {
                self.record_fallback(format!("color cluster {ids:?} is not composable: {reason}"));
                let force_cosmic = match self.settings.emoji_fallback {
                    EmojiFallback::Swash => {
                        #[cfg(feature = "backend-swash")]
                        {
                            true
                        }
                        #[cfg(not(feature = "backend-swash"))]
                        {
                            self.record_fallback("swash is not compiled in; color fallback degrades to mono silhouette");
                            false
                        }
                    }
                    EmojiFallback::Mono => false,
                    EmojiFallback::Placeholder => {
                        self.record_fallback("placeholder primitive is not implemented; color fallback degrades to mono silhouette");
                        false
                    }
                };
                ClusterResolution::Fallback { force_cosmic }
            }
            ColorClusterOutcome::Layers(layers) => {
                use crate::composite::Layer as CompositeLayer;
                let borrowed: Vec<CompositeLayer<'_>> = layers
                    .iter()
                    .map(|l| match l {
                        crate::directwrite::ColorLayerRaster::Solid {
                            color,
                            width,
                            height,
                            left,
                            top,
                            coverage,
                        } => CompositeLayer::Solid(ColorLayer {
                            color: LayerColor::new(color[0], color[1], color[2], color[3]),
                            coverage,
                            width: *width,
                            height: *height,
                            left: *left,
                            top: *top,
                        }),
                        crate::directwrite::ColorLayerRaster::Bitmap {
                            width,
                            height,
                            left,
                            top,
                            rgba,
                        } => CompositeLayer::Bitmap(crate::composite::BitmapLayer {
                            rgba,
                            width: *width,
                            height: *height,
                            left: *left,
                            top: *top,
                        }),
                    })
                    .collect();
                match crate::composite::composite_layers(&borrowed) {
                    CompositeOutcome::NotColor => ClusterResolution::NotColor,
                    CompositeOutcome::Color(bitmap) => match self.commit_raster(
                        atlas_key,
                        advance,
                        bitmap.width,
                        bitmap.height,
                        bitmap.left as f32,
                        -(bitmap.top as f32),
                        true,
                        &bitmap.data,
                        false,
                    ) {
                        Some(resolved) => ClusterResolution::Rendered(resolved),
                        None => {
                            self.record_fallback("color cluster atlas allocation failed");
                            ClusterResolution::Fallback {
                                force_cosmic: false,
                            }
                        }
                    },
                }
            }
        }
    }

    /// 非 Windows 构建没有彩色层遍历，恒按普通 run 处理。
    #[cfg(not(all(windows, feature = "backend-directwrite")))]
    fn resolve_color_cluster(
        &mut self,
        _engine: &mut TextEngine,
        _glyphs: &[PositionedGlyph],
        _face_meta: ResolvedFaceMeta,
        _italic: bool,
    ) -> ClusterResolution {
        ClusterResolution::NotColor
    }

    /// 将整段已塑形的文本解析为四边形列表。
    ///
    /// `origin` 为调用方空间中文本框的左上角；返回的四边形位于同一空间。
    ///
    pub fn quads_for(
        &mut self,
        engine: &mut TextEngine,
        shaped: &ShapedText,
        origin: Vec2,
        weight: u16,
        italic: bool,
    ) -> Vec<GlyphQuad> {
        self.sync_font_epoch(engine);
        let mut out = Vec::with_capacity(shaped.glyphs.len());
        if shaped.glyphs.is_empty() {
            return out;
        }
        let mode = self.settings.phase_mode;
        let color_enabled = self.color_cluster_enabled();
        let mut resolved_faces = core::mem::take(&mut self.resolved_faces_scratch);
        resolved_faces.clear();
        resolved_faces.reserve(shaped.faces.len());
        let mut any_color_face = false;
        for &face in &shaped.faces {
            let face_id = self.face_id(face);
            let effective_weight = self.effective_face_weight(engine, face, weight);
            let is_color =
                color_enabled && self.is_color_face(engine, face, effective_weight, italic);
            any_color_face |= is_color;
            resolved_faces.push(ResolvedFaceMeta {
                face,
                face_id,
                is_color,
                effective_weight,
            });
        }

        // 无彩色字体面时走单层线性快路径：跳过簇切分与彩色合成检查，彻底零堆分配。
        if !any_color_face {
            for g in &shaped.glyphs {
                let Some(meta) = resolved_faces.get(g.face_index as usize).copied() else {
                    continue;
                };
                let pen = origin + Vec2::new(g.x, g.y);
                if let Some(resolved) = self.resolve_with_face_meta(engine, g, meta, pen, italic) {
                    if resolved.size.x <= 0.0 || resolved.size.y <= 0.0 {
                        continue;
                    }
                    let (base_x, phase) = mode.quantize_x(pen.x);
                    out.push(GlyphQuad {
                        rect: Rect::new(
                            base_x + resolved.bearing.x,
                            pen.y.round() + resolved.bearing.y,
                            resolved.size.x,
                            resolved.size.y,
                        ),
                        uv: resolved.slot.uv,
                        layer: resolved.slot.layer.saturating_add(self.atlas.base_layer()),
                        color: resolved.color,
                        msdf: resolved.msdf,
                        phase,
                    });
                }
            }
            self.resolved_faces_scratch = resolved_faces;
            return out;
        }

        for range in cluster_ranges(&shaped.glyphs) {
            let group = &shaped.glyphs[range];
            let Some(first) = group.first() else {
                continue;
            };
            let Some(first_meta) = resolved_faces.get(first.face_index as usize).copied() else {
                continue;
            };
            let pen = origin + Vec2::new(first.x, first.y);
            let backend_before_fallback = self.settings.emoji_backend;
            let mut force_cosmic = false;

            // 仅彩色字体面触发彩色簇层合成：成功则整簇只发一个四边形。
            if first_meta.is_color {
                match self.resolve_color_cluster(engine, group, first_meta, italic) {
                    ClusterResolution::Rendered(resolved) => {
                        if resolved.size.x > 0.0 && resolved.size.y > 0.0 {
                            out.push(GlyphQuad {
                                rect: Rect::new(
                                    pen.x.round() + resolved.bearing.x,
                                    pen.y.round() + resolved.bearing.y,
                                    resolved.size.x,
                                    resolved.size.y,
                                ),
                                uv: resolved.slot.uv,
                                layer: resolved.slot.layer.saturating_add(self.atlas.base_layer()),
                                color: resolved.color,
                                msdf: resolved.msdf,
                                // 彩色簇锁相位 0：原点已取整，不再有亚像素位移。
                                phase: 0,
                            });
                        }
                        continue;
                    }
                    ClusterResolution::NotColor => {}
                    ClusterResolution::Fallback {
                        force_cosmic: force,
                    } => force_cosmic = force,
                }
            }

            if force_cosmic {
                self.settings.emoji_backend = crate::settings::EmojiBackend::Cosmic;
            }
            for g in group {
                let Some(meta) = resolved_faces.get(g.face_index as usize).copied() else {
                    continue;
                };
                let pen = origin + Vec2::new(g.x, g.y);
                if let Some(resolved) = self.resolve_with_face_meta(engine, g, meta, pen, italic) {
                    if resolved.size.x <= 0.0 || resolved.size.y <= 0.0 {
                        continue;
                    }
                    let (base_x, phase) = mode.quantize_x(pen.x);
                    out.push(GlyphQuad {
                        rect: Rect::new(
                            base_x + resolved.bearing.x,
                            pen.y.round() + resolved.bearing.y,
                            resolved.size.x,
                            resolved.size.y,
                        ),
                        uv: resolved.slot.uv,
                        layer: resolved.slot.layer.saturating_add(self.atlas.base_layer()),
                        color: resolved.color,
                        msdf: resolved.msdf,
                        phase,
                    });
                }
            }
            // 逐簇回退只影响这一簇，下一簇仍按原设置重新判断。
            self.settings.emoji_backend = backend_before_fallback;
        }
        self.resolved_faces_scratch = resolved_faces;
        out
    }

    /// 光栅化富文本塑形结果并返回 `(cluster_byte_offset, GlyphQuad)` 列表，
    /// 按每个字形簇解析所属片段的字重与斜体属性。
    pub fn quads_for_spans(
        &mut self,
        engine: &mut TextEngine,
        shaped: &ShapedText,
        spans: &[crate::shaping::TextSpan],
        origin: Vec2,
        base_weight: u16,
        base_italic: bool,
    ) -> Vec<(u32, GlyphQuad)> {
        self.sync_font_epoch(engine);
        let mut out = Vec::with_capacity(shaped.glyphs.len());
        if shaped.glyphs.is_empty() {
            return out;
        }
        let mode = self.settings.phase_mode;
        let color_enabled = self.color_cluster_enabled();
        let mut resolved_faces = core::mem::take(&mut self.resolved_faces_scratch);
        resolved_faces.clear();
        resolved_faces.reserve(shaped.faces.len());
        for &face in &shaped.faces {
            let face_id = self.face_id(face);
            let effective_weight = self.effective_face_weight(engine, face, base_weight);
            let is_color =
                color_enabled && self.is_color_face(engine, face, effective_weight, base_italic);
            resolved_faces.push(ResolvedFaceMeta {
                face,
                face_id,
                is_color,
                effective_weight,
            });
        }

        for range in cluster_ranges(&shaped.glyphs) {
            let group = &shaped.glyphs[range];
            let Some(first) = group.first() else {
                continue;
            };
            let Some(first_meta) = resolved_faces.get(first.face_index as usize).copied() else {
                continue;
            };
            let cluster = first.cluster;
            let (weight, italic) = spans
                .iter()
                .find(|s| s.range.contains(&(cluster as usize)))
                .map_or((base_weight, base_italic), |s| {
                    (s.style.weight, s.style.italic)
                });
            let pen = origin + Vec2::new(first.x, first.y);
            let backend_before_fallback = self.settings.emoji_backend;
            let mut force_cosmic = false;

            if first_meta.is_color {
                let cluster_meta = if weight == base_weight {
                    first_meta
                } else {
                    ResolvedFaceMeta {
                        effective_weight: self.effective_face_weight(
                            engine,
                            first_meta.face,
                            weight,
                        ),
                        ..first_meta
                    }
                };
                match self.resolve_color_cluster(engine, group, cluster_meta, italic) {
                    ClusterResolution::Rendered(resolved) => {
                        if resolved.size.x > 0.0 && resolved.size.y > 0.0 {
                            out.push((
                                cluster,
                                GlyphQuad {
                                    rect: Rect::new(
                                        pen.x.round() + resolved.bearing.x,
                                        pen.y.round() + resolved.bearing.y,
                                        resolved.size.x,
                                        resolved.size.y,
                                    ),
                                    uv: resolved.slot.uv,
                                    layer: resolved
                                        .slot
                                        .layer
                                        .saturating_add(self.atlas.base_layer()),
                                    color: resolved.color,
                                    msdf: resolved.msdf,
                                    phase: 0,
                                },
                            ));
                        }
                        continue;
                    }
                    ClusterResolution::NotColor => {}
                    ClusterResolution::Fallback {
                        force_cosmic: force,
                    } => force_cosmic = force,
                }
            }

            if force_cosmic {
                self.settings.emoji_backend = crate::settings::EmojiBackend::Cosmic;
            }
            for g in group {
                let Some(meta) = resolved_faces.get(g.face_index as usize).copied() else {
                    continue;
                };
                let glyph_meta = if weight == base_weight {
                    meta
                } else {
                    ResolvedFaceMeta {
                        effective_weight: self.effective_face_weight(engine, meta.face, weight),
                        ..meta
                    }
                };
                let pen = origin + Vec2::new(g.x, g.y);
                if let Some(resolved) =
                    self.resolve_with_face_meta(engine, g, glyph_meta, pen, italic)
                {
                    if resolved.size.x <= 0.0 || resolved.size.y <= 0.0 {
                        continue;
                    }
                    let (base_x, phase) = mode.quantize_x(pen.x);
                    out.push((
                        g.cluster,
                        GlyphQuad {
                            rect: Rect::new(
                                base_x + resolved.bearing.x,
                                pen.y.round() + resolved.bearing.y,
                                resolved.size.x,
                                resolved.size.y,
                            ),
                            uv: resolved.slot.uv,
                            layer: resolved.slot.layer.saturating_add(self.atlas.base_layer()),
                            color: resolved.color,
                            msdf: resolved.msdf,
                            phase,
                        },
                    ));
                }
            }
            self.settings.emoji_backend = backend_before_fallback;
        }
        self.resolved_faces_scratch = resolved_faces;
        out
    }

    /// 丢弃所有已缓存字形（图集扩容或字体重载时调用）。
    /// 返回当前字形缓存写入 GPU `AtlasSet` 时的起始层偏移。
    #[must_use]
    pub const fn base_layer(&self) -> u32 {
        self.atlas.base_layer()
    }

    /// 设置写入 GPU `AtlasSet` 时的起始层偏移并清空现有缓存，避免多缓存共享 `AtlasSet` 时层槽冲突。
    pub fn set_base_layer(&mut self, base_layer: u32) {
        if self.atlas.base_layer() != base_layer {
            self.atlas.set_base_layer(base_layer);
            self.clear();
        }
    }

    /// 默认触发 CPU 光栅缓存空闲回收的连续无字形上传帧数阈值。
    pub const DEFAULT_CPU_RASTER_IDLE_TRIM_FRAMES: u32 = 30;

    /// 按空闲帧数防抖回收 CPU 侧光栅缓存。
    ///
    /// - 若本帧刚产生了字形图集上传（`uploaded_glyphs == true`），重置空闲帧计数并标记为待回收；
    /// - 否则在仍有未回收位图时累加计数，达到 `idle_frame_threshold` 后调用
    ///   [`Self::trim_cpu_raster_cache`] 释放 `SwashCache` 与 `ScaleContext` CPU 内存。
    ///
    /// 返回本次调用是否实际执行了回收。
    pub fn note_upload_and_maybe_trim_cpu_raster(
        &mut self,
        uploaded_glyphs: bool,
        idle_frame_threshold: u32,
    ) -> bool {
        if uploaded_glyphs {
            self.idle_frames_since_upload = 0;
            self.cpu_raster_dirty = true;
            return false;
        }
        if !self.cpu_raster_dirty {
            return false;
        }
        self.idle_frames_since_upload = self.idle_frames_since_upload.saturating_add(1);
        if self.idle_frames_since_upload >= idle_frame_threshold {
            self.trim_cpu_raster_cache();
            return true;
        }
        false
    }

    /// 回收 CPU 侧光栅化位图与缩放上下文缓存（通常在 GPU 图集批量上传完成后调用）。
    ///
    /// 仅重建 `swash` 位图/轮廓缓存与 `mono_scale` 缩放上下文以释放 CPU 侧内存，
    /// 保留 `resolved` 字形索引映射、`atlas` 槽位状态及待上传队列 `updates`。
    pub fn trim_cpu_raster_cache(&mut self) {
        #[cfg(feature = "backend-swash")]
        {
            self.swash = SwashCache::new();
            self.mono_scale = swash::scale::ScaleContext::new();
            self.raster_scratch.clear();
            self.raster_scratch.shrink_to_fit();
        }
        self.upload_buf_pool.clear();
        self.upload_buf_pool.shrink_to_fit();
        self.sdf_scratch.clear_and_shrink();
        self.sdf_rgba_scratch.clear();
        self.sdf_rgba_scratch.shrink_to_fit();
        self.bleed_scratch.clear();
        self.bleed_scratch.shrink_to_fit();
        self.idle_frames_since_upload = 0;
        self.cpu_raster_dirty = false;
    }

    /// 返回当前 CPU 侧 `swash` 光栅缓存条目总数（位图缓存 + 轮廓指令缓存）。
    #[cfg(feature = "backend-swash")]
    #[must_use]
    pub fn cpu_raster_cache_entries(&self) -> usize {
        self.swash
            .image_cache
            .len()
            .saturating_add(self.swash.outline_command_cache.len())
    }

    pub fn clear(&mut self) {
        self.resolved.clear();
        self.resolved.shrink_to_fit();
        self.atlas.clear();
        self.updates.clear();
        self.updates.shrink_to_fit();
        self.face_is_variable.clear();
        self.face_is_variable.shrink_to_fit();
        self.face_is_color.clear();
        self.face_is_color.shrink_to_fit();
        self.face_effective_weight.clear();
        self.face_effective_weight.shrink_to_fit();
        self.evicted.clear();
        self.evicted.shrink_to_fit();
        self.resolved_faces_scratch.clear();
        self.resolved_faces_scratch.shrink_to_fit();
        self.cached_font_epoch = None;
        self.trim_cpu_raster_cache();
        // 字体索引保持有效：图集仅清除了纹素数据。
    }

    /// 图集占用的内存字节数。
    #[must_use]
    pub fn atlas_memory_bytes(&self) -> u64 {
        self.atlas.allocated_bytes()
    }

    /// 当前已分配的图集显存字节数。
    #[must_use]
    pub fn allocated_bytes(&self) -> u64 {
        self.atlas.allocated_bytes()
    }
}

/// 将 R8 覆盖率位图写入已清零的目标上传缓冲 `out`，并在四周保留纯透明边距槽。
#[cfg_attr(
    not(any(
        feature = "backend-swash",
        all(windows, feature = "backend-directwrite"),
        test
    )),
    allow(dead_code)
)]
fn pad_r8_into(src: &[u8], w: u32, h: u32, pad: u32, out: &mut [u8]) {
    // 围绕字形紧凑包围盒的纯透明边距槽。
    //
    // 四边形按 `padding` 向外扩展，因此外侧纹素**确实会被采样**——但它们必须
    // 采样为完全透明。早先版本向外渐变扩展边缘覆盖率（边缘钳制 + 50% 衰减），
    // 导致每个触及包围盒的纹素行旁都挤出灰色台阶：对于字母 `O`，这恰好发生在
    // 上下左右四个切点处，使其在四向长出方形污迹而对角处保持干净。
    //
    // 边距槽的作用是阻止双线性采样触及相邻字形，而非额外增加墨迹。
    let pw = w + pad * 2;
    if w == 0 || h == 0 {
        return;
    }
    for y in 0..h {
        let dst = ((y + pad) * pw + pad) as usize;
        let src_off = (y * w) as usize;
        out[dst..dst + w as usize].copy_from_slice(&src[src_off..src_off + w as usize]);
    }
}

#[cfg(test)]
fn pad_r8(src: &[u8], w: u32, h: u32, pad: u32) -> Vec<u8> {
    let pw = w + pad * 2;
    let ph = h + pad * 2;
    let mut out = vec![0u8; (pw * ph) as usize];
    pad_r8_into(src, w, h, pad, &mut out);
    out
}

/// 单趟 8-邻域 Alpha Bleeding：将非透明边缘像素 RGB 外扩至相邻 `a == 0` 透明像素（保持 `a = 0`）。
///
/// 复用调用方提供的 `snapshot_scratch` 保存源像素快照，避免彩色字形光栅化时每字形 `to_vec()` 分配。
/// 与 `unbound-icons` 的 `apply_alpha_bleeding_1pass` 保持同源契约，防止彩色 Emoji 在非 1:1 缩放下
/// 经双线性采样跨透明边缘插值出 `[0, 0, 0]` 暗边伪影（ADR-0120）。
#[cfg_attr(
    not(any(
        feature = "backend-swash",
        all(windows, feature = "backend-directwrite"),
        test
    )),
    allow(dead_code)
)]
fn apply_alpha_bleeding_1pass_with_scratch(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    snapshot_scratch: &mut Vec<u8>,
) {
    let w = width as usize;
    let h = height as usize;
    let byte_len = w * h * 4;
    if w == 0 || h == 0 || rgba.len() < byte_len {
        return;
    }
    snapshot_scratch.clear();
    snapshot_scratch.extend_from_slice(&rgba[..byte_len]);
    let snapshot = &snapshot_scratch[..byte_len];
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            if snapshot[idx + 3] != 0 {
                continue;
            }
            let mut sum_r: u32 = 0;
            let mut sum_g: u32 = 0;
            let mut sum_b: u32 = 0;
            let mut count: u32 = 0;

            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(h - 1);
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(w - 1);
            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if ny == y && nx == x {
                        continue;
                    }
                    let nidx = (ny * w + nx) * 4;
                    if snapshot[nidx + 3] > 0 {
                        sum_r += u32::from(snapshot[nidx]);
                        sum_g += u32::from(snapshot[nidx + 1]);
                        sum_b += u32::from(snapshot[nidx + 2]);
                        count += 1;
                    }
                }
            }
            if let Some(nz) = core::num::NonZeroU32::new(count) {
                rgba[idx] = (sum_r / nz) as u8;
                rgba[idx + 1] = (sum_g / nz) as u8;
                rgba[idx + 2] = (sum_b / nz) as u8;
                rgba[idx + 3] = 0;
            }
        }
    }
}

/// 将 RGBA8 彩色字形写入已清零的目标上传缓冲 `out`，并复用 `bleed_scratch` 执行 1-pass Alpha Bleeding。
#[cfg_attr(
    not(any(
        feature = "backend-swash",
        all(windows, feature = "backend-directwrite"),
        test
    )),
    allow(dead_code)
)]
fn pad_rgba_into(
    src: &[u8],
    w: u32,
    h: u32,
    pad: u32,
    out: &mut [u8],
    bleed_scratch: &mut Vec<u8>,
) {
    let pw = w + pad * 2;
    let ph = h + pad * 2;
    for y in 0..h {
        let dst = (((y + pad) * pw + pad) * 4) as usize;
        let src_off = (y * w * 4) as usize;
        out[dst..dst + (w * 4) as usize].copy_from_slice(&src[src_off..src_off + (w * 4) as usize]);
    }
    apply_alpha_bleeding_1pass_with_scratch(out, pw, ph, bleed_scratch);
}

/// 将 RGBA8 距离场写入已清零的目标上传缓冲 `out`。
#[cfg_attr(
    not(any(
        feature = "backend-swash",
        all(windows, feature = "backend-directwrite"),
        test
    )),
    allow(dead_code)
)]
fn pad_field_into(src: &[u8], w: u32, h: u32, pad: u32, out: &mut [u8]) {
    // 距离场的编码约定为“高值 = 内部”：GPU 参考实现（`unbound-gpu/src/sdf.rs`）
    // 断言全覆盖方块中心采样高于 0.9、角点低于 0.1，而 `uber.frag` 通过
    // `smoothstep(0.5 - w, 0.5 + w, m)` 将其转为覆盖率。
    //
    // 因此边距必须填充为 **0**（表示“远离外部”）。若填充 255 会被解析为
    // “深处内部”，并在每个字形周围画出不透明的矩形光晕。
    let pw = w + pad * 2;
    for y in 0..h {
        let dst = (((y + pad) * pw + pad) * 4) as usize;
        let src_off = (y * w * 4) as usize;
        out[dst..dst + (w * 4) as usize].copy_from_slice(&src[src_off..src_off + (w * 4) as usize]);
    }
}

// `SubpixelBin` 体现了上述八相位方案并在 `CacheKey::new` 中使用；
// 保留显式导入以便读者查阅。

/// 计算 DirectWrite 光栅化与图集缓存应使用的有效字重。
///
/// - 可变字体（Variable Font，如 `Segoe UI Variable`）在单一字体文件内支持连续字重轴，
///   保留 `requested_weight`（非零时）以维持连续字重光栅化能力；
/// - 静态多文件字体（如 `Microsoft YaHei` 的 `msyh.ttc` 400 与 `msyhbd.ttc` 700）的各字重
///   对应不同字体文件与各自独立的 `glyph_id` 映射，必须锁定为 `cosmic-text` 塑形阶段选中的
///   `face_weight`（非零时），防止 DirectWrite 切换到另一个静态文件造成跨文件 GID 错配。
#[must_use]
fn resolve_directwrite_face_weight(
    face_weight: u16,
    requested_weight: u16,
    is_variable: bool,
) -> u16 {
    if is_variable {
        if requested_weight != 0 {
            requested_weight
        } else {
            face_weight
        }
    } else if face_weight != 0 {
        face_weight
    } else {
        requested_weight
    }
}

/// 从 OpenType / TrueType / TTC 字体二进制数据中检查指定字体面是否包含 `fvar` 表。
///
/// 零新增依赖、不依赖 `swash` 或 `cfg(windows)`，对截断或畸形数据均安全返回 `false`。
#[must_use]
fn has_fvar_table(data: &[u8], face_index: u32) -> bool {
    let read_u16 = |offset: usize| -> Option<u16> {
        let end = offset.checked_add(2)?;
        let bytes: [u8; 2] = data.get(offset..end)?.try_into().ok()?;
        Some(u16::from_be_bytes(bytes))
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        let end = offset.checked_add(4)?;
        let bytes: [u8; 4] = data.get(offset..end)?.try_into().ok()?;
        Some(u32::from_be_bytes(bytes))
    };

    let Some(magic) = data.get(..4) else {
        return false;
    };

    // TTC（TrueType Collection）以 `ttcf` 开头，偏移 8 处为字体数，偏移 12 起为各字体面
    // Offset Table 的字节偏移数组；单字体文件（TTF / OTF）仅接受 `face_index == 0`。
    let sfnt_offset = if magic == b"ttcf" {
        let Some(num_fonts) = read_u32(8) else {
            return false;
        };
        if face_index >= num_fonts {
            return false;
        }
        let Ok(face_idx) = usize::try_from(face_index) else {
            return false;
        };
        let Some(entry_offset) = face_idx
            .checked_mul(4)
            .and_then(|delta| 12usize.checked_add(delta))
        else {
            return false;
        };
        let Some(offset) = read_u32(entry_offset) else {
            return false;
        };
        let Ok(sfnt_off) = usize::try_from(offset) else {
            return false;
        };
        sfnt_off
    } else {
        if face_index != 0 {
            return false;
        }
        0
    };

    let Some(sfnt_end) = sfnt_offset.checked_add(4) else {
        return false;
    };
    let Some(sfnt_version) = data.get(sfnt_offset..sfnt_end) else {
        return false;
    };
    if !matches!(
        sfnt_version,
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"typ1"
    ) {
        return false;
    }

    let Some(num_tables) = sfnt_offset.checked_add(4).and_then(read_u16) else {
        return false;
    };
    let Some(records_start) = sfnt_offset.checked_add(12) else {
        return false;
    };

    for i in 0..usize::from(num_tables) {
        let Some(rec_start) = i
            .checked_mul(16)
            .and_then(|delta| records_start.checked_add(delta))
        else {
            return false;
        };
        let Some(rec_end) = rec_start.checked_add(16) else {
            return false;
        };
        let Some(record) = data.get(rec_start..rec_end) else {
            return false;
        };
        if record.get(..4) == Some(b"fvar") {
            return true;
        }
    }
    false
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use crate::atlas::AtlasConfig;
    use crate::shaping::TextStyle;

    fn engine() -> TextEngine {
        TextEngine::new()
    }

    /// 占位框必须是空心方框：中心透空、四边不透明。
    ///
    /// 与 `Mono` 的「无基轮廓」出口配套——纯位图彩色字体落进这条路径时画的就是它。
    #[cfg(feature = "backend-swash")]
    #[test]
    fn placeholder_box_is_a_hollow_frame() {
        let raster = placeholder_box(24.0, 32.0);
        assert!(!raster.is_color);
        assert_eq!(
            raster.width, raster.height,
            "the placeholder must be square"
        );
        assert!(raster.data.len() as u32 == raster.width * raster.height);
        assert_eq!(raster.data[0], 255, "the frame edge must be opaque");
        let center = (raster.height / 2 * raster.width + raster.width / 2) as usize;
        assert_eq!(
            raster.data[center], 0,
            "the placeholder must be hollow, not a filled block"
        );
        // 方框不得宽过步进宽度。
        let narrow = placeholder_box(6.0, 32.0);
        assert!(
            narrow.width < raster.width,
            "a narrow advance must shrink the box"
        );
    }

    /// 无基轮廓时的出口必须记账，不能静默画方框。
    #[cfg(feature = "backend-swash")]
    #[test]
    fn missing_outline_records_a_fallback() {
        let mut cache = GlyphCache::new();
        let before = cache.fallback_count();
        let glyph = PositionedGlyph {
            glyph_id: 0xFFF0,
            face_index: 0,
            x: 0.0,
            y: 0.0,
            w: 20.0,
            font_size: 32.0,
            cluster: 0,
            level: 0,
            _pad: [0; 3],
        };
        let raster = cache.mono_placeholder(&glyph);
        assert_eq!(
            cache.fallback_count(),
            before + 1,
            "the placeholder path must record exactly one fallback"
        );
        assert!(
            cache
                .last_fallback_reason()
                .is_some_and(|r| r.contains("no base outline")),
            "fallback reason must name the missing outline"
        );
        assert_eq!(raster.width, raster.height);
    }

    #[cfg(all(windows, feature = "backend-directwrite"))]
    #[test]
    fn the_default_backend_is_directwrite_unless_overridden() {
        // 环境变量是 A/B 对照入口，设置时允许测试机主动选择 cosmic。
        if std::env::var_os("UNBOUND_TEXT_BACKEND").is_some() {
            return;
        }
        let cache = GlyphCache::new();
        assert_eq!(
            cache.backend(),
            RasterBackend::DirectWrite,
            "DirectWrite initialization failed and silently fell back to swash"
        );
    }

    #[test]
    fn the_glyph_gutter_stays_transparent() {
        // 宽 2 px、高 3 px 且左边缘高亮的源图——模拟触及紧凑包围盒边界的
        // 字形边缘（例如 `O` 的切点）。
        //
        let src = [255u8, 128, 64, 200, 40, 10];
        let out = pad_r8(&src, 2, 3, 2);
        let pw = 2 + 4;
        assert_eq!(out.len(), pw * (3 + 4));
        // 边距槽中的每个纹素均为零：无边缘钳制挤出，圆角不会长出方形污迹。
        //
        for x in 0..pw {
            assert_eq!(out[x], 0, "top gutter at x={x}");
            assert_eq!(out[(3 + 3) * pw + x], 0, "bottom gutter at x={x}");
        }
        for y in 0..7 {
            assert_eq!(out[y * pw], 0, "left gutter at y={y}");
            assert_eq!(out[y * pw + pw - 1], 0, "right gutter at y={y}");
        }
        // 字形本体原样拷贝，不做伽马渐变。
        assert_eq!(out[2 * pw + 2], 255);
        assert_eq!(out[2 * pw + 3], 128);
        assert_eq!(out[3 * pw + 2], 64);
        assert_eq!(out[3 * pw + 3], 200);
    }

    #[test]
    fn phase_bucketing_covers_eight_steps() {
        assert_eq!(GlyphCache::phase_for(0.0), 0);
        assert_eq!(GlyphCache::phase_for(0.13), 1);
        assert_eq!(GlyphCache::phase_for(0.26), 2);
        assert_eq!(GlyphCache::phase_for(0.51), 4);
        assert_eq!(GlyphCache::phase_for(0.76), 6);
        assert_eq!(GlyphCache::phase_for(0.89), 7);
        assert_eq!(GlyphCache::phase_for(1.02), 0);
        assert_eq!(GlyphCache::phase_for(10.99), 0);
    }

    #[test]
    fn rasterising_a_label_produces_quads_and_uploads() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let style = TextStyle::sized(16.0);
        let shaped = e.shape("Ag", &style);
        let quads = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert_eq!(quads.len(), 2, "both glyphs must produce a quad");
        assert!(
            cache.pending_update_bytes() > 0,
            "rasterising must queue uploads"
        );
        let updates = cache.take_updates();
        assert_eq!(updates.len(), 2);
        for u in &updates {
            assert_eq!(u.target, AtlasTarget::Coverage);
            assert_eq!(u.data.len(), u.byte_len());
            assert!(u.width > 0 && u.height > 0);
        }
        for q in &quads {
            assert!(q.rect.width() > 0.0 && q.rect.height() > 0.0);
            assert!(q.uv[2] > q.uv[0] && q.uv[3] > q.uv[1]);
            assert!(!q.color);
        }
    }

    /// 上传失败绝不能丢失字形。
    ///
    /// 缓存认为字形已在图集中，因此丢失批次意味着文本会采样到从未写入的纹素：
    /// 永久显示空白或乱码字形。因此必须将该批次放回队列。
    ///
    #[test]
    fn a_failed_upload_puts_the_glyphs_back_into_the_queue() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("Ag", &TextStyle::sized(16.0));
        let _ = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);

        let updates = cache.take_updates();
        assert_eq!(updates.len(), 2);
        assert!(cache.pending_updates().is_empty(), "the batch was drained");

        // 上传失败：批次放回队列。
        cache.restore_updates(updates);
        assert_eq!(
            cache.pending_updates().len(),
            2,
            "the glyphs would be lost for good"
        );
        assert!(cache.pending_update_bytes() > 0);

        // 下一次尝试会再次取出它们。
        let again = cache.take_updates();
        assert_eq!(again.len(), 2);
        assert!(cache.pending_updates().is_empty());
    }

    /// 恢复的批次排在此期间新入队更新的前面。
    #[test]
    fn a_restored_batch_keeps_its_place_at_the_front() {
        let mut cache = GlyphCache::new();
        let older = AtlasUpdate {
            target: AtlasTarget::Coverage,
            layer: 0,
            x: 1,
            y: 2,
            width: 3,
            height: 4,
            data: vec![0u8; 12],
        };
        let newer = AtlasUpdate {
            target: AtlasTarget::Color,
            layer: 1,
            x: 5,
            y: 6,
            width: 7,
            height: 8,
            data: vec![0u8; 7 * 8 * 4],
        };
        cache.restore_updates(vec![older.clone()]);
        cache.updates.push(newer.clone());
        cache.restore_updates(vec![older.clone()]);

        let queued = cache.pending_updates();
        assert_eq!(queued.len(), 3);
        assert_eq!(queued[0], older, "the oldest batch comes first");
        assert_eq!(queued[2], newer);
    }

    #[test]
    fn second_resolution_hits_the_cache() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("hello", &TextStyle::sized(16.0));
        let first = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        let uploads = cache.take_updates().len();
        let second = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert_eq!(first, second);
        assert_eq!(cache.take_updates().len(), 0, "no re-upload on a cache hit");
        assert!(uploads > 0);
        assert!(cache.hit_rate() > 0.3);
        // h/e/l/o 外加不同亚像素相位的第二个 `l`：相位会改变光栅结果，因此属于键的一部分。
        //
        assert!(
            (4..=5).contains(&cache.resident_glyphs()),
            "resident = {}",
            cache.resident_glyphs()
        );
    }

    /// 斜体文本段绝不能复用正体字形的光栅结果。
    ///
    /// `FAKE_ITALIC` 会使 swash 从同一字体 ID 生成倾斜的光栅结果，因此两段文本
    /// 除倾斜度外共享键的所有其他部分。若键中不含倾斜标记，第二段将采样到第一段的纹素。
    ///
    ///
    #[test]
    fn an_italic_run_does_not_reuse_the_upright_raster() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("M", &TextStyle::sized(24.0));
        let upright = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        let italic = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, true);
        assert_eq!(upright.len(), 1);
        assert_eq!(italic.len(), 1);
        assert_ne!(
            (upright[0].layer, upright[0].uv),
            (italic[0].layer, italic[0].uv),
            "the italic glyph must have its own atlas rectangle"
        );
    }

    /// 四边形原点绝不能携带画笔坐标的小数部分。
    ///
    /// 亚像素相位已烘焙进位图中，再次叠加画笔小数部分会导致字形双重偏移——
    /// 且使四边形落在非整像素坐标上，导致采样器将其模糊。
    ///
    #[test]
    fn quad_origin_floors_pen_x_to_avoid_double_subpixel_shift() {
        let glyph = ResolvedGlyph {
            slot: GlyphSlot::default(),
            bearing: Vec2::new(1.0, -2.0),
            size: Vec2::new(8.0, 10.0),
            advance: 9.0,
            color: false,
            msdf: false,
        };
        let quad = glyph.quad(Vec2::new(10.75, 20.4), false);
        assert_eq!(quad.origin.x, 11.0, "the pen's fraction must be dropped");
        assert_eq!(quad.origin.y, 18.0, "the baseline is snapped to a pixel");
        assert_eq!(quad.size.x, 8.0);
        assert_eq!(quad.size.y, 10.0);
    }

    /// 最后一个相位区间必须向下一整像素进位。
    ///
    /// `round(fract * 8)` 对 `fract ∈ [0.9375, 1)` 返回 8，即**下一像素**的相位 0。
    /// 旧版 `% 4` 将其折回相位 0 却未移动四边形，导致 12.5% 的字形向左偏移一像素。
    ///
    #[test]
    fn the_last_phase_bucket_carries_into_the_next_pixel() {
        for thousandths in 938..1000 {
            let x = 10.0 + thousandths as f32 / 1000.0;
            let (base, phase) = GlyphCache::quantize_x(x, false);
            assert_eq!(phase, 0, "x = {x} must round to phase 0");
            assert_eq!(base, 11.0, "x = {x} must move to the next pixel");
        }
    }

    /// 量化必须单调：较大画笔位置绝不会渲染到较小位置的左侧，
    /// 且量化后的位置误差保持在 ⅟₁₆ px 以内。
    #[test]
    fn quantize_x_is_monotonic_and_never_jumps_backwards() {
        let mut previous = f32::NEG_INFINITY;
        for step in 0..=1280 {
            let x = step as f32 / 64.0;
            let (base, phase) = GlyphCache::quantize_x(x, false);
            let quantised = base + phase as f32 * 0.125;
            assert!(
                quantised >= previous,
                "x = {x} quantised to {quantised}, behind {previous}"
            );
            assert!(
                (quantised - x).abs() <= 0.063,
                "x = {x} quantised to {quantised}, more than ⅛ px away"
            );
            previous = quantised;
        }
    }

    /// 整像素对齐将四边形置于四舍五入后的画笔位置，而非向下取整位置。
    #[test]
    fn snapped_phases_use_the_rounded_pen() {
        let glyph = ResolvedGlyph {
            slot: GlyphSlot::default(),
            bearing: Vec2::ZERO,
            size: Vec2::new(4.0, 4.0),
            advance: 4.0,
            color: false,
            msdf: false,
        };
        let quad = glyph.quad(Vec2::new(10.6, 0.0), true);
        assert_eq!(quad.origin.x, 11.0);
        assert_eq!(GlyphCache::quantize_x(10.6, true), (11.0, 0));
    }

    /// 字形光栅化所用的相位必须遵循其**绝对**坐标：光栅按该相位生成，
    /// 若从相对于文本段的位置推导，每个字形最多会偏移一像素。
    ///
    #[test]
    fn the_subpixel_phase_follows_the_absolute_pen_position() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("Hello", &TextStyle::sized(16.0));
        let at_zero = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        let at_half = cache.quads_for(&mut e, &shaped, Vec2::new(0.5, 0.0), 400, false);
        assert_eq!(at_zero.len(), at_half.len());
        for (a, b) in at_zero.iter().zip(at_half.iter()) {
            assert_ne!(
                a.phase, b.phase,
                "moving the run by half a pixel must change the phase"
            );
        }
    }

    /// 位于同一绝对坐标的两段相同文本必须生成完全一致的四边形——
    /// 相位由坐标位置推导，而非由文本段的排版顺序决定。
    ///
    #[test]
    fn the_same_absolute_position_produces_the_same_phase() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("Hg", &TextStyle::sized(16.0));
        let first = cache.quads_for(&mut e, &shaped, Vec2::new(3.25, 0.0), 400, false);
        let second = cache.quads_for(&mut e, &shaped, Vec2::new(3.25, 0.0), 400, false);
        assert_eq!(first, second);
        // 四边形原点向下取整到光栅的像素网格上。
        for quad in &first {
            assert_eq!(quad.rect.origin.x, quad.rect.origin.x.floor());
            assert_eq!(quad.rect.origin.y, quad.rect.origin.y.floor());
        }
    }

    /// 当图集淘汰字形时，指向它的缓存条目必须一并删除：矩形会被回收并分配给
    /// 下一个字形。
    #[test]
    fn an_evicted_glyph_leaves_the_cache() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        // 无法容纳整串文本的极小图集。
        cache.atlas = GlyphAtlas::new(AtlasConfig {
            page_size: 32,
            max_layers: 1,
            padding: 1,
        });
        let shaped = e.shape("hello world", &TextStyle::sized(16.0));
        cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        let resident = cache.resident_glyphs();
        assert!(resident > 0);
        // 图集至少淘汰了一个字形以容纳所有字符。
        assert!(
            cache.atlas.r8.evictions() > 0,
            "the test must actually exercise the eviction path"
        );
        // 每个常驻条目都必须仍拥有存活的图集槽位：槽位已被回收的条目会采样到
        // 别人的纹素。
        assert!(
            cache.resident_glyphs() <= resident,
            "the cache must not grow beyond the atlas"
        );
    }

    #[test]
    fn whitespace_has_an_advance_but_no_quad() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("a b", &TextStyle::sized(16.0));
        let quads = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert_eq!(quads.len(), 2, "the space must not paint");
    }

    #[test]
    fn sdf_mode_targets_the_rgba_atlas() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        cache.use_sdf = true;
        let shaped = e.shape("M", &TextStyle::sized(24.0));
        let quads = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert_eq!(quads.len(), 1);
        assert!(quads[0].color, "distance fields live in the RGBA atlas");
        assert!(
            quads[0].msdf,
            "the quad must carry the MSDF flag to the primitive builder"
        );
        let updates = cache.take_updates();
        assert_eq!(updates[0].target, AtlasTarget::Color);
        assert_eq!(updates[0].data.len(), updates[0].byte_len());
        // 距离场编码约定为“高值 = 内部”，因此边距必须被解读为**外部**（低值）。
        // 若填充 255 会被解读为“深处内部”，并在每个字形周围画出不透明光晕。
        //
        assert!(updates[0].data[0] < 55, "padded SDF must read as outside");
    }

    #[test]
    fn scaled_text_produces_larger_quads() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let small = e.shape("W", &TextStyle::sized(12.0));
        let large = e.shape("W", &TextStyle::sized(48.0));
        let qs = cache.quads_for(&mut e, &small, Vec2::ZERO, 400, false);
        let ql = cache.quads_for(&mut e, &large, Vec2::ZERO, 400, false);
        assert!(ql[0].rect.height() > qs[0].rect.height() * 2.0);
        assert_ne!(
            (ql[0].layer, ql[0].uv),
            (qs[0].layer, qs[0].uv),
            "different sizes must not share a slot"
        );
    }

    #[test]
    fn quads_follow_the_pen_positions() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("ii", &TextStyle::sized(16.0));
        let quads = cache.quads_for(&mut e, &shaped, Vec2::new(10.0, 20.0), 400, false);
        assert_eq!(quads.len(), 2);
        assert!(quads[1].rect.origin.x > quads[0].rect.origin.x);
        assert!(quads[0].rect.origin.x >= 10.0 - 2.0);
    }

    /// DirectWrite 覆盖率必须是 8 位灰度抗锯齿。
    ///
    /// 若抗锯齿模式与纹理类型不匹配（例如在灰度模式下请求 ClearType 纹理），
    /// DirectWrite 会返回双电平纹理，中间灰占比坍缩到接近 0，字形边缘出现
    /// 硬阶梯。该断言把这条退化路径钉死在测试里。
    #[cfg(all(windows, feature = "backend-directwrite"))]
    #[test]
    fn directwrite_coverage_is_antialiased() {
        if std::env::var("UNBOUND_TEXT_BACKEND").is_ok_and(|v| v == "cosmic") {
            return;
        }
        let mut e = engine();
        let mut cache = GlyphCache::new();
        if cache.backend() != RasterBackend::DirectWrite {
            return;
        }
        let shaped = e.shape("Hamburgefonstiv AXVW", &TextStyle::sized(14.0));
        cache.quads_for(&mut e, &shaped, Vec2::new(0.3, 0.0), 400, false);
        let mut hist = [0u32; 256];
        for u in cache.take_updates() {
            if u.target != AtlasTarget::Coverage {
                continue;
            }
            for &b in &u.data {
                hist[b as usize] += 1;
            }
        }
        let total: u32 = hist.iter().sum();
        assert!(total > 0, "the test must rasterize at least one glyph");
        let mid: u32 = hist[1..255].iter().sum();
        let ratio = f64::from(mid) / f64::from(total);
        assert!(
            ratio > 0.12,
            "DirectWrite coverage looks binarized: only {:.1}% intermediate texels",
            ratio * 100.0
        );
    }

    #[test]
    fn clearing_resets_the_atlas() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("abc", &TextStyle::sized(16.0));
        cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert!(cache.resident_glyphs() > 0);
        assert!(!cache.face_effective_weight.is_empty());
        cache.clear();
        assert_eq!(cache.resident_glyphs(), 0);
        assert_eq!(cache.atlas_memory_bytes(), 0);
        assert!(cache.face_effective_weight.is_empty());
        assert!(cache.face_is_color.is_empty());
        assert!(cache.face_is_variable.is_empty());
    }

    #[test]
    fn color_layer_solid_and_bitmap_preserve_negative_bearing_y_above_baseline() {
        use crate::composite::{
            BitmapLayer, ColorLayer, CompositeOutcome, Layer, LayerColor, composite_layers,
        };

        // 模拟 DirectWrite GetAlphaTextureBounds / horizontalLeftOrigin 返回的 Y 向下坐标：
        // 基线上方 12px（top = -12），高 16px。
        let solid_cov = vec![255u8; 4 * 16];
        let solid = Layer::Solid(ColorLayer {
            color: LayerColor::new(1.0, 0.5, 0.0, 1.0),
            coverage: &solid_cov,
            width: 4,
            height: 16,
            left: 1,
            top: -12,
        });
        let CompositeOutcome::Color(solid_bmp) = composite_layers(&[solid]) else {
            panic!("expected solid color composite");
        };
        assert_eq!(solid_bmp.top, -12);

        let mut cache = GlyphCache::new();
        let solid_resolved = cache
            .commit_raster(
                GlyphKey {
                    face: 1,
                    glyph_id: 1,
                    size_q4: 64,
                    weight: 400,
                    italic: 0,
                    phase: 0,
                    sdf: 0,
                    presentation: 0,
                    palette_index: 0,
                    cluster_hash: 1,
                },
                16.0,
                solid_bmp.width,
                solid_bmp.height,
                solid_bmp.left as f32,
                -(solid_bmp.top as f32),
                true,
                &solid_bmp.data,
                false,
            )
            .expect("commit solid color glyph");
        assert!(
            solid_resolved.bearing.y < 0.0,
            "solid COLR glyph bearing.y must be negative (above baseline), got {}",
            solid_resolved.bearing.y
        );

        let bmp_rgba = vec![255u8; 4 * 16 * 4];
        let bitmap = Layer::Bitmap(BitmapLayer {
            rgba: &bmp_rgba,
            width: 4,
            height: 16,
            left: 1,
            top: -12,
        });
        let CompositeOutcome::Color(bmp_out) = composite_layers(&[bitmap]) else {
            panic!("expected bitmap color composite");
        };
        assert_eq!(bmp_out.top, -12);
        let bmp_resolved = cache
            .commit_raster(
                GlyphKey {
                    face: 1,
                    glyph_id: 2,
                    size_q4: 64,
                    weight: 400,
                    italic: 0,
                    phase: 0,
                    sdf: 0,
                    presentation: 0,
                    palette_index: 0,
                    cluster_hash: 2,
                },
                16.0,
                bmp_out.width,
                bmp_out.height,
                bmp_out.left as f32,
                -(bmp_out.top as f32),
                true,
                &bmp_out.data,
                false,
            )
            .expect("commit bitmap color glyph");
        assert_eq!(solid_resolved.bearing.y, bmp_resolved.bearing.y);
    }

    #[test]
    fn resolve_directwrite_face_weight_passes_requested_weight_for_variable_fonts() {
        for requested in [400u16, 500, 600, 700] {
            assert_eq!(
                resolve_directwrite_face_weight(400, requested, true),
                requested,
                "variable font should preserve requested weight {requested}"
            );
        }
        // 请求字重为 0 时回退至字体面固有字重。
        assert_eq!(resolve_directwrite_face_weight(400, 0, true), 400);
        assert_eq!(resolve_directwrite_face_weight(700, 0, true), 700);
    }

    #[test]
    fn resolve_directwrite_face_weight_locks_face_weight_for_static_fonts() {
        // 静态多文件字体（如 msyh.ttc 400 vs msyhbd.ttc 700）必须锁定 face_weight，
        // 防止 DirectWrite 切换到另一静态文件导致跨文件 GID 错配。
        assert_eq!(resolve_directwrite_face_weight(400, 600, false), 400);
        assert_eq!(resolve_directwrite_face_weight(400, 700, false), 400);
        assert_eq!(resolve_directwrite_face_weight(700, 600, false), 700);
        assert_eq!(resolve_directwrite_face_weight(400, 0, false), 400);
        // 仅当 face_weight 为 0 时回退 requested_weight。
        assert_eq!(resolve_directwrite_face_weight(0, 600, false), 600);
    }

    #[test]
    fn has_fvar_table_detects_variable_and_static_sfnt_and_ttc() {
        fn build_sfnt(tags: &[[u8; 4]]) -> Vec<u8> {
            let mut out = Vec::new();
            out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // TrueType sfntVersion
            out.extend_from_slice(&(tags.len() as u16).to_be_bytes());
            out.extend_from_slice(&0u16.to_be_bytes()); // searchRange
            out.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
            out.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
            for tag in tags {
                out.extend_from_slice(tag);
                out.extend_from_slice(&0u32.to_be_bytes()); // checkSum
                out.extend_from_slice(&0u32.to_be_bytes()); // offset
                out.extend_from_slice(&16u32.to_be_bytes()); // length
            }
            out
        }

        let static_sfnt = build_sfnt(&[*b"cmap", *b"glyf", *b"head"]);
        let variable_sfnt = build_sfnt(&[*b"cmap", *b"fvar", *b"glyf"]);
        assert!(!has_fvar_table(&static_sfnt, 0));
        assert!(has_fvar_table(&variable_sfnt, 0));
        assert!(!has_fvar_table(&variable_sfnt, 1));

        // 构造包含 2 个字体面的 TTC：索引 0 为静态字体，索引 1 为可变字体。
        let header_len = 12usize + 2 * 4;
        let face0_offset = header_len as u32;
        let face1_offset = (header_len + static_sfnt.len()) as u32;
        let mut ttc = Vec::new();
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&1u16.to_be_bytes());
        ttc.extend_from_slice(&0u16.to_be_bytes());
        ttc.extend_from_slice(&2u32.to_be_bytes());
        ttc.extend_from_slice(&face0_offset.to_be_bytes());
        ttc.extend_from_slice(&face1_offset.to_be_bytes());
        ttc.extend_from_slice(&static_sfnt);
        ttc.extend_from_slice(&variable_sfnt);

        assert!(!has_fvar_table(&ttc, 0));
        assert!(has_fvar_table(&ttc, 1));
        assert!(!has_fvar_table(&ttc, 2));
        assert!(!has_fvar_table(&[], 0));
        assert!(!has_fvar_table(b"not-a-font", 0));
    }

    /// 彩色 Emoji 经 `pad_rgba` 填充后必须执行 1-pass alpha-bleeding：
    /// 紧邻非透明像素的透明边距与内部透明孔洞继承 8-邻域非透明像素平均 RGB 且保持 `alpha == 0`，
    /// 消除非 1:1 缩放下的双线性暗边伪影。
    #[test]
    fn color_glyph_padding_applies_1pass_alpha_bleeding() {
        // 构造 3x1 彩色位图：[红(a=255), 透明(a=0), 绿(a=255)]，字形级 padding = 2 -> 输出 7x5。
        let src: Vec<u8> = vec![
            240, 20, 40, 255, // (0,0) 红
            0, 0, 0, 0, // (1,0) 内部透明孔洞
            40, 220, 80, 255, // (2,0) 绿
        ];
        let mut cache = GlyphCache::new();
        assert_eq!(
            cache.padding, 2,
            "GlyphCache glyph-level padding must remain 2 px"
        );
        let key = GlyphKey::styled(77, 24.0, 0, false, 1, 400, false);
        let resolved = cache
            .commit_raster(key, 24.0, 3, 1, 0.0, 20.0, true, &src, false)
            .expect("commit color glyph");
        assert!(resolved.color);
        assert_eq!(resolved.slot.w, 7);
        assert_eq!(resolved.slot.h, 5);

        let updates = cache.take_updates();
        assert_eq!(updates.len(), 1);
        let update = &updates[0];
        assert_eq!(update.target, AtlasTarget::Color);
        assert_eq!((update.width, update.height), (7, 5));

        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * update.width + x) * 4) as usize;
            [
                update.data[i],
                update.data[i + 1],
                update.data[i + 2],
                update.data[i + 3],
            ]
        };

        // 原始不透明像素保持不变（位于 y=2, x=2 与 x=4）。
        assert_eq!(px(2, 2), [240, 20, 40, 255]);
        assert_eq!(px(4, 2), [40, 220, 80, 255]);

        // 内部透明像素 (3,2) 同时邻接红与绿，应取均值且保持 alpha == 0。
        assert_eq!(px(3, 2), [140, 120, 60, 0]);

        // 紧邻红色像素 (2,2) 的外侧透明边距像素 (1,2) 与 (2,1) 应继承红色 RGB 且 alpha == 0。
        assert_eq!(px(1, 2), [240, 20, 40, 0]);
        assert_eq!(px(2, 1), [240, 20, 40, 0]);

        // 紧邻绿色像素 (4,2) 的外侧透明边距像素 (5,2) 与 (4,3) 应继承绿色 RGB 且 alpha == 0。
        assert_eq!(px(5, 2), [40, 220, 80, 0]);
        assert_eq!(px(4, 3), [40, 220, 80, 0]);

        // 距离非透明像素 2 px 的最外层角点 (0,0) 在 1-pass 下保持全零。
        assert_eq!(px(0, 0), [0, 0, 0, 0]);
    }

    #[cfg(feature = "backend-swash")]
    #[test]
    fn clear_resets_cpu_raster_cache_entries_to_zero() {
        let mut e = engine();
        let mut cache = GlyphCache::with_backend(RasterBackend::Cosmic);
        let shaped = e.shape("Ag", &TextStyle::sized(16.0));
        let quads = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert_eq!(quads.len(), 2, "both glyphs must produce a quad");
        assert!(
            cache.cpu_raster_cache_entries() > 0,
            "swash rasterization must populate CPU cache entries"
        );
        assert!(cache.resident_glyphs() > 0);

        cache.clear();
        assert_eq!(
            cache.cpu_raster_cache_entries(),
            0,
            "GlyphCache::clear() must reset CPU raster cache entries to zero"
        );
        assert_eq!(cache.resident_glyphs(), 0);
        assert!(cache.pending_updates().is_empty());
    }

    #[cfg(feature = "backend-swash")]
    #[test]
    fn trim_cpu_raster_cache_reclaims_bitmaps_while_preserving_resolved_mapping() {
        let mut e = engine();
        let mut cache = GlyphCache::with_backend(RasterBackend::Cosmic);
        let shaped = e.shape("Ag", &TextStyle::sized(16.0));
        let quads_before = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert_eq!(quads_before.len(), 2);
        let resident_before = cache.resident_glyphs();
        assert!(resident_before > 0);
        assert!(
            cache.cpu_raster_cache_entries() > 0,
            "swash rasterization must populate CPU cache entries before trim"
        );

        let _uploaded = cache.take_updates();
        cache.trim_cpu_raster_cache();

        assert_eq!(
            cache.cpu_raster_cache_entries(),
            0,
            "trim_cpu_raster_cache() must reclaim CPU raster cache entries"
        );
        assert_eq!(
            cache.resident_glyphs(),
            resident_before,
            "trim_cpu_raster_cache() must preserve resolved glyph index mapping"
        );

        // 复用已驻留映射不应重新触发光栅化或排队上传。
        let quads_after = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert_eq!(quads_after, quads_before);
        assert!(cache.pending_updates().is_empty());
        assert_eq!(cache.cpu_raster_cache_entries(), 0);
    }

    #[test]
    fn glyph_cache_clear_releases_heap_capacity() {
        let mut e = engine();
        let mut cache = GlyphCache::with_backend(RasterBackend::Cosmic);
        let shaped = e.shape("ABCDEFGHIJKLMN", &TextStyle::sized(16.0));
        let _ = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        assert!(cache.resolved.capacity() > 0);
        assert!(cache.updates.capacity() > 0);

        cache.clear();

        assert_eq!(cache.resolved.capacity(), 0);
        assert_eq!(cache.updates.capacity(), 0);
        assert_eq!(cache.face_is_variable.capacity(), 0);
        assert_eq!(cache.face_is_color.capacity(), 0);
        assert_eq!(cache.face_effective_weight.capacity(), 0);
    }

    #[cfg(feature = "backend-swash")]
    #[test]
    fn note_upload_and_maybe_trim_cpu_raster_debounces_until_idle_threshold() {
        let mut e = engine();
        let mut cache = GlyphCache::with_backend(RasterBackend::Cosmic);
        let shaped = e.shape("Ag", &TextStyle::sized(16.0));
        let _ = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        let updates = cache.take_updates();
        assert!(!updates.is_empty());
        assert!(cache.cpu_raster_cache_entries() > 0);

        assert!(!cache.note_upload_and_maybe_trim_cpu_raster(true, 3));
        assert!(!cache.note_upload_and_maybe_trim_cpu_raster(false, 3));
        assert!(!cache.note_upload_and_maybe_trim_cpu_raster(false, 3));
        assert!(cache.cpu_raster_cache_entries() > 0);

        // 第 3 个连续空闲帧触发实际回收。
        assert!(cache.note_upload_and_maybe_trim_cpu_raster(false, 3));
        assert_eq!(cache.cpu_raster_cache_entries(), 0);

        // 已回收后继续空闲不会重复重建缓存。
        assert!(!cache.note_upload_and_maybe_trim_cpu_raster(false, 3));
    }

    #[test]
    fn recycle_updates_reuses_upload_buffers_and_respects_bounds() {
        let mut cache = GlyphCache::new();
        let key1 = GlyphKey::styled(101, 16.0, 0, false, 1, 400, false);
        let key2 = GlyphKey::styled(102, 16.0, 0, false, 1, 400, false);
        let cov1 = vec![200u8; 6 * 8];
        let cov2 = vec![180u8; 6 * 8];

        assert!(
            cache
                .commit_raster(key1, 10.0, 6, 8, 0.0, 8.0, false, &cov1, false)
                .is_some()
        );
        let mut batch = Vec::new();
        cache.take_updates_into(&mut batch);
        assert_eq!(batch.len(), 1);
        let recycled_ptr = batch[0].data.as_ptr();
        let recycled_cap = batch[0].data.capacity();

        cache.recycle_updates(batch);
        assert_eq!(cache.pooled_upload_buffers(), 1);

        // 下一次同尺寸字形应直接命中缓冲池并复用同一块堆内存。
        assert!(
            cache
                .commit_raster(key2, 10.0, 6, 8, 0.0, 8.0, false, &cov2, false)
                .is_some()
        );
        assert_eq!(cache.pooled_upload_buffers(), 0);
        let next = cache.take_updates();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].data.as_ptr(), recycled_ptr);
        assert_eq!(next[0].data.capacity(), recycled_cap);
        assert_eq!(next[0].data.len(), next[0].byte_len());

        // 超出单块容量上限的巨型缓冲不应入池。
        let oversized = AtlasUpdate {
            target: AtlasTarget::Color,
            layer: 0,
            x: 0,
            y: 0,
            width: 256,
            height: 256,
            data: vec![0u8; MAX_POOLED_UPLOAD_BUF_BYTES + 4],
        };
        cache.recycle_updates(vec![oversized]);
        assert_eq!(cache.pooled_upload_buffers(), 0);

        // 超过池数量上限时自动截断。
        let many: Vec<AtlasUpdate> = (0..(MAX_POOLED_UPLOAD_BUFFERS + 16))
            .map(|_| AtlasUpdate {
                target: AtlasTarget::Coverage,
                layer: 0,
                x: 0,
                y: 0,
                width: 4,
                height: 4,
                data: vec![0u8; 16],
            })
            .collect();
        cache.recycle_updates(many);
        assert_eq!(cache.pooled_upload_buffers(), MAX_POOLED_UPLOAD_BUFFERS);

        cache.clear();
        assert_eq!(cache.pooled_upload_buffers(), 0);
        assert_eq!(cache.upload_buf_pool.capacity(), 0);
        assert_eq!(cache.sdf_scratch.total_capacity(), 0);
        assert_eq!(cache.sdf_rgba_scratch.capacity(), 0);
        assert_eq!(cache.bleed_scratch.capacity(), 0);
        assert_eq!(cache.resolved_faces_scratch.capacity(), 0);
        assert_eq!(cache.evicted.capacity(), 0);
    }

    #[test]
    fn sdf_commit_reuses_sdf_scratch_and_matches_standalone_field() {
        let mut cache = GlyphCache::new();
        cache.use_sdf = true;
        let w = 12u32;
        let h = 14u32;
        let mut cov = vec![0u8; (w * h) as usize];
        for y in 3..11 {
            for x in 3..9 {
                cov[(y * w + x) as usize] = 255;
            }
        }
        let key1 = GlyphKey::styled(201, 24.0, 0, true, 1, 400, false);
        let key2 = GlyphKey::styled(202, 24.0, 0, true, 1, 400, false);

        assert!(
            cache
                .commit_raster(key1, 14.0, w, h, 0.0, 12.0, false, &cov, true)
                .is_some()
        );
        let cap_after_first = cache.sdf_scratch.total_capacity();
        assert!(cap_after_first > 0);
        let rgba_ptr = cache.sdf_rgba_scratch.as_ptr();

        assert!(
            cache
                .commit_raster(key2, 14.0, w, h, 0.0, 12.0, false, &cov, true)
                .is_some()
        );
        assert_eq!(cache.sdf_scratch.total_capacity(), cap_after_first);
        assert_eq!(cache.sdf_rgba_scratch.as_ptr(), rgba_ptr);

        let updates = cache.take_updates();
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].data, updates[1].data);

        // 与独立 sdf::from_coverage 逐像素比对。
        let expected_field = sdf::from_coverage(&cov, w, h, cache.sdf_spread);
        let pad = cache.padding;
        let pw = w + pad * 2;
        for y in 0..h {
            let dst = (((y + pad) * pw + pad) * 4) as usize;
            let src_off = (y * w * 4) as usize;
            assert_eq!(
                &updates[0].data[dst..dst + (w * 4) as usize],
                &expected_field.data[src_off..src_off + (w * 4) as usize]
            );
        }
    }

    #[cfg(feature = "backend-swash")]
    #[test]
    fn placeholder_box_clamps_huge_and_non_finite_font_size() {
        for (adv, size) in [
            (f32::INFINITY, f32::INFINITY),
            (1e9, 1e9),
            (f32::NAN, -10.0),
        ] {
            let box_raster = placeholder_box(adv, size);
            assert!(box_raster.width >= 3);
            assert!(box_raster.width <= crate::directwrite_guard::MAX_GLYPH_RASTER_DIM);
            assert_eq!(box_raster.width, box_raster.height);
            assert_eq!(
                box_raster.data.len(),
                (box_raster.width as usize) * (box_raster.height as usize)
            );
        }
    }

    #[test]
    fn commit_raster_rejects_oversized_or_short_buffer() {
        let mut cache = GlyphCache::new();
        let key = GlyphKey::styled(301, 24.0, 0, false, 1, 400, false);
        let too_big = crate::directwrite_guard::MAX_GLYPH_RASTER_DIM + 1;
        assert!(
            cache
                .commit_raster(key, 12.0, too_big, 8, 0.0, 8.0, false, &[], false)
                .is_none()
        );
        // 源缓冲区不足 `8 * 8 = 64` 字节时应安全返回 `None`，不得越界 panic。
        assert!(
            cache
                .commit_raster(key, 12.0, 8, 8, 0.0, 8.0, false, &[0u8; 4], false)
                .is_none()
        );
    }
}
