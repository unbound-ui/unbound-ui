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

const MAX_FACE_WEIGHT_CACHE_ENTRIES: usize = 4096;
#[cfg(feature = "backend-swash")]
const MAX_CPU_RASTER_CACHE_ENTRIES: usize = 4096;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtlasTarget {
    Coverage,
    Color,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RasterBackend {
    DirectWrite,
    Cosmic,
}

#[allow(clippy::derivable_impls)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct AtlasUpdate {
    pub target: AtlasTarget,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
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

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ResolvedGlyph {
    pub slot: GlyphSlot,
    pub bearing: Vec2,
    pub size: Vec2,
    pub advance: f32,
    pub color: bool,
    pub msdf: bool,
}

impl ResolvedGlyph {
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

    #[must_use]
    pub fn quad(&self, pen: Vec2, snap_phases: bool) -> Rect {
        self.quad_with_mode(pen, PhaseMode::from(snap_phases))
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GlyphQuad {
    pub rect: Rect,
    pub uv: [f32; 4],
    pub layer: u32,
    pub color: bool,
    pub msdf: bool,
    pub phase: u8,
}

#[cfg(feature = "backend-swash")]
#[derive(Clone, Debug, PartialEq)]
pub struct CosmicRaster {
    pub width: u32,
    pub height: u32,
    pub left: f32,
    pub top: f32,
    pub is_color: bool,
    pub data: Vec<u8>,
}

#[cfg(feature = "backend-swash")]
fn placeholder_box(advance: f32, font_size: f32) -> CosmicRaster {
    let safe_font_size = if font_size.is_finite() && font_size > 0.0 {
        font_size.min(crate::directwrite_guard::MAX_GLYPH_RASTER_DIM as f32)
    } else {
        14.0
    };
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
        left: 1.0,
        top: (safe_font_size * 0.8).round(),
        is_color: false,
        data,
    }
}

#[allow(dead_code)]
enum ClusterResolution {
    Rendered(ResolvedGlyph),
    NotColor,
    Fallback { force_cosmic: bool },
}

#[derive(Copy, Clone)]
struct ResolvedFaceMeta {
    face: fontdb::ID,
    face_id: u32,
    is_color: bool,
    effective_weight: u16,
}

const MAX_POOLED_UPLOAD_BUFFERS: usize = 64;

const MAX_POOLED_UPLOAD_BUF_BYTES: usize = 64 * 1024;

pub struct GlyphCache {
    settings: TextRenderSettings,
    #[cfg(feature = "backend-swash")]
    swash: SwashCache,
    #[cfg(feature = "backend-swash")]
    mono_scale: swash::scale::ScaleContext,
    pub atlas: GlyphAtlas,
    resolved: FxHashMap<GlyphKey, ResolvedGlyph>,
    updates: Vec<AtlasUpdate>,
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub use_sdf: bool,
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub sdf_spread: f32,
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub padding: u32,
    #[deprecated(note = "use TextRenderSettings and GlyphCache::apply_settings instead")]
    pub snap_phases: bool,
    faces: Vec<fontdb::ID>,
    face_index: FxHashMap<fontdb::ID, u32>,
    face_is_variable: FxHashMap<fontdb::ID, bool>,
    face_is_color: FxHashMap<fontdb::ID, bool>,
    face_effective_weight: FxHashMap<(fontdb::ID, u16), u16>,
    cached_font_epoch: Option<u64>,
    evicted: Vec<GlyphKey>,
    misses: u64,
    hits: u64,
    backend: RasterBackend,
    #[cfg(all(windows, feature = "backend-directwrite"))]
    directwrite: Option<crate::directwrite::DirectWriteRasterizer>,
    fallback_count: u64,
    last_fallback_reason: Option<String>,
    idle_frames_since_upload: u32,
    cpu_raster_dirty: bool,
    upload_buf_pool: Vec<Vec<u8>>,
    #[cfg(feature = "backend-swash")]
    raster_scratch: Vec<u8>,
    sdf_scratch: sdf::SdfScratch,
    sdf_rgba_scratch: Vec<u8>,
    bleed_scratch: Vec<u8>,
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
        let requested = match std::env::var("UNBOUND_TEXT_BACKEND").ok().as_deref() {
            Some("cosmic") => RasterBackend::Cosmic,
            Some("directwrite") => RasterBackend::DirectWrite,
            _ => RasterBackend::default(),
        };
        Self::with_backend(requested)
    }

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

    pub fn record_fallback(&mut self, reason: impl Into<String>) {
        self.fallback_count = self.fallback_count.saturating_add(1);
        self.last_fallback_reason = Some(reason.into());
    }

    #[must_use]
    pub fn fallback_count(&self) -> u64 {
        self.fallback_count
    }

    #[must_use]
    pub fn last_fallback_reason(&self) -> Option<&str> {
        self.last_fallback_reason.as_deref()
    }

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
        let deviation = if !cfg!(feature = "backend-swash")
            && self.settings.emoji_fallback == crate::settings::EmojiFallback::Swash
        {
            Some(TextRenderReport::KNOWN_DEVIATION_NO_SWASH_FALLBACK)
        } else {
            None
        };
        (path, deviation)
    }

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

    #[must_use]
    pub fn backend(&self) -> RasterBackend {
        self.backend
    }

    #[must_use]
    pub fn settings(&self) -> &TextRenderSettings {
        &self.settings
    }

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
        resolved_settings.raster_backend = self.backend;
        self.settings = resolved_settings;
        tier
    }

    fn face_id(&mut self, face: fontdb::ID) -> u32 {
        if let Some(i) = self.face_index.get(&face) {
            return *i;
        }
        let i = self.faces.len() as u32;
        self.faces.push(face);
        self.face_index.insert(face, i);
        i
    }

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

    pub fn begin_frame(&mut self, frame: u64) {
        self.atlas.begin_frame(frame);
    }

    pub fn take_updates(&mut self) -> Vec<AtlasUpdate> {
        core::mem::take(&mut self.updates)
    }

    pub fn take_updates_into(&mut self, out: &mut Vec<AtlasUpdate>) {
        out.clear();
        out.append(&mut self.updates);
    }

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

    pub fn restore_updates(&mut self, mut updates: Vec<AtlasUpdate>) {
        if updates.is_empty() {
            return;
        }
        updates.append(&mut self.updates);
        self.updates = updates;
    }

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

    #[must_use]
    pub fn phase_mode(&self) -> PhaseMode {
        self.settings.phase_mode
    }

    pub fn set_phase_mode(&mut self, mode: PhaseMode) {
        if self.settings.phase_mode != mode {
            let mut settings = self.settings.clone();
            settings.phase_mode = mode;
            self.apply_settings(&settings, None);
        }
    }

    #[must_use]
    pub fn quantize_x(x: f32, snap_phases: bool) -> (f32, u8) {
        PhaseMode::from(snap_phases).quantize_x(x)
    }

    #[must_use]
    pub fn quantize_x_mode(x: f32, mode: PhaseMode) -> (f32, u8) {
        mode.quantize_x(x)
    }

    #[must_use]
    pub fn phase_for(x: f32) -> u8 {
        PhaseMode::Eight.quantize_x(x).1
    }

    #[must_use]
    pub fn phase_at(&self, pen_x: f32) -> u8 {
        self.settings.phase_mode.quantize_x(pen_x).1
    }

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

    fn cached(&mut self, key: &GlyphKey) -> Option<ResolvedGlyph> {
        let hit = self.resolved.get(key).copied()?;
        if !hit.slot.is_valid() {
            return None;
        }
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

        let use_sdf = sdf_mode && !is_color;
        let pad = self.padding;
        let pad2 = pad.checked_mul(2)?;
        let padded_w = width.checked_add(pad2)?;
        let padded_h = height.checked_add(pad2)?;
        let padded_pixels = usize::try_from(padded_w)
            .ok()?
            .checked_mul(usize::try_from(padded_h).ok()?)?;
        let padded_rgba_bytes = padded_pixels.checked_mul(4)?;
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

        let sz = self.atlas.r8.page_size() as f32;
        resolved.slot.uv = [
            resolved.slot.x as f32 / sz,
            resolved.slot.y as f32 / sz,
            (resolved.slot.x + resolved.slot.w) as f32 / sz,
            (resolved.slot.y + resolved.slot.h) as f32 / sz,
        ];

        for key in evicted.drain(..) {
            self.resolved.remove(&key);
        }
        self.evicted = evicted;

        self.resolved.insert(key, resolved);
        Some(resolved)
    }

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
            if let Some(raster) =
                self.rasterize_mono_silhouette(engine, face, glyph, phase_offset, italic, weight)
            {
                return Some(raster);
            }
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

    #[cfg(feature = "backend-swash")]
    fn mono_placeholder(&mut self, glyph: &PositionedGlyph) -> CosmicRaster {
        self.record_fallback(format!(
            "glyph {} has no base outline; mono presentation uses the placeholder box",
            glyph.glyph_id
        ));
        placeholder_box(glyph.w, glyph.font_size)
    }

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
            self.settings.emoji_backend = backend_before_fallback;
        }
        self.resolved_faces_scratch = resolved_faces;
        out
    }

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

    #[must_use]
    pub const fn base_layer(&self) -> u32 {
        self.atlas.base_layer()
    }

    pub fn set_base_layer(&mut self, base_layer: u32) {
        if self.atlas.base_layer() != base_layer {
            self.atlas.set_base_layer(base_layer);
            self.clear();
        }
    }

    pub const DEFAULT_CPU_RASTER_IDLE_TRIM_FRAMES: u32 = 30;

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
    }

    #[must_use]
    pub fn atlas_memory_bytes(&self) -> u64 {
        self.atlas.allocated_bytes()
    }

    #[must_use]
    pub fn allocated_bytes(&self) -> u64 {
        self.atlas.allocated_bytes()
    }
}

#[cfg_attr(
    not(any(
        feature = "backend-swash",
        all(windows, feature = "backend-directwrite"),
        test
    )),
    allow(dead_code)
)]
fn pad_r8_into(src: &[u8], w: u32, h: u32, pad: u32, out: &mut [u8]) {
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

#[cfg_attr(
    not(any(
        feature = "backend-swash",
        all(windows, feature = "backend-directwrite"),
        test
    )),
    allow(dead_code)
)]
fn pad_field_into(src: &[u8], w: u32, h: u32, pad: u32, out: &mut [u8]) {
    let pw = w + pad * 2;
    for y in 0..h {
        let dst = (((y + pad) * pw + pad) * 4) as usize;
        let src_off = (y * w * 4) as usize;
        out[dst..dst + (w * 4) as usize].copy_from_slice(&src[src_off..src_off + (w * 4) as usize]);
    }
}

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
        let narrow = placeholder_box(6.0, 32.0);
        assert!(
            narrow.width < raster.width,
            "a narrow advance must shrink the box"
        );
    }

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
        let src = [255u8, 128, 64, 200, 40, 10];
        let out = pad_r8(&src, 2, 3, 2);
        let pw = 2 + 4;
        assert_eq!(out.len(), pw * (3 + 4));
        for x in 0..pw {
            assert_eq!(out[x], 0, "top gutter at x={x}");
            assert_eq!(out[(3 + 3) * pw + x], 0, "bottom gutter at x={x}");
        }
        for y in 0..7 {
            assert_eq!(out[y * pw], 0, "left gutter at y={y}");
            assert_eq!(out[y * pw + pw - 1], 0, "right gutter at y={y}");
        }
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

    #[test]
    fn a_failed_upload_puts_the_glyphs_back_into_the_queue() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("Ag", &TextStyle::sized(16.0));
        let _ = cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);

        let updates = cache.take_updates();
        assert_eq!(updates.len(), 2);
        assert!(cache.pending_updates().is_empty(), "the batch was drained");

        cache.restore_updates(updates);
        assert_eq!(
            cache.pending_updates().len(),
            2,
            "the glyphs would be lost for good"
        );
        assert!(cache.pending_update_bytes() > 0);

        let again = cache.take_updates();
        assert_eq!(again.len(), 2);
        assert!(cache.pending_updates().is_empty());
    }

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
        assert!(
            (4..=5).contains(&cache.resident_glyphs()),
            "resident = {}",
            cache.resident_glyphs()
        );
    }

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

    #[test]
    fn the_last_phase_bucket_carries_into_the_next_pixel() {
        for thousandths in 938..1000 {
            let x = 10.0 + thousandths as f32 / 1000.0;
            let (base, phase) = GlyphCache::quantize_x(x, false);
            assert_eq!(phase, 0, "x = {x} must round to phase 0");
            assert_eq!(base, 11.0, "x = {x} must move to the next pixel");
        }
    }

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

    #[test]
    fn the_same_absolute_position_produces_the_same_phase() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        let shaped = e.shape("Hg", &TextStyle::sized(16.0));
        let first = cache.quads_for(&mut e, &shaped, Vec2::new(3.25, 0.0), 400, false);
        let second = cache.quads_for(&mut e, &shaped, Vec2::new(3.25, 0.0), 400, false);
        assert_eq!(first, second);
        for quad in &first {
            assert_eq!(quad.rect.origin.x, quad.rect.origin.x.floor());
            assert_eq!(quad.rect.origin.y, quad.rect.origin.y.floor());
        }
    }

    #[test]
    fn an_evicted_glyph_leaves_the_cache() {
        let mut e = engine();
        let mut cache = GlyphCache::new();
        cache.atlas = GlyphAtlas::new(AtlasConfig {
            page_size: 32,
            max_layers: 1,
            padding: 1,
        });
        let shaped = e.shape("hello world", &TextStyle::sized(16.0));
        cache.quads_for(&mut e, &shaped, Vec2::ZERO, 400, false);
        let resident = cache.resident_glyphs();
        assert!(resident > 0);
        assert!(
            cache.atlas.r8.evictions() > 0,
            "the test must actually exercise the eviction path"
        );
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
        assert_eq!(resolve_directwrite_face_weight(400, 0, true), 400);
        assert_eq!(resolve_directwrite_face_weight(700, 0, true), 700);
    }

    #[test]
    fn resolve_directwrite_face_weight_locks_face_weight_for_static_fonts() {
        assert_eq!(resolve_directwrite_face_weight(400, 600, false), 400);
        assert_eq!(resolve_directwrite_face_weight(400, 700, false), 400);
        assert_eq!(resolve_directwrite_face_weight(700, 600, false), 700);
        assert_eq!(resolve_directwrite_face_weight(400, 0, false), 400);
        assert_eq!(resolve_directwrite_face_weight(0, 600, false), 600);
    }

    #[test]
    fn has_fvar_table_detects_variable_and_static_sfnt_and_ttc() {
        fn build_sfnt(tags: &[[u8; 4]]) -> Vec<u8> {
            let mut out = Vec::new();
            out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
            out.extend_from_slice(&(tags.len() as u16).to_be_bytes());
            out.extend_from_slice(&0u16.to_be_bytes());
            out.extend_from_slice(&0u16.to_be_bytes());
            out.extend_from_slice(&0u16.to_be_bytes());
            for tag in tags {
                out.extend_from_slice(tag);
                out.extend_from_slice(&0u32.to_be_bytes());
                out.extend_from_slice(&0u32.to_be_bytes());
                out.extend_from_slice(&16u32.to_be_bytes());
            }
            out
        }

        let static_sfnt = build_sfnt(&[*b"cmap", *b"glyf", *b"head"]);
        let variable_sfnt = build_sfnt(&[*b"cmap", *b"fvar", *b"glyf"]);
        assert!(!has_fvar_table(&static_sfnt, 0));
        assert!(has_fvar_table(&variable_sfnt, 0));
        assert!(!has_fvar_table(&variable_sfnt, 1));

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

    #[test]
    fn color_glyph_padding_applies_1pass_alpha_bleeding() {
        let src: Vec<u8> = vec![240, 20, 40, 255, 0, 0, 0, 0, 40, 220, 80, 255];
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

        assert_eq!(px(2, 2), [240, 20, 40, 255]);
        assert_eq!(px(4, 2), [40, 220, 80, 255]);

        assert_eq!(px(3, 2), [140, 120, 60, 0]);

        assert_eq!(px(1, 2), [240, 20, 40, 0]);
        assert_eq!(px(2, 1), [240, 20, 40, 0]);

        assert_eq!(px(5, 2), [40, 220, 80, 0]);
        assert_eq!(px(4, 3), [40, 220, 80, 0]);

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

        assert!(cache.note_upload_and_maybe_trim_cpu_raster(false, 3));
        assert_eq!(cache.cpu_raster_cache_entries(), 0);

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
        assert!(
            cache
                .commit_raster(key, 12.0, 8, 8, 0.0, 8.0, false, &[0u8; 4], false)
                .is_none()
        );
    }
}
