#![cfg(all(windows, feature = "backend-directwrite"))]

use core::mem::ManuallyDrop;

use rustc_hash::FxHashMap;

use crate::directwrite_guard::{
    BoundedLruCache, MAX_TEXT_FORMAT_CACHE_ENTRIES, checked_glyph_buffer_len,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_GLYPH_IMAGE_DATA,
    DWRITE_GLYPH_IMAGE_FORMATS, DWRITE_GLYPH_IMAGE_FORMATS_COLR, DWRITE_GLYPH_IMAGE_FORMATS_JPEG,
    DWRITE_GLYPH_IMAGE_FORMATS_PNG, DWRITE_GLYPH_IMAGE_FORMATS_SVG,
    DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE, DWRITE_GLYPH_OFFSET, DWRITE_GLYPH_RUN,
    DWRITE_GRID_FIT_MODE_DISABLED, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    DWRITE_TEXTURE_ALIASED_1x1, DWriteCreateFactory, IDWriteFactory, IDWriteFactory2,
    IDWriteFactory4, IDWriteFont, IDWriteFontCollection, IDWriteFontFace, IDWriteFontFace2,
    IDWriteFontFace4,
};
use windows::core::{BOOL, Interface, PCWSTR};
use windows_numerics::Vector2;

const DWRITE_E_NOCOLOR: windows::core::HRESULT = windows::core::HRESULT(0x8898_500C_u32 as i32);

pub struct RasterizedGlyph {
    pub width: u32,
    pub height: u32,
    pub bearing_x: f32,
    pub bearing_y: f32,
    pub data: Vec<u8>,
}

#[derive(Copy, Clone, Debug)]
pub struct ClusterGlyph {
    pub glyph_id: u16,
    pub advance: f32,
    pub offset_x: f32,
    pub offset_y: f32,
}

pub enum ColorLayerRaster {
    Solid {
        color: [f32; 4],
        width: u32,
        height: u32,
        left: i32,
        top: i32,
        coverage: Vec<u8>,
    },
    Bitmap {
        width: u32,
        height: u32,
        left: i32,
        top: i32,
        rgba: Vec<u8>,
    },
}

pub enum ColorClusterOutcome {
    Layers(Vec<ColorLayerRaster>),
    NotColor,
    Unsupported(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FaceKey {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

pub struct DirectWriteRasterizer {
    factory: IDWriteFactory2,
    collection: IDWriteFontCollection,
    faces: FxHashMap<FaceKey, Option<IDWriteFontFace>>,
    color_faces: FxHashMap<FaceKey, bool>,
}

pub type DirectWriteEngine = DirectWriteRasterizer;

fn shared_dwrite_factory_and_collection() -> Option<(IDWriteFactory2, IDWriteFontCollection)> {
    use std::sync::{Mutex, OnceLock};

    static SHARED: OnceLock<Mutex<Option<(IDWriteFactory2, IDWriteFontCollection)>>> =
        OnceLock::new();
    let cell = SHARED.get_or_init(|| {
        let state = (|| {
            let factory: IDWriteFactory =
                unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
            let factory2: IDWriteFactory2 = factory.cast().ok()?;
            let mut collection = None;
            unsafe { factory.GetSystemFontCollection(&mut collection, false) }.ok()?;
            Some((factory2, collection?))
        })();
        Mutex::new(state)
    });
    let guard = cell.lock().ok()?;
    guard.as_ref().map(|(f, c)| (f.clone(), c.clone()))
}

impl DirectWriteRasterizer {
    pub fn new() -> Option<Self> {
        let (factory, collection) = shared_dwrite_factory_and_collection()?;
        Some(Self {
            factory,
            collection,
            faces: FxHashMap::default(),
            color_faces: FxHashMap::default(),
        })
    }

    fn face_for(&mut self, key: &FaceKey) -> Option<IDWriteFontFace> {
        if let Some(cached) = self.faces.get(key) {
            return cached.clone();
        }
        let found = self.find_face(key);
        self.faces.insert(key.clone(), found.clone());
        found
    }

    pub fn is_color_face(&mut self, key: &FaceKey) -> bool {
        if let Some(v) = self.color_faces.get(key) {
            return *v;
        }
        let Some(face) = self.face_for(key) else {
            return false;
        };
        let is_color = match face.cast::<IDWriteFontFace2>() {
            Ok(face2) => unsafe { face2.IsColorFont() }.as_bool(),
            Err(_) => false,
        };
        self.color_faces.insert(key.clone(), is_color);
        is_color
    }

    pub fn color_palette_count(&mut self, key: &FaceKey) -> Option<u32> {
        let face = self.face_for(key)?;
        let face2 = face.cast::<IDWriteFontFace2>().ok()?;
        Some(unsafe { face2.GetColorPaletteCount() })
    }

    pub fn rasterize(
        &mut self,
        key: &FaceKey,
        glyph_id: u16,
        font_size: f32,
        advance: f32,
        phase_offset: f32,
        mono: bool,
    ) -> Option<RasterizedGlyph> {
        if !font_size.is_finite() || font_size <= 0.0 {
            return None;
        }
        let face = self.face_for(key)?;

        if !mono {
            if let Ok(face2) = face.cast::<IDWriteFontFace2>() {
                if unsafe { face2.IsColorFont() }.as_bool() {
                    return None;
                }
            }
        }

        let indices = [glyph_id];
        let advances = [advance.max(0.0)];
        let offsets = [DWRITE_GLYPH_OFFSET::default()];
        let mut run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(face)),
            fontEmSize: font_size,
            glyphCount: 1,
            glyphIndices: indices.as_ptr(),
            glyphAdvances: advances.as_ptr(),
            glyphOffsets: offsets.as_ptr(),
            isSideways: BOOL(0),
            bidiLevel: 0,
        };
        let rendering_mode = DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC;
        let analysis = unsafe {
            self.factory.CreateGlyphRunAnalysis(
                &run,
                None,
                rendering_mode,
                DWRITE_MEASURING_MODE_NATURAL,
                DWRITE_GRID_FIT_MODE_DISABLED,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                phase_offset,
                0.0,
            )
        };
        unsafe { ManuallyDrop::drop(&mut run.fontFace) };
        let analysis = analysis.ok()?;

        let texture = DWRITE_TEXTURE_ALIASED_1x1;
        let bounds = unsafe { analysis.GetAlphaTextureBounds(texture) }.ok()?;
        let width = bounds.right.saturating_sub(bounds.left).max(0) as u32;
        let height = bounds.bottom.saturating_sub(bounds.top).max(0) as u32;
        if width == 0 || height == 0 {
            return Some(RasterizedGlyph {
                width: 0,
                height: 0,
                bearing_x: 0.0,
                bearing_y: 0.0,
                data: Vec::new(),
            });
        }
        let buf_len = checked_glyph_buffer_len(width, height, 1)?;
        let mut data = vec![0u8; buf_len];
        unsafe { analysis.CreateAlphaTexture(texture, &bounds, &mut data) }.ok()?;
        Some(RasterizedGlyph {
            width,
            height,
            bearing_x: bounds.left as f32,
            bearing_y: bounds.top as f32,
            data,
        })
    }

    pub fn rasterize_color_cluster(
        &mut self,
        key: &FaceKey,
        glyphs: &[ClusterGlyph],
        font_size: f32,
        palette_index: u32,
    ) -> ColorClusterOutcome {
        if glyphs.is_empty() {
            return ColorClusterOutcome::NotColor;
        }
        if !font_size.is_finite() || font_size <= 0.0 {
            return ColorClusterOutcome::Unsupported("non-finite or non-positive font size");
        }
        if !self.is_color_face(key) {
            return ColorClusterOutcome::NotColor;
        }
        let Some(face) = self.face_for(key) else {
            return ColorClusterOutcome::Unsupported("font face resolution failed");
        };
        let Ok(factory4) = self.factory.cast::<IDWriteFactory4>() else {
            return ColorClusterOutcome::Unsupported(
                "this DirectWrite version does not expose color layer traversal",
            );
        };

        let indices: Vec<u16> = glyphs.iter().map(|g| g.glyph_id).collect();
        let advances: Vec<f32> = glyphs.iter().map(|g| g.advance.max(0.0)).collect();
        let offsets: Vec<DWRITE_GLYPH_OFFSET> = glyphs
            .iter()
            .map(|g| DWRITE_GLYPH_OFFSET {
                advanceOffset: g.offset_x,
                ascenderOffset: g.offset_y,
            })
            .collect();

        let mut run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(face.clone())),
            fontEmSize: font_size,
            glyphCount: indices.len() as u32,
            glyphIndices: indices.as_ptr(),
            glyphAdvances: advances.as_ptr(),
            glyphOffsets: offsets.as_ptr(),
            isSideways: BOOL(0),
            bidiLevel: 0,
        };

        let translated = unsafe {
            factory4.TranslateColorGlyphRun(
                Vector2 { X: 0.0, Y: 0.0 },
                &run,
                None,
                DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE
                    | DWRITE_GLYPH_IMAGE_FORMATS_COLR
                    | DWRITE_GLYPH_IMAGE_FORMATS_PNG
                    | DWRITE_GLYPH_IMAGE_FORMATS_JPEG,
                DWRITE_MEASURING_MODE_NATURAL,
                None,
                palette_index,
            )
        };
        unsafe { ManuallyDrop::drop(&mut run.fontFace) };

        let enumerator = match translated {
            Ok(en) => en,
            Err(e) if e.code() == DWRITE_E_NOCOLOR => return ColorClusterOutcome::NotColor,
            Err(_) => return ColorClusterOutcome::Unsupported("TranslateColorGlyphRun failed"),
        };

        let ppem = font_size.round().max(1.0) as u32;
        let face4 = face.cast::<IDWriteFontFace4>().ok();
        let mut layers = Vec::new();
        loop {
            let Ok(has) = (unsafe { enumerator.MoveNext() }) else {
                break;
            };
            if !has.as_bool() {
                break;
            }
            let Ok(current) = (unsafe { enumerator.GetCurrentRun() }) else {
                break;
            };
            if current.is_null() {
                break;
            }
            let layer = unsafe { &*current };
            let format = layer.glyphImageFormat;

            if layer.Base.glyphRun.glyphCount == 0 {
                continue;
            }

            match classify_layer_format(format) {
                LayerKind::Bitmap => {
                    let Some(face4) = face4.as_ref() else {
                        return ColorClusterOutcome::Unsupported(
                            "this DirectWrite version does not expose glyph image data",
                        );
                    };
                    if layer.Base.glyphRun.glyphCount != 1 {
                        return ColorClusterOutcome::Unsupported(
                            "a bitmap color layer spans more than one glyph",
                        );
                    }
                    let glyph_id = unsafe { *layer.Base.glyphRun.glyphIndices };
                    let mut image = DWRITE_GLYPH_IMAGE_DATA::default();
                    let mut context: *mut core::ffi::c_void = core::ptr::null_mut();
                    let decoded = unsafe {
                        face4.GetGlyphImageData(glyph_id, ppem, format, &mut image, &mut context)
                    };
                    if decoded.is_err() || image.imageData.is_null() {
                        unsafe { face4.ReleaseGlyphImageData(context) };
                        return ColorClusterOutcome::Unsupported(
                            "a bitmap color layer could not be decoded",
                        );
                    }
                    let size = image.pixelSize;
                    if checked_glyph_buffer_len(size.width, size.height, 4).is_none() {
                        unsafe { face4.ReleaseGlyphImageData(context) };
                        return ColorClusterOutcome::Unsupported(
                            "bitmap color layer exceeds maximum glyph raster dimension",
                        );
                    }
                    let bytes = unsafe {
                        core::slice::from_raw_parts(
                            image.imageData.cast::<u8>(),
                            image.imageDataSize as usize,
                        )
                    };
                    let rgba =
                        crate::composite::bgra_premul_to_rgba(bytes, size.width, size.height);
                    unsafe { face4.ReleaseGlyphImageData(context) };
                    if rgba.is_empty() || size.width == 0 || size.height == 0 {
                        return ColorClusterOutcome::Unsupported(
                            "a bitmap color layer decoded to an empty bitmap",
                        );
                    }
                    layers.push(ColorLayerRaster::Bitmap {
                        width: size.width,
                        height: size.height,
                        left: image.horizontalLeftOrigin.x
                            + layer.Base.baselineOriginX.round() as i32,
                        top: image.horizontalLeftOrigin.y
                            + layer.Base.baselineOriginY.round() as i32,
                        rgba,
                    });
                    continue;
                }
                LayerKind::Svg => {
                    return ColorClusterOutcome::Unsupported(
                        "SVG color layers are not implemented in this build",
                    );
                }
                LayerKind::Unknown => {
                    return ColorClusterOutcome::Unsupported(
                        "color layer uses an image format outside the TT|COLR whitelist",
                    );
                }
                LayerKind::Vector => {}
            }

            let color = layer.Base.runColor;
            if color.a <= 0.0 {
                continue;
            }

            let analysis = unsafe {
                self.factory.CreateGlyphRunAnalysis(
                    &layer.Base.glyphRun,
                    None,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                    DWRITE_MEASURING_MODE_NATURAL,
                    DWRITE_GRID_FIT_MODE_DISABLED,
                    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                    0.0,
                    0.0,
                )
            };
            let Ok(analysis) = analysis else {
                return ColorClusterOutcome::Unsupported("layer coverage analysis failed");
            };
            let Ok(bounds) =
                (unsafe { analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1) })
            else {
                return ColorClusterOutcome::Unsupported("layer coverage bounds unavailable");
            };
            let width = bounds.right.saturating_sub(bounds.left).max(0) as u32;
            let height = bounds.bottom.saturating_sub(bounds.top).max(0) as u32;
            if width == 0 || height == 0 {
                continue;
            }
            let Some(buf_len) = checked_glyph_buffer_len(width, height, 1) else {
                return ColorClusterOutcome::Unsupported(
                    "color layer exceeds maximum glyph raster dimension",
                );
            };
            let mut data = vec![0u8; buf_len];
            if unsafe {
                analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, &mut data)
            }
            .is_err()
            {
                return ColorClusterOutcome::Unsupported("layer coverage texture read failed");
            }

            layers.push(ColorLayerRaster::Solid {
                color: [color.r, color.g, color.b, color.a],
                width,
                height,
                left: bounds.left + layer.Base.baselineOriginX.round() as i32,
                top: bounds.top + layer.Base.baselineOriginY.round() as i32,
                coverage: data,
            });
        }

        if layers.is_empty() {
            ColorClusterOutcome::Unsupported("no composable color layers")
        } else {
            ColorClusterOutcome::Layers(layers)
        }
    }

    pub fn find_bitmap_color_family(&self) -> Option<String> {
        let count = unsafe { self.collection.GetFontFamilyCount() };
        for i in 0..count {
            let Ok(family) = (unsafe { self.collection.GetFontFamily(i) }) else {
                continue;
            };
            let fonts = unsafe { family.GetFontCount() };
            for j in 0..fonts {
                let Ok(font) = (unsafe { family.GetFont(j) }) else {
                    continue;
                };
                let Ok(face) = (unsafe { font.CreateFontFace() }) else {
                    continue;
                };
                let Ok(face4) = face.cast::<IDWriteFontFace4>() else {
                    continue;
                };
                let formats = unsafe { face4.GetGlyphImageFormats2() };
                let bitmap = DWRITE_GLYPH_IMAGE_FORMATS_PNG.0 | DWRITE_GLYPH_IMAGE_FORMATS_JPEG.0;
                if formats.0 & bitmap != 0 {
                    return Some(family_name(&family));
                }
            }
        }
        None
    }

    fn find_face(&self, key: &FaceKey) -> Option<IDWriteFontFace> {
        let mut candidates = Vec::with_capacity(4);
        if key.family.eq_ignore_ascii_case("Segoe UI Variable")
            || key.family.eq_ignore_ascii_case("Segoe UI Variable Small")
        {
            candidates.push("Segoe UI Variable Text");
            candidates.push("Segoe UI Variable Display");
        }
        candidates.push(key.family.as_str());
        if !key.family.eq_ignore_ascii_case("Segoe UI") {
            candidates.push("Segoe UI");
        }
        for family in candidates {
            if let Some(face) = self.find_face_in_family(key, family) {
                return Some(face);
            }
        }
        None
    }

    fn find_face_in_family(&self, key: &FaceKey, family_name: &str) -> Option<IDWriteFontFace> {
        let name = windows::core::HSTRING::from(family_name);
        let mut index = 0u32;
        let mut exists = BOOL(0);
        unsafe {
            self.collection
                .FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists)
        }
        .ok()?;
        if !exists.as_bool() {
            return None;
        }
        let family = unsafe { self.collection.GetFontFamily(index) }.ok()?;
        let style = if key.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let list = unsafe {
            family.GetMatchingFonts(
                DWRITE_FONT_WEIGHT(i32::from(key.weight)),
                DWRITE_FONT_STRETCH_NORMAL,
                style,
            )
        }
        .ok()?;
        if unsafe { list.GetFontCount() } == 0 {
            return None;
        }
        let font: IDWriteFont = unsafe { list.GetFont(0) }.ok()?;
        unsafe { font.CreateFontFace() }.ok()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum LayerKind {
    Vector,
    Bitmap,
    Svg,
    Unknown,
}

fn classify_layer_format(format: DWRITE_GLYPH_IMAGE_FORMATS) -> LayerKind {
    if format.0 == 0 {
        return LayerKind::Unknown;
    }
    let bitmap = DWRITE_GLYPH_IMAGE_FORMATS_PNG.0 | DWRITE_GLYPH_IMAGE_FORMATS_JPEG.0;
    if format.0 & bitmap != 0 {
        return LayerKind::Bitmap;
    }
    if format.0 & DWRITE_GLYPH_IMAGE_FORMATS_SVG.0 != 0 {
        return LayerKind::Svg;
    }
    let vector = DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE.0 | DWRITE_GLYPH_IMAGE_FORMATS_COLR.0;
    if format.0 & !vector == 0 {
        return LayerKind::Vector;
    }
    LayerKind::Unknown
}

fn family_name(family: &windows::Win32::Graphics::DirectWrite::IDWriteFontFamily) -> String {
    let Ok(names) = (unsafe { family.GetFamilyNames() }) else {
        return String::new();
    };
    let mut index = 0u32;
    let mut exists = BOOL(0);
    let _ = unsafe { names.FindLocaleName(windows::core::w!("en-us"), &mut index, &mut exists) };
    if !exists.as_bool() {
        index = 0;
    }
    let len = unsafe { names.GetStringLength(index) }.unwrap_or(0);
    let mut buf = vec![0u16; len as usize + 1];
    if unsafe { names.GetString(index, &mut buf) }.is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn with_text_layout<R>(
    family: &str,
    weight: u16,
    italic: bool,
    font_size: f32,
    text: &str,
    f: impl FnOnce(&windows::Win32::Graphics::DirectWrite::IDWriteTextLayout) -> Option<R>,
) -> Option<R> {
    use std::sync::{Mutex, OnceLock};
    use windows::Win32::Graphics::DirectWrite::{IDWriteTextFormat, IDWriteTextLayout};
    use windows::core::HSTRING;

    if !font_size.is_finite() || font_size <= 0.0 {
        return None;
    }

    struct MeasureCache {
        factory: IDWriteFactory2,
        collection: IDWriteFontCollection,
        formats: BoundedLruCache<(String, u16, bool, u32), IDWriteTextFormat>,
    }

    static CACHE: OnceLock<Mutex<Option<MeasureCache>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        let state =
            shared_dwrite_factory_and_collection().map(|(factory, collection)| MeasureCache {
                factory,
                collection,
                formats: BoundedLruCache::new(MAX_TEXT_FORMAT_CACHE_ENTRIES),
            });
        Mutex::new(state)
    });
    let mut guard = cache.lock().ok()?;
    let cache = guard.as_mut()?;

    let locale = HSTRING::from("en-us");
    let key = (family.to_owned(), weight, italic, font_size.to_bits());
    if !cache.formats.contains_key(&key) {
        let style = if italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let mut candidates: Vec<&str> = Vec::with_capacity(4);
        if family.eq_ignore_ascii_case("Segoe UI Variable")
            || family.eq_ignore_ascii_case("Segoe UI Variable Small")
        {
            candidates.push("Segoe UI Variable Text");
            candidates.push("Segoe UI Variable Display");
        }
        candidates.push(family);
        if !family.eq_ignore_ascii_case("Segoe UI") {
            candidates.push("Segoe UI");
        }
        let mut format: Option<IDWriteTextFormat> = None;
        for candidate in candidates {
            let name = HSTRING::from(candidate);
            let mut index = 0u32;
            let mut exists = BOOL(0);
            if unsafe {
                cache
                    .collection
                    .FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists)
            }
            .is_err()
                || !exists.as_bool()
            {
                continue;
            }
            if let Ok(created) = unsafe {
                cache.factory.CreateTextFormat(
                    PCWSTR(name.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(i32::from(weight)),
                    style,
                    DWRITE_FONT_STRETCH_NORMAL,
                    font_size,
                    PCWSTR(locale.as_ptr()),
                )
            } {
                format = Some(created);
                break;
            }
        }
        let format = format?;
        cache.formats.insert(key.clone(), format);
    }
    let format = cache.formats.get_touch(&key)?;

    let units: Vec<u16> = text.encode_utf16().collect();
    let layout: IDWriteTextLayout = unsafe {
        cache
            .factory
            .CreateTextLayout(&units, format, f32::MAX, f32::MAX)
    }
    .ok()?;
    f(&layout)
}

pub(crate) fn layout_cluster_positions(
    family: &str,
    weight: u16,
    italic: bool,
    font_size: f32,
    text: &str,
    utf16_indices: &[u32],
) -> Option<(Vec<f32>, f32)> {
    with_text_layout(family, weight, italic, font_size, text, |layout| {
        use windows::Win32::Graphics::DirectWrite::{DWRITE_HIT_TEST_METRICS, DWRITE_TEXT_METRICS};
        let mut positions = Vec::with_capacity(utf16_indices.len());
        for &index in utf16_indices {
            let mut x = 0.0f32;
            let mut y = 0.0f32;
            let mut hit = DWRITE_HIT_TEST_METRICS::default();
            unsafe { layout.HitTestTextPosition(index, false, &mut x, &mut y, &mut hit) }.ok()?;
            positions.push(x);
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics) }.ok()?;
        Some((positions, metrics.widthIncludingTrailingWhitespace))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_classification_prefers_bitmap_over_outline() {
        let png_with_outline = DWRITE_GLYPH_IMAGE_FORMATS(
            DWRITE_GLYPH_IMAGE_FORMATS_PNG.0 | DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE.0,
        );
        assert_eq!(classify_layer_format(png_with_outline), LayerKind::Bitmap);
        assert_eq!(
            classify_layer_format(DWRITE_GLYPH_IMAGE_FORMATS_JPEG),
            LayerKind::Bitmap
        );
    }

    #[test]
    fn layer_classification_routes_svg_and_unknown_formats_to_fallback() {
        use windows::Win32::Graphics::DirectWrite::{
            DWRITE_GLYPH_IMAGE_FORMATS_COLR_PAINT_TREE, DWRITE_GLYPH_IMAGE_FORMATS_NONE,
            DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8, DWRITE_GLYPH_IMAGE_FORMATS_TIFF,
        };
        assert_eq!(
            classify_layer_format(DWRITE_GLYPH_IMAGE_FORMATS_SVG),
            LayerKind::Svg
        );
        for format in [
            DWRITE_GLYPH_IMAGE_FORMATS_COLR_PAINT_TREE,
            DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8,
            DWRITE_GLYPH_IMAGE_FORMATS_TIFF,
            DWRITE_GLYPH_IMAGE_FORMATS_NONE,
        ] {
            assert_eq!(
                classify_layer_format(format),
                LayerKind::Unknown,
                "format {:#x} must fall back",
                format.0
            );
        }
    }

    #[test]
    fn layer_classification_accepts_colr_and_truetype() {
        assert_eq!(
            classify_layer_format(DWRITE_GLYPH_IMAGE_FORMATS_COLR),
            LayerKind::Vector
        );
        assert_eq!(
            classify_layer_format(DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE),
            LayerKind::Vector
        );
        assert_eq!(
            classify_layer_format(
                DWRITE_GLYPH_IMAGE_FORMATS_COLR | DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE
            ),
            LayerKind::Vector
        );
    }
}
