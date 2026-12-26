use core::hash::{Hash, Hasher};
use core::ops::Range;

use crate::shaping::PositionedGlyph;

const INV_255: f32 = 1.0 / 255.0;

const VISIBILITY_MASK_BITS: usize = u64::BITS as usize;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayerColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl LayerColor {
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct ColorLayer<'a> {
    pub color: LayerColor,
    pub coverage: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

#[derive(Copy, Clone, Debug)]
pub struct BitmapLayer<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

#[derive(Copy, Clone, Debug)]
pub enum Layer<'a> {
    Solid(ColorLayer<'a>),
    Bitmap(BitmapLayer<'a>),
}

impl Layer<'_> {
    fn is_visible(&self) -> bool {
        match self {
            Self::Solid(l) => {
                l.color.a > 0.0
                    && l.width > 0
                    && l.height > 0
                    && expected_byte_len(l.width, l.height, 1) == Some(l.coverage.len())
            }
            Self::Bitmap(b) => {
                b.width > 0
                    && b.height > 0
                    && expected_byte_len(b.width, b.height, 4) == Some(b.rgba.len())
                    && b.rgba.chunks_exact(4).any(|px| px[3] > 0)
            }
        }
    }

    fn rect(&self) -> (i32, i32, u32, u32) {
        match self {
            Self::Solid(l) => (l.left, l.top, l.width, l.height),
            Self::Bitmap(b) => (b.left, b.top, b.width, b.height),
        }
    }
}

#[inline]
fn expected_byte_len(width: u32, height: u32, channels: usize) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(channels)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CompositePlacement {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompositeBitmap {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    pub left: i32,
    pub top: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompositeOutcome {
    Color(CompositeBitmap),
    NotColor,
}

#[must_use]
pub fn composite(layers: &[ColorLayer<'_>]) -> CompositeOutcome {
    match layers {
        [] => CompositeOutcome::NotColor,
        [single] => composite_layers(core::slice::from_ref(&Layer::Solid(*single))),
        _ => {
            let mapped: Vec<Layer<'_>> = layers.iter().map(|l| Layer::Solid(*l)).collect();
            composite_layers(&mapped)
        }
    }
}

#[must_use]
pub fn composite_layers(layers: &[Layer<'_>]) -> CompositeOutcome {
    let mut data = Vec::new();
    match composite_layers_into(layers, &mut data) {
        Some(placement) => CompositeOutcome::Color(CompositeBitmap {
            width: placement.width,
            height: placement.height,
            data,
            left: placement.left,
            top: placement.top,
        }),
        None => CompositeOutcome::NotColor,
    }
}

#[must_use]
pub fn composite_layers_into(
    layers: &[Layer<'_>],
    out: &mut Vec<u8>,
) -> Option<CompositePlacement> {
    out.clear();
    if layers.is_empty() {
        return None;
    }

    let mut min_left = i32::MAX;
    let mut min_top = i32::MAX;
    let mut max_right = i32::MIN;
    let mut max_bottom = i32::MIN;
    let mut visible_count = 0usize;
    let mut first_visible: Option<&Layer<'_>> = None;
    let mut visible_mask = 0u64;

    for (idx, layer) in layers.iter().enumerate() {
        if !layer.is_visible() {
            continue;
        }
        if idx < VISIBILITY_MASK_BITS {
            visible_mask |= 1u64 << idx;
        }
        if first_visible.is_none() {
            first_visible = Some(layer);
        }
        visible_count += 1;
        let (left, top, w, h) = layer.rect();
        min_left = min_left.min(left);
        min_top = min_top.min(top);
        let right = left.saturating_add(i32::try_from(w).unwrap_or(i32::MAX));
        let bottom = top.saturating_add(i32::try_from(h).unwrap_or(i32::MAX));
        max_right = max_right.max(right);
        max_bottom = max_bottom.max(bottom);
    }

    if visible_count == 0 {
        return None;
    }

    let width = max_right.saturating_sub(min_left).max(0) as u32;
    let height = max_bottom.saturating_sub(min_top).max(0) as u32;
    if width == 0 || height == 0 {
        return None;
    }

    let total_bytes = expected_byte_len(width, height, 4)?;
    let placement = CompositePlacement {
        width,
        height,
        left: min_left,
        top: min_top,
    };

    if visible_count == 1
        && let Some(layer) = first_visible
    {
        match layer {
            Layer::Bitmap(b) => {
                out.extend_from_slice(b.rgba);
                return Some(placement);
            }
            Layer::Solid(l) => {
                write_single_solid_layer(l, total_bytes, out);
                return Some(placement);
            }
        }
    }

    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let acc_len = pixel_count.checked_mul(4)?;
    let mut acc = vec![0.0f32; acc_len];
    let stride = width as usize;

    for (idx, layer) in layers.iter().enumerate() {
        let visible = if idx < VISIBILITY_MASK_BITS {
            (visible_mask & (1u64 << idx)) != 0
        } else {
            layer.is_visible()
        };
        if !visible {
            continue;
        }
        let (left, top, lw, lh) = layer.rect();
        let dx = left.saturating_sub(min_left) as usize;
        let dy = top.saturating_sub(min_top) as usize;
        match layer {
            Layer::Solid(l) => {
                blend_solid_layer(&mut acc, stride, dx, dy, l, lw as usize, lh as usize);
            }
            Layer::Bitmap(b) => {
                blend_bitmap_layer(&mut acc, stride, dx, dy, b, lw as usize, lh as usize);
            }
        }
    }

    out.resize(total_bytes, 0);
    unpremultiply_to_rgba(&acc, out);

    Some(placement)
}

fn write_single_solid_layer(layer: &ColorLayer<'_>, total_bytes: usize, out: &mut Vec<u8>) {
    out.resize(total_bytes, 0);
    let r = to_u8(layer.color.r);
    let g = to_u8(layer.color.g);
    let b = to_u8(layer.color.b);
    let alpha_scale = layer.color.a * INV_255;

    for (&c, dst) in layer.coverage.iter().zip(out.chunks_exact_mut(4)) {
        if c == 0 {
            continue;
        }
        let sa = f32::from(c) * alpha_scale;
        if sa <= 0.0 {
            continue;
        }
        dst[0] = r;
        dst[1] = g;
        dst[2] = b;
        dst[3] = to_u8(sa);
    }
}

fn blend_solid_layer(
    acc: &mut [f32],
    stride: usize,
    dx: usize,
    dy: usize,
    layer: &ColorLayer<'_>,
    lw: usize,
    lh: usize,
) {
    let expected = lw.saturating_mul(lh);
    debug_assert_eq!(
        layer.coverage.len(),
        expected,
        "coverage bitmap size does not match the declared rect"
    );
    if layer.coverage.len() != expected || lw == 0 || lh == 0 {
        return;
    }

    let r = layer.color.r;
    let g = layer.color.g;
    let b = layer.color.b;
    let alpha_scale = layer.color.a * INV_255;
    let row_floats = lw * 4;

    for (y, src_row) in layer.coverage.chunks_exact(lw).enumerate() {
        let dst_start = ((dy + y) * stride + dx) * 4;
        let dst_row = &mut acc[dst_start..dst_start + row_floats];
        for (&c, dst) in src_row.iter().zip(dst_row.chunks_exact_mut(4)) {
            if c == 0 {
                continue;
            }
            let sa = f32::from(c) * alpha_scale;
            if sa <= 0.0 {
                continue;
            }
            blend_pixel(dst, r, g, b, sa);
        }
    }
}

fn blend_bitmap_layer(
    acc: &mut [f32],
    stride: usize,
    dx: usize,
    dy: usize,
    layer: &BitmapLayer<'_>,
    lw: usize,
    lh: usize,
) {
    let expected = lw.saturating_mul(lh).saturating_mul(4);
    debug_assert_eq!(
        layer.rgba.len(),
        expected,
        "rgba bitmap size does not match the declared rect"
    );
    if layer.rgba.len() != expected || lw == 0 || lh == 0 {
        return;
    }

    let row_bytes = lw * 4;
    for (y, src_row) in layer.rgba.chunks_exact(row_bytes).enumerate() {
        let dst_start = ((dy + y) * stride + dx) * 4;
        let dst_row = &mut acc[dst_start..dst_start + row_bytes];
        for (src, dst) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4)) {
            let a = src[3];
            if a == 0 {
                continue;
            }
            let r = f32::from(src[0]) * INV_255;
            let g = f32::from(src[1]) * INV_255;
            let b = f32::from(src[2]) * INV_255;
            if a == 255 {
                dst[0] = r;
                dst[1] = g;
                dst[2] = b;
                dst[3] = 1.0;
                continue;
            }
            let sa = f32::from(a) * INV_255;
            blend_pixel(dst, r, g, b, sa);
        }
    }
}

#[inline]
fn blend_pixel(dst: &mut [f32], r: f32, g: f32, b: f32, sa: f32) {
    let inv = 1.0 - sa;
    dst[0] = r * sa + dst[0] * inv;
    dst[1] = g * sa + dst[1] * inv;
    dst[2] = b * sa + dst[2] * inv;
    dst[3] = sa + dst[3] * inv;
}

#[inline]
fn unpremultiply_to_rgba(acc: &[f32], out: &mut [u8]) {
    for (px, chunk) in acc.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = px[3];
        if a <= 0.0 {
            continue;
        }
        if a >= 1.0 {
            chunk[0] = to_u8(px[0]);
            chunk[1] = to_u8(px[1]);
            chunk[2] = to_u8(px[2]);
            chunk[3] = 255;
            continue;
        }
        let inv_a = 1.0 / a;
        chunk[0] = to_u8(px[0] * inv_a);
        chunk[1] = to_u8(px[1] * inv_a);
        chunk[2] = to_u8(px[2] * inv_a);
        chunk[3] = to_u8(a);
    }
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

#[must_use]
pub fn bgra_premul_to_rgba(bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
    let Some(total_bytes) = expected_byte_len(width, height, 4) else {
        return Vec::new();
    };
    if bgra.len() != total_bytes {
        return Vec::new();
    }
    let mut out = vec![0u8; total_bytes];
    for (src, dst) in bgra.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3];
        if a == 0 {
            continue;
        }
        if a == 255 {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
            continue;
        }
        let scale = 255.0 / f32::from(a);
        for (channel, value) in [src[2], src[1], src[0]].into_iter().enumerate() {
            dst[channel] = (f32::from(value) * scale).round().clamp(0.0, 255.0) as u8;
        }
        dst[3] = a;
    }
    out
}

#[must_use]
pub fn cluster_hash(glyph_ids: &[u16]) -> u64 {
    if glyph_ids.len() <= 1 {
        return 0;
    }
    let mut hasher = rustc_hash::FxHasher::default();
    glyph_ids.hash(&mut hasher);
    match hasher.finish() {
        0 => 1,
        v => v,
    }
}

#[must_use]
pub fn cluster_ranges(glyphs: &[PositionedGlyph]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut start = 0usize;
    for (i, g) in glyphs.iter().enumerate() {
        if i == 0 {
            continue;
        }
        if g.cluster != glyphs[start].cluster {
            out.push(start..i);
            start = i;
        }
    }
    if !glyphs.is_empty() {
        out.push(start..glyphs.len());
    }
    out
}
